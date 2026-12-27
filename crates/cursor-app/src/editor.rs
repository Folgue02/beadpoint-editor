//! The pixel editor: states, tools, canvas, frames and properties.

use crate::app::Action;
use crate::art::Art;
use crate::document::Document;
use crate::selection::{self, Area, Handle, Selection};
use crate::style::colors;
use crate::swatches::Swatches;
use crate::widgets::{self, Command, icon};
use cursor_core::{Bitmap, Cursor, Role, STANDARD_SIZES, bitmap::Patch};
use eframe::egui::*;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Pencil,
    Eraser,
    Fill,
    Line,
    Rectangle,
    Pick,
    Select,
    Move,
    Hotspot,
}

/// Tool, name, number key, letter key, hint. Numbers follow the order on screen.
const TOOLS: [(Tool, &str, Key, Key, &str); 9] = [
    (
        Tool::Pencil,
        "Pencil",
        Key::Num1,
        Key::B,
        "Draw (1 or B). Shift + right-drag erases.",
    ),
    (
        Tool::Eraser,
        "Eraser",
        Key::Num2,
        Key::E,
        "Make pixels transparent (2 or E)",
    ),
    (
        Tool::Fill,
        "Fill",
        Key::Num3,
        Key::G,
        "Fill an area of one colour (3 or G)",
    ),
    (
        Tool::Line,
        "Line",
        Key::Num4,
        Key::L,
        "Drag a straight line (4 or L)",
    ),
    (
        Tool::Rectangle,
        "Rectangle",
        Key::Num5,
        Key::R,
        "Drag a rectangle (5 or R)",
    ),
    (
        Tool::Pick,
        "Pick colour",
        Key::Num6,
        Key::I,
        "Use a colour from the image (6 or I)",
    ),
    (
        Tool::Select,
        "Select",
        Key::Num7,
        Key::M,
        "Select an area to move or copy (7 or M)",
    ),
    (
        Tool::Move,
        "Move",
        Key::Num8,
        Key::V,
        "Drag the whole image (8 or V)",
    ),
    (
        Tool::Hotspot,
        "Hotspot",
        Key::Num9,
        Key::H,
        "Set the exact point that clicks (9 or H)",
    ),
];

/// Shortcuts by the names that keys have on this system.
pub fn keys(text: &str) -> String {
    match cfg!(target_os = "macos") {
        true => text.replace("Ctrl", "Cmd"),
        false => text.into(),
    }
}

/// Everything the keyboard does here, for the shortcuts window.
pub const SHORTCUTS: [(&str, &[(&str, &str)]); 5] = [
    (
        "Tools",
        &[
            ("1 to 9", "Pick a tool, top to bottom"),
            ("[ and ]", "Smaller or larger brush"),
            ("+ and -", "Zoom in or out (Ctrl works too)"),
            ("0", "Fit to window"),
        ],
    ),
    (
        "Selection",
        &[
            ("Ctrl + A", "Select everything"),
            ("Ctrl + C / X / V", "Copy, cut, paste (also images)"),
            ("Arrow keys", "Move the selection (Shift: by 8)"),
            ("Delete", "Clear the selected pixels"),
            ("Esc", "Deselect"),
        ],
    ),
    (
        "Moving around",
        &[
            ("Up / Down", "Previous or next cursor state"),
            ("Left / Right", "Previous or next frame"),
            ("Space", "Play or stop the animation"),
        ],
    ),
    (
        "Mouse on the drawing",
        &[
            ("Right-drag", "Measure a distance"),
            ("Shift + right-drag", "Erase"),
            ("Middle-drag", "Move the view"),
            ("Scroll", "Zoom in or out"),
            ("Shift at a corner", "Resize without keeping shape"),
        ],
    ),
    (
        "Package",
        &[
            ("Ctrl + Z / Y", "Undo, redo"),
            ("Ctrl + S", "Save"),
            ("F1", "Show these shortcuts"),
        ],
    ),
];

const PALETTE: [[u8; 4]; 20] = [
    [0, 0, 0, 255],
    [255, 255, 255, 255],
    [127, 127, 127, 255],
    [195, 195, 195, 255],
    [237, 28, 36, 255],
    [255, 127, 39, 255],
    [255, 201, 14, 255],
    [255, 242, 0, 255],
    [34, 177, 76, 255],
    [181, 230, 29, 255],
    [0, 162, 232, 255],
    [63, 72, 204, 255],
    [163, 73, 164, 255],
    [255, 174, 201, 255],
    [136, 0, 21, 255],
    [112, 146, 190, 255],
    [185, 122, 87, 255],
    [239, 228, 176, 255],
    [153, 217, 234, 255],
    [200, 191, 231, 255],
];

/// What the system clipboard gets when pixels are copied here.
const COPIED: &str = "Pixels from Beadpoint";

/// Side of a frame's thumbnail.
const THUMB: f32 = 52.0;

/// What a size starts with when it is added.
#[derive(Clone, Copy, PartialEq)]
enum StartFrom {
    Closest,
    Size(u32),
    Empty,
}

struct ActiveStroke {
    start: (i32, i32),
    last: (i32, i32),
    /// Where a selection being moved started.
    moving_from: Option<(i32, i32)>,
    /// The handle being dragged, and the selection when that started.
    resizing: Option<(Handle, Area)>,
    /// The pointer has reached another pixel since the stroke began.
    dragged: bool,
    /// The image before the stroke, for tools that redraw while dragging.
    base: Arc<Bitmap>,
    erase: bool,
}

/// The toolkit says nothing at all of a Ctrl+V when the clipboard has no text, except that
/// the V came up again. A V that comes up without having gone down is one of those.
#[derive(Default)]
struct PasteKeys {
    down: bool,
    /// When Ctrl was last held.
    command: Option<f64>,
}

impl PasteKeys {
    /// How long Ctrl may be up before the V is.
    const SLACK: f64 = 0.5;

    fn pasted(&mut self, i: &InputState) -> bool {
        if i.modifiers.command {
            self.command = Some(i.time);
        }
        let mut pasted = false;
        for e in &i.events {
            match e {
                Event::Paste(_) => (self.down, pasted) = (true, true),
                Event::Key {
                    key: Key::V,
                    pressed: true,
                    ..
                } => self.down = true,
                Event::Key {
                    key: Key::V,
                    modifiers,
                    ..
                } => {
                    let recent = self.command.is_some_and(|t| i.time - t < Self::SLACK);
                    let command = modifiers.command || recent;
                    pasted |= !self.down && command;
                    self.down = false;
                }
                _ => {}
            }
        }
        pasted
    }
}

/// Side of the squares that resize a selection, and how far out their middles are.
const HANDLE: f32 = 9.0;
const HANDLE_OUT: f32 = 7.0;

/// The squares around a selection that resize it.
fn handles(outline: Rect) -> impl Iterator<Item = (Handle, Rect)> {
    let around = outline.expand(HANDLE_OUT);
    let all = (-1..=1).flat_map(|y| (-1..=1).map(move |x| (x, y)));
    all.filter(|h| *h != (0, 0)).map(move |(x, y)| {
        let at = around.center() + vec2(x as f32, y as f32) * around.size() / 2.0;
        ((x, y), Rect::from_center_size(at, Vec2::splat(HANDLE)))
    })
}

fn handle_at(outline: Option<Rect>, at: Pos2) -> Option<Handle> {
    // A little more room to hit than what is drawn, though never over the selection.
    let mut found = handles(outline?).filter(|(_, r)| r.expand(2.0).contains(at));
    found.next().map(|(h, _)| h)
}

fn handle_cursor(handle: Handle) -> CursorIcon {
    match handle {
        (0, _) => CursorIcon::ResizeVertical,
        (_, 0) => CursorIcon::ResizeHorizontal,
        (x, y) if x == y => CursorIcon::ResizeNwSe,
        _ => CursorIcon::ResizeNeSw,
    }
}

pub struct Editor {
    pub tool: Tool,
    pub color: [u8; 4],
    pub brush: i32,
    pub grid: bool,
    /// Marks at the middle of each side.
    pub guides: bool,
    pub onion_skin: bool,
    /// Show another size faintly behind the drawing.
    pub backdrop: bool,
    /// Which one, if it was picked.
    backdrop_size: Option<u32>,
    new_size: StartFrom,
    /// Screen points per pixel; `None` fits the canvas to the window.
    zoom: Option<f32>,
    pan: Vec2,
    stroke: Option<ActiveStroke>,
    /// The pixels being measured between.
    ruler: Option<[(i32, i32); 2]>,
    copied_state: Option<Cursor>,
    /// Reads an image from the system clipboard, which can take a while.
    pub clipboard: Option<fn() -> Option<Patch>>,
    /// The image being read, to paste when it is there.
    pasting: Option<Receiver<Option<Patch>>>,
    paste_keys: PasteKeys,
    /// Something to tell the user.
    pub notice: Option<&'static str>,
    selection: Selection,
    /// The zoom that fits, as of the last frame drawn.
    fit: f32,
    /// When the animation started playing on the canvas.
    playing: Option<f64>,
    pub swatches: Swatches,
    /// Scroll the strip to the current frame, after moving by keyboard.
    reveal_frame: bool,
}

fn tool_icon(tool: Tool) -> &'static str {
    match tool {
        Tool::Pencil => icon::PENCIL_SIMPLE,
        Tool::Eraser => icon::ERASER,
        Tool::Fill => icon::PAINT_BUCKET,
        Tool::Line => icon::LINE_SEGMENT,
        Tool::Rectangle => icon::RECTANGLE,
        Tool::Pick => icon::EYEDROPPER,
        Tool::Select => icon::SELECTION,
        Tool::Move => icon::ARROWS_OUT_CARDINAL,
        Tool::Hotspot => icon::TARGET,
    }
}

/// Where the image goes on screen, and its exact zoom. Every edge between its pixels
/// lands on a whole screen pixel, so the grid, squares and drawing always line up.
fn place_image(center: Pos2, size: u32, zoom: f32, pixels_per_point: f32) -> (Rect, f32) {
    let zoom = (zoom * pixels_per_point).round().max(1.0) / pixels_per_point;
    let side = Vec2::splat(size as f32 * zoom);
    let min = (center - side / 2.0).to_vec2() * pixels_per_point;
    let min = (min.round() / pixels_per_point).to_pos2();
    (Rect::from_min_size(min, side), zoom)
}

/// Small arrowheads that point at the middle of each side. They stay in view when the
/// sides themselves are out of it.
fn centre_marks(p: &Painter, area: Rect, image: Rect) {
    const LONG: f32 = 8.0;
    let color = colors(p.ctx()).accent;
    let room = area.shrink(LONG + 2.0);
    let (middle, top, bottom) = (
        image.center(),
        image.top().max(room.top()),
        image.bottom().min(room.bottom()),
    );
    let (left, right) = (
        image.left().max(room.left()),
        image.right().min(room.right()),
    );
    for (tip, out) in [
        (pos2(middle.x, top - 1.0), vec2(0.0, -1.0)),
        (pos2(middle.x, bottom + 1.0), vec2(0.0, 1.0)),
        (pos2(left - 1.0, middle.y), vec2(-1.0, 0.0)),
        (pos2(right + 1.0, middle.y), vec2(1.0, 0.0)),
    ] {
        let (back, side) = (tip + out * LONG, out.rot90() * LONG * 0.6);
        // A dark edge, for when it is over the drawing.
        let edge = Stroke::new(1.0, Color32::from_black_alpha(160));
        p.add(Shape::convex_polygon(
            vec![tip, back + side, back - side],
            color,
            edge,
        ));
    }
}

/// How far apart two pixels are, in words.
fn measured(from: (i32, i32), to: (i32, i32)) -> String {
    let (x, y) = (to.0 - from.0, to.1 - from.1);
    let far = f64::from(x).hypot(f64::from(y));
    let far = match x == 0 || y == 0 {
        true => format!("{far:.0}"),
        false => format!("{far:.1}"),
    };
    let (w, h) = (x.abs(), y.abs());
    let (across, down) = (
        if x < 0 { "left" } else { "right" },
        if y < 0 { "up" } else { "down" },
    );
    let way = match (w, h) {
        (_, 0) => format!("{w} {across}"),
        (0, _) => format!("{h} {down}"),
        _ => format!("{w} {across}, {h} {down}"),
    };
    format!("{far} px apart\n{way}\nCovers {} x {}", w + 1, h + 1)
}

fn draw_ruler(p: &Painter, area: Rect, ends: [Pos2; 2], text: &str) {
    let c = colors(p.ctx());
    for (width, color) in [(4.0, Color32::BLACK), (2.0, Color32::WHITE)] {
        p.line_segment(ends, Stroke::new(width, color));
        for end in ends {
            p.circle_filled(end, width + 1.0, color);
        }
    }
    let text = p.layout_no_wrap(text.into(), FontId::proportional(13.0), Color32::WHITE);
    let size = text.size() + vec2(16.0, 12.0);
    // Beside the pointer, on whichever side has room.
    let fit = |at: f32, long: f32, min: f32, max: f32| {
        let after = at + 16.0;
        let start = if after + long > max {
            at - 16.0 - long
        } else {
            after
        };
        start.clamp(min, (max - long).max(min))
    };
    let corner = pos2(
        fit(ends[1].x, size.x, area.left(), area.right()),
        fit(ends[1].y, size.y, area.top(), area.bottom()),
    );
    let label = Rect::from_min_size(corner, size);
    p.rect_filled(label, 4.0, Color32::from_black_alpha(225));
    p.rect_stroke(label, 4.0, Stroke::new(1.0, c.accent), StrokeKind::Inside);
    p.galley(corner + vec2(8.0, 6.0), text, Color32::WHITE);
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            tool: Tool::Pencil,
            color: [0, 0, 0, 255],
            brush: 1,
            grid: true,
            guides: true,
            onion_skin: false,
            backdrop: false,
            backdrop_size: None,
            new_size: StartFrom::Closest,
            zoom: None,
            pan: Vec2::ZERO,
            stroke: None,
            ruler: None,
            copied_state: None,
            clipboard: None,
            pasting: None,
            paste_keys: PasteKeys::default(),
            notice: None,
            selection: Selection::default(),
            fit: 1.0,
            playing: None,
            swatches: Swatches::default(),
            reveal_frame: false,
        }
    }
}

impl Editor {
    pub fn reset_view(&mut self) {
        self.zoom = None;
        self.pan = Vec2::ZERO;
        self.stroke = None;
        self.ruler = None;
        self.playing = None;
        self.selection.clear();
    }

    /// Screen points per pixel, unless fitted to the window.
    pub fn zoom(&self) -> Option<f32> {
        self.zoom
    }

    /// The pixels being measured between, if any.
    pub fn ruler(&self) -> Option<[(i32, i32); 2]> {
        self.ruler
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.tool = tool;
        if tool != Tool::Select {
            self.selection.clear();
        }
    }

    /// Paste what is on the clipboard: an image, or else what was copied here.
    fn paste(&mut self, ctx: &Context, doc: &mut Document, ours: bool) {
        match self.clipboard.filter(|_| !ours) {
            Some(read) if self.pasting.is_none() => {
                let (send, receive) = channel();
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    _ = send.send(read());
                    ctx.request_repaint();
                });
                self.pasting = Some(receive);
            }
            Some(_) => {}
            None => self.put(doc, None),
        }
    }

    fn put(&mut self, doc: &mut Document, image: Option<Patch>) {
        let pasted = match image {
            Some(image) => self.selection.insert(doc, image),
            None => self.selection.paste(doc),
        };
        if pasted {
            self.tool = Tool::Select;
            self.playing = None;
        } else {
            self.notice = Some("There is no image to paste");
        }
    }

    /// Paste an image that has arrived.
    fn check_pasting(&mut self, doc: &mut Document) {
        let Some(receiver) = self.pasting.as_ref().filter(|_| self.stroke.is_none()) else {
            return;
        };
        match receiver.try_recv() {
            Ok(image) => {
                self.pasting = None;
                self.put(doc, image);
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => self.pasting = None,
        }
    }

    fn select_role(&mut self, doc: &mut Document, role: Role) {
        self.stroke = None;
        self.playing = None;
        self.selection.clear();
        doc.select(role);
    }

    fn zoom_by(&mut self, direction: f32, around: Vec2) {
        let old = self.zoom.unwrap_or(self.fit);
        let step = (old * 0.15).ceil().max(1.0);
        let new = (old + step * direction).clamp(1.0, 64.0);
        // Keep the point at `around`, measured from the middle, where it is.
        self.pan = around - (around - self.pan) * (new / old);
        self.zoom = Some(new);
    }

    pub fn shortcuts(&mut self, ctx: &Context, doc: &mut Document) {
        if ctx.wants_keyboard_input() || self.stroke.is_some() {
            return;
        }
        // Space plays or stops. Any other key works on the frame now showing.
        let (space, other, now) = ctx.input(|i| {
            let pressed = |e: &Event, space: bool| match e {
                Event::Key {
                    key, pressed: true, ..
                } => (*key == Key::Space) == space,
                Event::Copy | Event::Cut | Event::Paste(_) => !space,
                _ => false,
            };
            let any = |space| i.events.iter().any(|e| pressed(e, space));
            (any(true), any(false), i.time)
        });
        if space {
            self.playing = match self.playing {
                Some(_) => None,
                None => Some(now),
            };
        } else if other {
            self.playing = None;
        }

        let redo_shift = KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z);
        let redo = KeyboardShortcut::new(Modifiers::COMMAND, Key::Y);
        let undo = KeyboardShortcut::new(Modifiers::COMMAND, Key::Z);
        let all = KeyboardShortcut::new(Modifiers::COMMAND, Key::A);
        ctx.input_mut(|i| {
            // Ctrl+Shift+Z first: the shorter shortcut would also match it.
            if i.consume_shortcut(&redo_shift) || i.consume_shortcut(&redo) {
                doc.redo();
            } else if i.consume_shortcut(&undo) {
                doc.undo();
            }
            if i.consume_shortcut(&all) {
                self.tool = Tool::Select;
                self.selection.select_all(doc);
            }
        });

        // The toolkit reports these as clipboard events instead of keys.
        self.check_pasting(doc);
        let paste = ctx.input(|i| self.paste_keys.pasted(i));
        let (copy, cut, ours) = ctx.input(|i| {
            let has = |f: fn(&Event) -> bool| i.events.iter().any(f);
            (
                has(|e| matches!(e, Event::Copy)),
                has(|e| matches!(e, Event::Cut)),
                has(|e| matches!(e, Event::Paste(text) if text == COPIED)),
            )
        });
        if (copy && self.selection.copy(doc)) || (cut && self.selection.cut(doc)) {
            // Pasting this again means our own pixels, not another program's image.
            ctx.copy_text(COPIED.into());
        }
        if paste {
            self.paste(ctx, doc, ours);
        }

        let (keys, modifiers) = ctx.input(|i| {
            let pressed = |e: &Event| match e {
                Event::Key {
                    key, pressed: true, ..
                } => Some(*key),
                _ => None,
            };
            let keys: Vec<Key> = i.events.iter().filter_map(pressed).collect();
            (keys, i.modifiers)
        });
        if modifiers.command || modifiers.alt {
            // Zooming is also Ctrl with + - and 0 in most programs.
            let zoom = [Key::Plus, Key::Equals, Key::Minus, Key::Num0];
            for key in keys.into_iter().filter(|k| zoom.contains(k)) {
                self.key(doc, key, 1);
            }
            return;
        }
        for key in keys {
            self.key(doc, key, if modifiers.shift { 8 } else { 1 });
        }
    }

    /// Arrows move the selection if there is one, and otherwise go through the frames
    /// (sideways) and the cursor states (up and down).
    fn arrow(&mut self, doc: &mut Document, dx: i32, dy: i32, distance: i32) {
        if self.selection.area(doc).is_some() {
            self.selection.nudge(doc, dx * distance, dy * distance);
        } else if dx != 0 {
            self.step_frame(doc, dx as isize);
        } else {
            self.step_role(doc, dy as isize);
        }
    }

    fn step_frame(&mut self, doc: &mut Document, by: isize) {
        let last = doc.cursor().map_or(1, Cursor::frame_count) - 1;
        doc.frame = doc.frame.saturating_add_signed(by).min(last);
        self.reveal_frame = true;
    }

    fn step_role(&mut self, doc: &mut Document, by: isize) {
        let now = Role::BY_USE.iter().position(|r| *r == doc.role);
        let next = now.unwrap_or(0).saturating_add_signed(by);
        let role = Role::BY_USE[next.min(Role::BY_USE.len() - 1)];
        if role != doc.role {
            self.select_role(doc, role);
            self.reveal_frame = true;
        }
    }

    fn key(&mut self, doc: &mut Document, key: Key, distance: i32) {
        if let Some((tool, ..)) = TOOLS.iter().find(|t| t.2 == key || t.3 == key) {
            return self.set_tool(*tool);
        }
        match key {
            Key::OpenBracket => self.brush = (self.brush - 1).max(1),
            Key::CloseBracket => self.brush = (self.brush + 1).min(16),
            // Without Shift, the plus key is the equals key on many layouts.
            Key::Plus | Key::Equals => self.zoom_by(1.0, Vec2::ZERO),
            Key::Minus => self.zoom_by(-1.0, Vec2::ZERO),
            Key::Num0 => {
                self.zoom = None;
                self.pan = Vec2::ZERO;
            }
            Key::Escape => self.selection.clear(),
            Key::Delete | Key::Backspace => self.selection.delete(doc),
            Key::ArrowLeft => self.arrow(doc, -1, 0, distance),
            Key::ArrowRight => self.arrow(doc, 1, 0, distance),
            Key::ArrowUp => self.arrow(doc, 0, -1, distance),
            Key::ArrowDown => self.arrow(doc, 0, 1, distance),
            Key::Comma => self.step_frame(doc, -1),
            Key::Period => self.step_frame(doc, 1),
            Key::PageUp => self.step_role(doc, -1),
            Key::PageDown => self.step_role(doc, 1),
            _ => {}
        }
    }

    // ---- left: cursor states ----

    pub fn states(
        &mut self,
        ui: &mut Ui,
        doc: &mut Document,
        art: &mut Art,
        actions: &mut Vec<Action>,
    ) {
        // Share out the height, so that every state is in view without scrolling.
        let gap = 1.0;
        let height = ui.available_height() / Role::BY_USE.len() as f32 - gap;
        let height = height.floor().clamp(20.0, 34.0);
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = gap;
            for role in Role::BY_USE {
                // Selecting a row changes its contents, which must not change its identity:
                // that would close the menu a right-click has just opened.
                ui.push_id(role.key(), |ui| {
                    self.state_row(ui, doc, art, actions, role, height);
                });
            }
        });
    }

    fn state_row(
        &mut self,
        ui: &mut Ui,
        doc: &mut Document,
        art: &mut Art,
        actions: &mut Vec<Action>,
        role: Role,
        height: f32,
    ) {
        let size = vec2(ui.available_width(), height);
        let (rect, r) = ui.allocate_exact_size(size, Sense::click());
        let selected = doc.role == role;
        r.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, role.label())
        });
        let on_row = widgets::row_surface(ui, rect, &r, selected);
        let c = colors(ui.ctx());
        let p = ui.painter();
        let cursor = doc.cursors().get(&role);
        let color = if cursor.is_some() || selected {
            on_row
        } else {
            c.muted
        };
        widgets::role_symbol(p, role, pos2(rect.left() + 17.0, rect.center().y), color);
        let at = pos2(rect.left() + 34.0, rect.center().y);
        let font = FontId::proportional(13.5);
        p.text(at, Align2::LEFT_CENTER, role.label(), font, color);

        // What this package draws for the state. The selected one is on the canvas, so
        // its menu goes there instead.
        let end = Rect::from_center_size(
            pos2(rect.right() - 17.0, rect.center().y),
            Vec2::splat((height - 3.0).min(24.0)),
        );
        if selected {
            let dots = widgets::row_dots(ui, end, "State options");
            widgets::show_menu(Popup::menu(&dots), |ui| self.state_menu(ui, doc, actions));
        } else if let Some(cursor) = cursor {
            p.rect_filled(end, 3.0, c.tile);
            art.cursor(p, cursor, end);
        }
        if r.clicked() || r.secondary_clicked() {
            self.select_role(doc, role);
        }
        widgets::show_menu(Popup::context_menu(&r), |ui| {
            self.state_menu(ui, doc, actions)
        });
    }

    fn state_menu(&mut self, ui: &mut Ui, doc: &mut Document, actions: &mut Vec<Action>) {
        let filled = doc.cursor().is_some();
        let import = "Import a cursor or image...";
        if widgets::menu_item(ui, true, icon::DOWNLOAD_SIMPLE, import).clicked() {
            actions.push(Action::ImportCursor);
        }
        if widgets::menu_item(ui, filled, icon::EXPORT, "Export this cursor...").clicked() {
            actions.push(Action::ExportCursor);
        }
        ui.separator();
        if widgets::menu_item(ui, filled, icon::COPY, "Copy cursor").clicked() {
            self.copied_state = doc.cursor().cloned();
        }
        let can_paste = self.copied_state.is_some();
        if widgets::menu_item(ui, can_paste, icon::CLIPBOARD_TEXT, "Paste cursor").clicked() {
            doc.set_cursor(self.copied_state.clone());
        }
        if widgets::danger_item(ui, filled, icon::TRASH, "Clear this state").clicked() {
            doc.set_cursor(None);
        }
    }

    // ---- tools ----

    pub fn toolbar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 3.0;
        for (i, (tool, name, _, _, hint)) in TOOLS.into_iter().enumerate() {
            // Drawing, picking, moving pixels, and the hotspot are separate jobs.
            if matches!(tool, Tool::Pick | Tool::Select | Tool::Hotspot) {
                ui.add_space(9.0);
            }
            let number = (i + 1).to_string();
            let selected = self.tool == tool;
            let r = widgets::tool_button(ui, selected, tool_icon(tool), name, hint, &number);
            if r.clicked() {
                self.set_tool(tool);
            }
        }
    }

    /// Above the canvas: what the current tool offers, then undo and redo.
    pub fn options(&mut self, ui: &mut Ui, doc: &mut Document) {
        ui.horizontal(|ui| {
            let name = TOOLS.iter().find(|t| t.0 == self.tool).map_or("", |t| t.1);
            ui.add(Label::new(RichText::new(name).strong()).selectable(false));
            ui.add_space(4.0);
            if doc.bitmap().is_some() {
                self.tool_options(ui, doc);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let items = [
                    (icon::ARROW_U_UP_LEFT, "Undo", doc.can_undo()),
                    (icon::ARROW_U_UP_RIGHT, "Redo", doc.can_redo()),
                ]
                .map(|(icon, name, enabled)| Command {
                    icon,
                    text: "",
                    name,
                    enabled,
                });
                match widgets::commands(ui, &items) {
                    Some(0) => doc.undo(),
                    Some(_) => doc.redo(),
                    None => {}
                }
            });
        });
    }

    fn paste_button(&mut self, ui: &mut Ui, doc: &mut Document) {
        let r = widgets::button(ui, icon::CLIPBOARD, "Paste");
        let help = "Paste an image, or what you copied here (Ctrl+V)";
        if r.on_hover_text(keys(help)).clicked() {
            self.paste(ui.ctx(), doc, false);
        }
    }

    fn tool_options(&mut self, ui: &mut Ui, doc: &mut Document) {
        let muted = colors(ui.ctx()).muted;
        match self.tool {
            Tool::Pencil | Tool::Eraser | Tool::Line | Tool::Rectangle => {
                ui.colored_label(muted, "Brush")
                    .on_hover_text("Brush width ([ and ])");
                widgets::stepper(ui, "brush", &mut self.brush, 1..=16, 1.0, ("", " px"));
            }
            Tool::Fill => _ = ui.colored_label(muted, "Click an area to fill it"),
            Tool::Pick => _ = ui.colored_label(muted, "Click a pixel to use its colour"),
            Tool::Select if self.selection.area(doc).is_none() => {
                self.paste_button(ui, doc);
                let help = "Drag to select an area, or Ctrl+A for everything";
                ui.colored_label(muted, keys(help));
            }
            Tool::Select | Tool::Move => {
                let across = widgets::button(ui, icon::FLIP_HORIZONTAL, "Flip across").clicked();
                let down = widgets::button(ui, icon::FLIP_VERTICAL, "Flip down").clicked();
                if self.tool == Tool::Select {
                    if across || down {
                        self.selection.flip(doc, across);
                    }
                    if widgets::icon_button(ui, icon::TRASH, "Delete selection").clicked() {
                        self.selection.delete(doc);
                    }
                    self.paste_button(ui, doc);
                    if let Some((_, _, w, h)) = self.selection.area(doc) {
                        let help = "Drag the squares around it to resize. \
                                    Hold Shift at a corner to stretch it freely.";
                        ui.colored_label(muted, format!("{w} x {h}"))
                            .on_hover_text(help);
                    }
                } else if across {
                    doc.change_bitmap(|b| *b = b.flipped_horizontal());
                } else if down {
                    doc.change_bitmap(|b| *b = b.flipped_vertical());
                }
            }
            Tool::Hotspot => {
                let size = doc.size;
                let Some(v) = doc.cursor().and_then(|c| c.variant(size)) else {
                    return;
                };
                let (mut x, mut y) = (v.hotspot.x, v.hotspot.y);
                let a = widgets::stepper(ui, "hotspot x", &mut x, 0..=size - 1, 1.0, ("x ", ""));
                let b = widgets::stepper(ui, "hotspot y", &mut y, 0..=size - 1, 1.0, ("y ", ""));
                if a.started || b.started {
                    doc.checkpoint();
                }
                if a.changed || b.changed {
                    doc.amend_hotspot(x, y);
                }
            }
        }
    }

    /// Below the canvas: how it is shown.
    pub fn view_bar(&mut self, ui: &mut Ui, doc: &Document) {
        let animated = doc.cursor().is_some_and(Cursor::is_animated);
        let layout = Layout::right_to_left(Align::Center);
        let size = vec2(ui.available_width(), 28.0);
        ui.allocate_ui_with_layout(size, layout, |ui| {
            let zoom = match self.zoom {
                None => "Fit".to_owned(),
                Some(z) => format!("{:.0}%", z * 100.0),
            };
            let items = [
                (icon::MINUS, "", "Zoom out"),
                ("", zoom.as_str(), "Fit to window"),
                (icon::PLUS, "", "Zoom in"),
            ]
            .map(|(icon, text, name)| Command {
                icon,
                text,
                name,
                enabled: true,
            });
            match widgets::commands(ui, &items) {
                Some(0) => self.zoom_by(-1.0, Vec2::ZERO),
                Some(1) => {
                    self.zoom = None;
                    self.pan = Vec2::ZERO;
                }
                Some(_) => self.zoom_by(1.0, Vec2::ZERO),
                None => {}
            }
            if animated {
                let name = "Show previous frame";
                widgets::toggle(ui, &mut self.onion_skin, icon::STACK, name);
            }
            widgets::toggle(ui, &mut self.grid, icon::GRID_FOUR, "Pixel grid");
            widgets::toggle(ui, &mut self.guides, icon::CROSSHAIR_SIMPLE, "Centre marks");
        });
    }

    // ---- canvas ----

    pub fn canvas(
        &mut self,
        ui: &mut Ui,
        doc: &mut Document,
        art: &mut Art,
        actions: &mut Vec<Action>,
    ) {
        let Some(bitmap) = doc.bitmap().cloned() else {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() * 0.35);
                ui.heading(format!("No \"{}\" cursor yet", doc.role.label()));
                ui.colored_label(
                    colors(ui.ctx()).muted,
                    "The system's own cursor is kept for states you leave empty.",
                );
                ui.add_space(8.0);
                if widgets::button(ui, icon::PENCIL_SIMPLE, "Draw a new one").clicked() {
                    doc.set_cursor(Some(Cursor::blank(32)));
                }
                if widgets::button(ui, icon::DOWNLOAD_SIMPLE, "Import a cursor or image...")
                    .clicked()
                {
                    actions.push(Action::ImportCursor);
                }
            });
            return;
        };

        let (area, r) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Other, true, "Canvas"));
        let size = bitmap.size();
        let ppp = ui.ctx().pixels_per_point();
        let room = (area.size() - Vec2::splat(32.0)).min_elem();
        let fit = (room * ppp / size as f32).floor().max(1.0) / ppp;

        self.fit = fit;
        if r.contains_pointer() {
            let scroll = ui.input(|i| i.raw_scroll_delta.y);
            if scroll != 0.0 {
                let from_centre = r.hover_pos().unwrap_or(area.center()) - area.center();
                self.zoom_by(scroll.signum(), from_centre);
            }
        }
        if r.dragged_by(PointerButton::Middle) {
            self.pan += r.drag_delta();
        }

        let zoom = self.zoom.unwrap_or(fit);
        let (image, zoom) = place_image(area.center() + self.pan, size, zoom, ppp);
        let to_pixel = |at: Pos2| {
            let p = ((at - image.min) / zoom).floor();
            (p.x as i32, p.y as i32)
        };
        let outline = |(x, y, w, h): Area| {
            let corner = image.min + vec2(x as f32, y as f32) * zoom;
            Rect::from_min_size(corner, vec2(w as f32, h as f32) * zoom)
        };
        self.selection.follow(doc);
        let resizable = self
            .selection
            .area(doc)
            .filter(|_| self.tool == Tool::Select);
        let resizable = resizable.map(outline);
        self.handle_pointer(ui, &r, doc, to_pixel, resizable);

        let p = ui.painter_at(area);
        p.rect_filled(area, 0.0, colors(ui.ctx()).canvas);
        // Squares match the pixels, or groups of them when those are tiny.
        let mut cell = zoom;
        while cell < 8.0 {
            cell *= 2.0;
        }
        art.checker_sized(&p, image, cell);
        if let Some(b) = doc.cursor().filter(|_| self.backdrop).and_then(|c| {
            let behind = self.backdrop_of(c, doc.size)?;
            c.frame(behind, doc.frame)
        }) {
            art.bitmap(&p, b, image, Color32::from_white_alpha(90));
        }
        if let Some(before) = doc.frame.checked_sub(1).filter(|_| self.onion_skin)
            && let Some(b) = doc.cursor().and_then(|c| c.frame(doc.size, before))
        {
            art.bitmap(&p, b, image, Color32::from_white_alpha(70));
        }
        if let Some(b) = doc.bitmap() {
            art.bitmap(&p, b, image, Color32::WHITE);
        }
        if self.grid && zoom >= 7.0 {
            let line = Stroke::new(1.0, Color32::from_black_alpha(55));
            for i in 1..size {
                let d = i as f32 * zoom;
                p.vline(image.left() + d, image.y_range(), line);
                p.hline(image.x_range(), image.top() + d, line);
            }
        }
        let edge = Stroke::new(1.0, Color32::from_gray(120));
        p.rect_stroke(image, 0.0, edge, StrokeKind::Outside);

        if self.guides {
            centre_marks(&p, area, image);
        }

        if let Some(v) = doc.cursor().and_then(|c| c.variant(doc.size)) {
            let corner = image.min + vec2(v.hotspot.x as f32, v.hotspot.y as f32) * zoom;
            let pixel = Rect::from_min_size(corner, Vec2::splat(zoom));
            p.rect_stroke(
                pixel,
                0.0,
                Stroke::new(3.0, Color32::BLACK),
                StrokeKind::Outside,
            );
            let red = Color32::from_rgb(255, 70, 70);
            p.rect_stroke(pixel, 0.0, Stroke::new(1.5, red), StrokeKind::Outside);
        }
        if let Some(area) = self.selection.area(doc) {
            let c = outline(area);
            // Black and white dashes show up on any artwork.
            let (nw, ne, se, sw) = (
                c.left_top(),
                c.right_top(),
                c.right_bottom(),
                c.left_bottom(),
            );
            let outline = [nw, ne, se, sw, nw];
            p.add(Shape::line(
                outline.to_vec(),
                Stroke::new(2.0, Color32::BLACK),
            ));
            let white = Stroke::new(2.0, Color32::WHITE);
            p.extend(Shape::dashed_line(&outline, white, 5.0, 5.0));
            if self.tool == Tool::Select {
                let edge = Stroke::new(1.5, colors(ui.ctx()).accent);
                for (_, square) in handles(c) {
                    p.rect(square, 1.0, Color32::WHITE, edge, StrokeKind::Inside);
                    p.rect_stroke(
                        square,
                        1.0,
                        Stroke::new(1.0, Color32::BLACK),
                        StrokeKind::Outside,
                    );
                }
            }
        }
        if let Some(at) = r.hover_pos() {
            let (x, y) = to_pixel(at);
            let over_selection = self.tool == Tool::Select && self.selection.contains(doc, (x, y));
            let dragged = self.stroke.as_ref().map(|s| s.resizing.map(|r| r.0));
            let handle = dragged.unwrap_or_else(|| handle_at(resizable, at));
            ui.ctx().set_cursor_icon(if let Some(handle) = handle {
                handle_cursor(handle)
            } else if over_selection {
                CursorIcon::Move
            } else {
                CursorIcon::Crosshair
            });
            if bitmap.get(x, y).is_some() {
                let corner = image.min + vec2(x as f32, y as f32) * zoom;
                let pixel = Rect::from_min_size(corner, Vec2::splat(zoom));
                p.rect_stroke(
                    pixel,
                    0.0,
                    Stroke::new(1.0, Color32::WHITE),
                    StrokeKind::Inside,
                );
                let text = format!("{x}, {y}");
                let at = area.left_bottom() + vec2(8.0, -6.0);
                p.text(
                    at,
                    Align2::LEFT_BOTTOM,
                    text,
                    FontId::monospace(12.0),
                    colors(ui.ctx()).muted,
                );
            }
        }
        if let Some([from, to]) = self.ruler.filter(|[a, b]| a != b) {
            let middle = |(x, y): (i32, i32)| {
                image.min + (vec2(x as f32, y as f32) + Vec2::splat(0.5)) * zoom
            };
            draw_ruler(&p, area, [middle(from), middle(to)], &measured(from, to));
        }
    }

    fn handle_pointer(
        &mut self,
        ui: &Ui,
        r: &Response,
        doc: &mut Document,
        to_pixel: impl Fn(Pos2) -> (i32, i32),
        resizable: Option<Rect>,
    ) {
        let (primary, secondary) =
            ui.input(|i| (i.pointer.primary_down(), i.pointer.secondary_down()));
        let held = r.is_pointer_button_down_on() && (primary || secondary);
        let shift = ui.input(|i| i.modifiers.shift);
        let measure = self.ruler.is_some() || (self.stroke.is_none() && !primary && !shift);
        if held && secondary && measure {
            if let Some(at) = r.interact_pointer_pos().map(to_pixel) {
                let from = self.ruler.map_or(at, |r| r[0]);
                self.ruler = Some([from, at]);
            }
            return;
        }
        if self.ruler.take().is_some() {
            return;
        }
        // A quick click can press and release within a single frame.
        let quick_click = self.stroke.is_none() && r.clicked();
        if held || quick_click {
            let Some(pos) = r.interact_pointer_pos() else {
                return;
            };
            let at = to_pixel(pos);
            if self.stroke.is_none() {
                self.begin(doc, at, secondary && !primary);
                if let Some(s) = &mut self.stroke {
                    let area = self.selection.area(doc);
                    s.resizing = handle_at(resizable, pos).zip(area);
                }
            }
            self.continue_to(doc, at, !shift);
        }
        if !held {
            self.stroke = None;
        }
    }

    fn begin(&mut self, doc: &mut Document, at: (i32, i32), erase: bool) {
        self.playing = None;
        let Some(base) = doc.bitmap().cloned() else {
            return;
        };
        let mut moving_from = None;
        match self.tool {
            Tool::Pick => {}
            Tool::Select => {
                if self.selection.contains(doc, at) {
                    moving_from = self.selection.area(doc).map(|(x, y, ..)| (x, y));
                }
            }
            _ => doc.checkpoint(),
        }
        if self.tool == Tool::Fill {
            let color = if erase { [0; 4] } else { self.color };
            doc.amend_bitmap(|b| b.flood_fill(at.0, at.1, color));
        }
        self.stroke = Some(ActiveStroke {
            start: at,
            last: at,
            moving_from,
            resizing: None,
            dragged: false,
            base,
            erase,
        });
    }

    fn continue_to(&mut self, doc: &mut Document, at: (i32, i32), keep: bool) {
        let Some(s) = &mut self.stroke else { return };
        let brush = self.brush;
        let color = if s.erase || self.tool == Tool::Eraser {
            [0; 4]
        } else {
            self.color
        };
        match self.tool {
            Tool::Pencil | Tool::Eraser => {
                let from = s.last;
                doc.amend_bitmap(|b| b.line(from, at, brush, color));
            }
            Tool::Line | Tool::Rectangle => {
                let mut next = (*s.base).clone();
                if self.tool == Tool::Line {
                    next.line(s.start, at, brush, color);
                } else {
                    next.rect(s.start, at, brush, color);
                }
                doc.amend_bitmap(|b| *b = next);
            }
            Tool::Select if s.resizing.is_some() => {
                if let Some((handle, area)) = s.resizing.filter(|_| at != s.start || s.dragged) {
                    if !s.dragged {
                        self.selection.lift(doc);
                        s.dragged = true;
                    }
                    let by = (at.0 - s.start.0, at.1 - s.start.1);
                    let max = 4 * s.base.size() as i32;
                    let area = selection::resized(area, handle, by, keep, max);
                    self.selection.resize_to(doc, area);
                }
            }
            Tool::Select => match s.moving_from {
                Some((x, y)) => {
                    if at != s.last {
                        // Lift on the first movement, so a plain click changes nothing.
                        if !s.dragged {
                            self.selection.lift(doc);
                            s.dragged = true;
                        }
                        let (dx, dy) = (at.0 - s.start.0, at.1 - s.start.1);
                        self.selection.move_to(doc, x + dx, y + dy);
                    }
                }
                None => {
                    if at != s.start || s.dragged {
                        s.dragged = true;
                        self.selection.drag_out(doc, s.start, at);
                    } else {
                        // A click outside deselects.
                        self.selection.clear();
                    }
                }
            },
            Tool::Move => {
                let next = s.base.shifted(at.0 - s.start.0, at.1 - s.start.1);
                doc.amend_bitmap(|b| *b = next);
            }
            Tool::Pick => {
                if let Some(c) = s.base.get(at.0, at.1).filter(|c| c[3] > 0) {
                    self.color = c;
                }
            }
            Tool::Hotspot => {
                doc.amend_hotspot(at.0.max(0) as u32, at.1.max(0) as u32);
            }
            Tool::Fill => {}
        }
        s.last = at;
    }

    // ---- bottom: animation frames ----

    pub fn frames(&mut self, ui: &mut Ui, doc: &mut Document, art: &mut Art) {
        let muted = colors(ui.ctx()).muted;
        let Some(cursor) = doc.cursor().cloned() else {
            ui.colored_label(muted, "Animation frames appear here.");
            return;
        };
        let count = cursor.frame_count();
        if count == 1 {
            self.playing = None;
        }
        let now = ui.input(|i| i.time);
        if let Some(start) = self.playing {
            doc.frame = cursor.frame_at(((now - start) * 1000.0) as u64);
            crate::art::next_frame(ui.ctx());
        }
        ui.horizontal_top(|ui| {
            let (symbol, name) = match self.playing {
                Some(_) => (icon::PAUSE, "Stop"),
                None => (icon::PLAY, "Play"),
            };
            let size = vec2(40.0, THUMB);
            if widgets::tile_button(ui, count > 1, symbol, name, size).clicked() {
                self.playing = match self.playing {
                    Some(_) => None,
                    None => Some(now),
                };
            }
            ScrollArea::horizontal().auto_shrink(false).show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    for i in 0..count {
                        self.frame_tile(ui, doc, art, &cursor, i);
                    }
                    let size = Vec2::splat(THUMB);
                    if widgets::tile_button(ui, true, icon::PLUS, "Add frame", size).clicked() {
                        self.duplicate_frame(doc, doc.frame);
                    }
                    if count == 1 {
                        ui.colored_label(muted, "Add a frame to animate this cursor");
                    }
                });
            });
        });
    }

    fn duplicate_frame(&mut self, doc: &mut Document, frame: usize) {
        self.playing = None;
        doc.change(|c| c.duplicate_frame(frame));
        // Unchanged if the cursor already has as many frames as it can.
        doc.frame = (frame + 1).min(doc.cursor().map_or(0, |c| c.frame_count() - 1));
    }

    fn frame_tile(
        &mut self,
        ui: &mut Ui,
        doc: &mut Document,
        art: &mut Art,
        cursor: &Cursor,
        i: usize,
    ) {
        let count = cursor.frame_count();
        let animated = count > 1;
        let (rect, _) = ui.allocate_exact_size(vec2(THUMB, THUMB + 22.0), Sense::hover());
        if i == doc.frame && std::mem::take(&mut self.reveal_frame) {
            ui.scroll_to_rect(rect, None);
        }
        if !ui.is_rect_visible(rect) {
            return;
        }
        let thumb = Rect::from_min_size(rect.min, Vec2::splat(THUMB));
        let r = ui.interact(thumb, ui.id().with(("frame", i)), Sense::click_and_drag());
        r.widget_info(|| {
            let name = format!("Frame {}", i + 1);
            WidgetInfo::selected(WidgetType::SelectableLabel, true, i == doc.frame, name)
        });
        let accent = colors(ui.ctx()).accent;
        let p = ui.painter();
        art.checker(p, thumb);
        if let Some(b) = cursor.frame(doc.size, i) {
            art.bitmap(p, b, thumb.shrink(2.0), Color32::WHITE);
        }
        if i == doc.frame || r.hovered() {
            let width = if i == doc.frame { 2.0 } else { 1.0 };
            p.rect_stroke(thumb, 2.0, Stroke::new(width, accent), StrokeKind::Inside);
        }

        if animated {
            // Looks like a caption until hovered, but can be dragged or typed in.
            let at = Rect::from_min_max(pos2(rect.left(), thumb.bottom() + 3.0), rect.max);
            let mut ms = cursor.durations_ms()[i];
            let mut child = ui.new_child(UiBuilder::new().max_rect(at).id_salt(("ms", i)));
            let quiet = &mut child.visuals_mut().widgets.inactive;
            quiet.weak_bg_fill = Color32::TRANSPARENT;
            quiet.bg_stroke = Stroke::NONE;
            child.spacing_mut().button_padding = vec2(1.0, 1.0);
            child.spacing_mut().interact_size = at.size();
            child.style_mut().override_font_id = Some(FontId::proportional(11.5));
            let field = DragValue::new(&mut ms).range(1..=60_000).suffix(" ms");
            let time = child.add_sized(at.size(), field);
            // A whole drag is one undo step, and so is each typed value.
            if time.drag_started() || (time.changed() && !time.dragged()) {
                doc.checkpoint();
            }
            if time.changed() {
                self.playing = None;
                doc.amend(|c| c.set_duration(i, ms));
            }
            time.on_hover_text("How long this frame shows. Drag, or click to type.");
        }

        if r.clicked() || r.secondary_clicked() {
            self.playing = None;
            doc.frame = i;
        }
        if animated && (r.dragged() || r.drag_stopped()) {
            self.playing = None;
            // The gap between frames nearest the pointer; 0 is before the first.
            let step = THUMB + ui.spacing().item_spacing.x;
            let first = rect.left() - i as f32 * step;
            let x = r.interact_pointer_pos().map_or(rect.left(), |at| at.x);
            let gap = ((x - first) / step).round().clamp(0.0, count as f32) as usize;
            if r.drag_stopped() {
                let to = if gap > i { gap - 1 } else { gap };
                if to != i {
                    doc.change(|c| c.move_frame(i, to));
                }
                doc.frame = to;
            } else {
                let x = first + gap as f32 * step - ui.spacing().item_spacing.x / 2.0;
                let line = Stroke::new(3.0, accent);
                ui.painter().vline(x, thumb.y_range(), line);
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
        }
        widgets::show_menu(Popup::context_menu(&r), |ui| {
            if widgets::menu_item(ui, true, icon::COPY, "Duplicate").clicked() {
                self.duplicate_frame(doc, i);
            }
            let ms = cursor.durations_ms()[i];
            let all = format!("Use {ms} ms for every frame");
            if widgets::menu_item(ui, animated, icon::CLOCK, &all).clicked() {
                doc.change(|c| (0..count).for_each(|i| c.set_duration(i, ms)));
            }
            ui.separator();
            if widgets::danger_item(ui, animated, icon::TRASH, "Delete frame").clicked() {
                doc.change(|c| c.remove_frame(i));
            }
        });
    }

    // ---- right: trying it out, sizes and colours ----

    pub fn properties(&mut self, ui: &mut Ui, doc: &mut Document, art: &mut Art) {
        let muted = colors(ui.ctx()).muted;
        if let Some(cursor) = doc.cursor().cloned() {
            ui.colored_label(muted, "Try it here");
            let size = vec2(ui.available_width(), 88.0);
            let (rect, r) = ui.allocate_exact_size(size, Sense::hover());
            let (light, dark) = rect.split_left_right_at_fraction(0.5);
            let p = ui.painter();
            p.rect_filled(light, 0.0, Color32::from_gray(245));
            p.rect_filled(dark, 0.0, Color32::from_gray(24));
            match r.hover_pos() {
                Some(at) => art.as_pointer(ui.ctx(), &cursor, at, 32),
                None => {
                    art.cursor_in(p, &cursor, light, 48);
                    art.cursor_in(p, &cursor, dark, 48);
                }
            }
            ui.add_space(12.0);

            ui.colored_label(muted, "Size");
            self.sizes(ui, doc, &cursor);
            if cursor.sizes().count() > 1 {
                widgets::text_toggle(ui, &mut doc.all_sizes, icon::LINK, "Edit all sizes")
                    .on_hover_text(
                        "What you change at one size also changes at the others. \
                         Turn it off to draw a size differently.",
                    );
                self.backdrop_picker(ui, doc.size, &cursor);
            }
            ui.add_space(12.0);
        }

        ui.colored_label(muted, "Colour");
        ui.spacing_mut().interact_size = vec2(ui.available_width(), 30.0);
        ui.color_edit_button_srgba_unmultiplied(&mut self.color);
        let gap = 4.0;
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
        ui.spacing_mut().interact_size.y = 22.0;
        let width = ((ui.available_width() + gap) / 5.0 - gap).floor();
        for row in PALETTE.chunks(5) {
            ui.horizontal(|ui| {
                for c in row {
                    let (rect, r) = ui.allocate_exact_size(vec2(width, 22.0), Sense::click());
                    let p = ui.painter();
                    p.rect_filled(rect, 3.0, Color32::from_rgb(c[0], c[1], c[2]));
                    let theme = colors(ui.ctx());
                    let line = if self.color == *c || r.hovered() {
                        Stroke::new(2.0, theme.accent)
                    } else {
                        Stroke::new(1.0, theme.outline)
                    };
                    p.rect_stroke(rect, 3.0, line, StrokeKind::Inside);
                    if r.clicked() {
                        self.color = *c;
                    }
                }
            });
        }
        ui.add_space(8.0);
        self.swatches.ui(ui, &mut self.color);
    }

    /// The size to show behind `size`: the one picked, or else the next one down.
    pub fn backdrop_of(&self, cursor: &Cursor, size: u32) -> Option<u32> {
        let others = || cursor.sizes().filter(|s| *s != size);
        (self.backdrop_size.filter(|s| others().any(|o| o == *s)))
            .or_else(|| others().filter(|s| *s < size).max())
            .or_else(|| others().min())
    }

    fn backdrop_picker(&mut self, ui: &mut Ui, size: u32, cursor: &Cursor) {
        let name = "Show a size behind";
        widgets::text_toggle(ui, &mut self.backdrop, icon::STACK, name).on_hover_text(
            "Another size as a faint guide to draw over. It isn't part of the cursor.",
        );
        let Some(shown) = self.backdrop_of(cursor, size).filter(|_| self.backdrop) else {
            return;
        };
        let others = cursor.sizes().filter(|s| *s != size);
        widgets::menu(ui, icon::CARET_DOWN, &format!("Behind: {shown}"), |ui| {
            for other in others {
                let text = format!("Show {other} behind");
                if widgets::menu_choice(ui, other == shown, &text).clicked() {
                    self.backdrop_size = Some(other);
                }
            }
        });
    }

    fn sizes(&mut self, ui: &mut Ui, doc: &mut Document, cursor: &Cursor) {
        enum Change {
            Add(u32),
            Remove(u32),
            RedrawFrom(u32),
        }
        let sizes: Vec<u32> = cursor.sizes().collect();
        let several = sizes.len() > 1;
        let (mut add, mut other) = (None, None);
        let mut start = match self.new_size {
            StartFrom::Size(s) if !sizes.contains(&s) => StartFrom::Closest,
            start => start,
        };
        let picked = widgets::size_strip(
            ui,
            &sizes,
            doc.size,
            |ui| {
                let muted = colors(ui.ctx()).muted;
                ui.colored_label(muted, "Start with");
                let closest = match several {
                    true => "A copy of the closest size".into(),
                    false => format!("A copy of {}", sizes[0]),
                };
                let copies = sizes.iter().filter(|_| several);
                let choices = [(StartFrom::Closest, closest)]
                    .into_iter()
                    .chain(copies.map(|s| (StartFrom::Size(*s), format!("A copy of {s}"))))
                    .chain([(StartFrom::Empty, "An empty drawing".into())]);
                for (choice, text) in choices {
                    if widgets::menu_choice(ui, start == choice, &text).clicked() {
                        start = choice;
                    }
                }
                ui.separator();
                ui.colored_label(muted, "Size to add");
                for size in [16, 24].into_iter().chain(STANDARD_SIZES).chain([256]) {
                    let name = format!("{size} x {size}");
                    if !sizes.contains(&size)
                        && widgets::menu_item(ui, true, icon::PLUS, &name).clicked()
                    {
                        add = Some(Change::Add(size));
                        ui.close();
                    }
                }
            },
            |ui, size| {
                let redraw = format!("Redraw other sizes from {size}");
                if widgets::menu_item(ui, several, icon::ARROWS_CLOCKWISE, &redraw).clicked() {
                    other = Some(Change::RedrawFrom(size));
                }
                let remove = format!("Remove {size} x {size}");
                if widgets::menu_item(ui, several, icon::TRASH, &remove).clicked() {
                    other = Some(Change::Remove(size));
                }
            },
        );
        self.new_size = start;
        if let Some(size) = picked.filter(|s| *s != doc.size) {
            doc.size = size;
            self.reset_view();
        }
        match add.or(other) {
            Some(Change::Add(size)) => {
                doc.change(|c| match start {
                    StartFrom::Closest => c.add_size(size),
                    StartFrom::Size(from) => c.add_size_from(size, from),
                    StartFrom::Empty => c.add_empty_size(size),
                });
                if start == StartFrom::Empty {
                    // To be drawn by itself, over the size that was open.
                    doc.all_sizes = false;
                    self.backdrop = true;
                    self.backdrop_size = Some(doc.size);
                }
                doc.size = size;
                self.reset_view();
            }
            Some(Change::Remove(size)) => {
                doc.change(|c| c.remove_size(size));
                self.reset_view();
            }
            Some(Change::RedrawFrom(size)) => doc.change(|c| c.rebuild_sizes_from(size)),
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_are_told_in_words() {
        assert_eq!(
            measured((2, 2), (5, 6)),
            "5.0 px apart\n3 right, 4 down\nCovers 4 x 5"
        );
        assert_eq!(measured((9, 3), (2, 3)), "7 px apart\n7 left\nCovers 8 x 1");
        assert_eq!(measured((1, 8), (1, 0)), "8 px apart\n8 up\nCovers 1 x 9");
    }

    #[test]
    fn pixel_edges_land_on_screen_pixels() {
        for ppp in [1.0, 1.25, 1.4, 1.5, 1.75, 2.0] {
            for step in 0..40 {
                let center = pos2(400.3 + step as f32 * 0.37, 311.9);
                let (image, zoom) = place_image(center, 32, 1.0 + step as f32 * 1.6, ppp);
                for i in 0..=32 {
                    for start in [image.left(), image.top()] {
                        let edge = (start + i as f32 * zoom) * ppp;
                        assert!((edge - edge.round()).abs() < 0.01, "{edge} at {ppp}");
                    }
                }
            }
        }
    }
}
