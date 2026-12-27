//! The app's own metallic controls, and the symbol for each cursor state.

use crate::style::{Colors, Metal, colors};
use cursor_core::Role;
use eframe::egui::*;
pub use egui_phosphor::regular as icon;
use std::ops::RangeInclusive;

const HEIGHT: f32 = 28.0;
const RADIUS: u8 = 4;
const FONT: f32 = 13.5;

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Raised,
    Accent,
    Danger,
    /// Only shows its surface when hovered, for menus and lists.
    Flat,
    FlatDanger,
    /// Flat, sitting on something accent-coloured.
    FlatOnAccent,
}

struct MetalButton<'a> {
    icon: &'a str,
    text: &'a str,
    /// Spoken name; also the tooltip-free way tests find a button.
    name: &'a str,
    look: Look,
    selected: Option<bool>,
    min_size: Vec2,
    corners: CornerRadius,
    left_aligned: bool,
    /// Put the icon after the text.
    icon_last: bool,
    /// Small text in the corner, such as a tool's number key.
    badge: &'a str,
    padding: f32,
}

impl<'a> MetalButton<'a> {
    fn new(icon: &'a str, text: &'a str) -> Self {
        Self {
            icon,
            text,
            name: text,
            look: Look::Raised,
            selected: None,
            min_size: vec2(0.0, HEIGHT),
            corners: CornerRadius::same(RADIUS),
            left_aligned: false,
            icon_last: false,
            badge: "",
            padding: if text.is_empty() { 7.0 } else { 10.0 },
        }
    }
}

impl Widget for MetalButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let c = colors(ui.ctx());
        let layout = |s: &str, size: f32| {
            let font = FontId::proportional(size);
            ui.painter()
                .layout_no_wrap(s.to_owned(), font, Color32::PLACEHOLDER)
        };
        let symbol = layout(self.icon, 16.0);
        let text = layout(self.text, FONT);
        let both = !self.icon.is_empty() && !self.text.is_empty();
        let gap = if both { 6.0 } else { 0.0 };
        let content = symbol.size().x + gap + text.size().x;
        let padding = self.padding;
        let size = vec2(content + 2.0 * padding, 0.0).max(self.min_size);
        let (rect, r) = ui.allocate_exact_size(size, Sense::click());

        let enabled = ui.is_enabled();
        r.widget_info(|| match self.selected {
            Some(on) => WidgetInfo::selected(WidgetType::SelectableLabel, enabled, on, self.name),
            None => WidgetInfo::labeled(WidgetType::Button, enabled, self.name),
        });
        if !ui.is_rect_visible(rect) {
            return r;
        }
        let accent = self.look == Look::Accent || self.selected == Some(true);
        let p = ui.painter();
        let flat = matches!(
            self.look,
            Look::Flat | Look::FlatDanger | Look::FlatOnAccent
        );
        let raised = accent || !flat || r.hovered() || r.has_focus();
        if raised {
            surface(p, rect, self.corners, c, accent, &r);
        }
        let color = match self.look {
            _ if accent => c.on_accent,
            Look::Danger | Look::FlatDanger => c.danger,
            Look::FlatOnAccent if !raised => c.on_accent,
            _ => c.text,
        };
        let left = if self.left_aligned {
            rect.left() + padding
        } else {
            rect.center().x - content / 2.0
        };
        // A pressed button moves its label down with it.
        let y = rect.center().y
            + if r.is_pointer_button_down_on() {
                1.0
            } else {
                0.0
            };
        let at = |x: f32, g: &Galley| pos2(x, y - g.size().y / 2.0).round();
        let (icon_x, text_x) = if self.icon_last {
            (left + text.size().x + gap, left)
        } else {
            (left, left + symbol.size().x + gap)
        };
        p.galley(at(icon_x, &symbol), symbol, color);
        p.galley(at(text_x, &text), text, color);
        if !self.badge.is_empty() {
            let corner = rect.right_bottom() - vec2(4.0, 1.0);
            let font = FontId::proportional(10.5);
            p.text(corner, Align2::RIGHT_BOTTOM, self.badge, font, color);
        }
        r
    }
}

/// Draw a control's body in the state its response is in.
fn surface(p: &Painter, rect: Rect, corners: CornerRadius, c: &Colors, accent: bool, r: &Response) {
    let down = r.is_pointer_button_down_on();
    let fill = match (accent, down, r.hovered()) {
        (false, true, _) => c.metal_down,
        (false, _, true) => c.metal_hover,
        (false, _, _) => c.metal,
        (true, true, _) => c.accent_down,
        (true, _, true) => c.accent_hover,
        (true, _, _) => c.accent_metal,
    };
    metal(p, rect, corners, &fill);
    if down {
        let y = rect.top() + 1.5;
        p.hline(rect.x_range().shrink(2.0), y, Stroke::new(2.0, c.shadow));
    } else {
        let shine = if accent {
            Color32::from_white_alpha(70)
        } else {
            c.shine
        };
        let line = Stroke::new(1.0, shine);
        p.rect_stroke(
            rect.shrink(1.0),
            corners - CornerRadius::same(1),
            line,
            StrokeKind::Inside,
        );
    }
    let outline = if accent { c.accent_outline } else { c.outline };
    p.rect_stroke(rect, corners, Stroke::new(1.0, outline), StrokeKind::Inside);
    if r.has_focus() {
        let ring = Stroke::new(2.0, c.accent);
        p.rect_stroke(rect.expand(1.0), corners, ring, StrokeKind::Outside);
    }
}

/// A two-part gradient with rounded corners, built as horizontal slices.
/// The outline drawn over it hides the slices' hard edges.
fn metal(p: &Painter, rect: Rect, corners: CornerRadius, fill: &Metal) {
    let radius = [corners.nw, corners.ne, corners.sw, corners.se]
        .into_iter()
        .max()
        .unwrap_or(0);
    let middle = rect.center().y;
    let mut rows: Vec<(f32, Color32)> = Vec::new();
    let steps = (0..=radius).map(f32::from);
    rows.extend(steps.clone().map(|d| {
        let t = d / (rect.height() / 2.0);
        (rect.top() + d, fill[0].lerp_to_gamma(fill[1], t))
    }));
    rows.extend([(middle, fill[1]), (middle, fill[2])]);
    rows.extend(steps.rev().map(|d| {
        let t = d / (rect.height() / 2.0);
        (rect.bottom() - d, fill[3].lerp_to_gamma(fill[2], t))
    }));

    // How far a rounded corner cuts into the row that is `d` from the edge.
    let inset = |corner: u8, d: f32| {
        let r = f32::from(corner);
        if d >= r {
            0.0
        } else {
            r - (r * r - (r - d) * (r - d)).sqrt()
        }
    };
    let mut mesh = Mesh::default();
    for (i, (y, color)) in rows.iter().enumerate() {
        let (left, right, d) = if *y < middle {
            (corners.nw, corners.ne, y - rect.top())
        } else {
            (corners.sw, corners.se, rect.bottom() - y)
        };
        mesh.colored_vertex(pos2(rect.left() + inset(left, d), *y), *color);
        mesh.colored_vertex(pos2(rect.right() - inset(right, d), *y), *color);
        if i > 0 {
            let n = i as u32 * 2;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
    p.add(mesh);
}

// ---- buttons ----

pub fn button(ui: &mut Ui, icon: &str, text: &str) -> Response {
    button_if(ui, true, icon, text)
}
pub fn button_if(ui: &mut Ui, enabled: bool, icon: &str, text: &str) -> Response {
    ui.add_enabled(enabled, MetalButton::new(icon, text))
}
pub fn primary_button(ui: &mut Ui, icon: &str, text: &str) -> Response {
    ui.add(MetalButton {
        look: Look::Accent,
        ..MetalButton::new(icon, text)
    })
}
pub fn danger_button(ui: &mut Ui, icon: &str, text: &str) -> Response {
    ui.add(MetalButton {
        look: Look::Danger,
        ..MetalButton::new(icon, text)
    })
}

/// Just an icon; `name` is its tooltip and spoken name.
pub fn icon_button(ui: &mut Ui, icon: &str, name: &str) -> Response {
    let b = MetalButton {
        name,
        ..MetalButton::new(icon, "")
    };
    ui.add(b).on_hover_text(name)
}
pub fn toggle(ui: &mut Ui, on: &mut bool, icon: &str, name: &str) {
    let b = MetalButton {
        name,
        selected: Some(*on),
        ..MetalButton::new(icon, "")
    };
    if ui.add(b).on_hover_text(name).clicked() {
        *on = !*on;
    }
}
/// The same, with its name written on it.
pub fn text_toggle(ui: &mut Ui, on: &mut bool, icon: &str, text: &str) -> Response {
    let r = ui.add(MetalButton {
        selected: Some(*on),
        ..MetalButton::new(icon, text)
    });
    if r.clicked() {
        *on = !*on;
    }
    r
}
pub fn tool_button(
    ui: &mut Ui,
    selected: bool,
    icon: &str,
    name: &str,
    hint: &str,
    badge: &str,
) -> Response {
    let b = MetalButton {
        name,
        selected: Some(selected),
        badge,
        min_size: Vec2::splat(34.0),
        ..MetalButton::new(icon, "")
    };
    ui.add(b).on_hover_text(hint)
}
/// A bigger icon-only button, for beside thumbnails.
pub fn tile_button(ui: &mut Ui, enabled: bool, icon: &str, name: &str, size: Vec2) -> Response {
    let b = MetalButton {
        name,
        min_size: size,
        ..MetalButton::new(icon, "")
    };
    ui.add_enabled(enabled, b).on_hover_text(name)
}
/// Three dots on a selected (accent-coloured) row.
pub fn row_dots(ui: &mut Ui, rect: Rect, name: &str) -> Response {
    let b = MetalButton {
        name,
        look: Look::FlatOnAccent,
        min_size: rect.size(),
        padding: 3.0,
        ..MetalButton::new(icon::DOTS_THREE, "")
    };
    ui.put(rect, b).on_hover_text(name)
}

/// A [`menu_item`] that is one of a few choices.
pub fn menu_choice(ui: &mut Ui, on: bool, text: &str) -> Response {
    let symbol = if on { icon::RADIO_BUTTON } else { icon::CIRCLE };
    menu_item(ui, true, symbol, text)
}

/// Every menu opens through here. Its items touch, so the highlight moves straight from
/// one to the next.
pub fn show_menu(popup: Popup, content: impl FnOnce(&mut Ui)) {
    popup.show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        content(ui);
    });
}
/// A button that opens a list of [`menu_item`]s.
pub fn menu(ui: &mut Ui, icon: &str, text: &str, content: impl FnOnce(&mut Ui)) {
    let r = button(ui, icon, text);
    show_menu(Popup::menu(&r), content);
}
/// The same, showing only an icon.
pub fn icon_menu(ui: &mut Ui, icon: &str, name: &str, content: impl FnOnce(&mut Ui)) {
    let r = icon_button(ui, icon, name);
    show_menu(Popup::menu(&r), content);
}
/// A title that opens a menu.
pub fn title_menu(ui: &mut Ui, title: &str, name: &str, content: impl FnOnce(&mut Ui)) {
    let r = ui.add(MetalButton {
        name,
        look: Look::Flat,
        icon_last: true,
        ..MetalButton::new(icon::CARET_DOWN, title)
    });
    show_menu(Popup::menu(&r), content);
}
pub fn menu_item(ui: &mut Ui, enabled: bool, icon: &str, text: &str) -> Response {
    let b = MetalButton {
        look: Look::Flat,
        left_aligned: true,
        min_size: vec2(230.0, HEIGHT),
        ..MetalButton::new(icon, text)
    };
    ui.add_enabled(enabled, b)
}
pub fn danger_item(ui: &mut Ui, enabled: bool, icon: &str, text: &str) -> Response {
    let b = MetalButton {
        look: Look::FlatDanger,
        left_aligned: true,
        min_size: vec2(230.0, HEIGHT),
        ..MetalButton::new(icon, text)
    };
    ui.add_enabled(enabled, b)
}

// ---- joined groups ----

/// One choice in a [`joined`] group.
pub struct Choice<'a, T> {
    pub value: T,
    pub icon: &'a str,
    pub text: &'a str,
}

/// Buttons sharing their edges, one of them selected. Returns the one clicked.
/// Zero `width` sizes each to its label.
pub fn joined<T: Copy + PartialEq>(
    ui: &mut Ui,
    width: f32,
    current: T,
    choices: &[Choice<T>],
) -> Option<T> {
    ui.horizontal(|ui| {
        // Overlap by one pixel so neighbours share an outline.
        ui.spacing_mut().item_spacing.x = -1.0;
        let mut clicked = None;
        for (i, choice) in choices.iter().enumerate() {
            let r = ui.add(MetalButton {
                selected: Some(choice.value == current),
                min_size: vec2(width, HEIGHT),
                corners: row_corners(i, choices.len()),
                ..MetalButton::new(choice.icon, choice.text)
            });
            if r.clicked() {
                clicked = Some(choice.value);
            }
        }
        clicked
    })
    .inner
}

/// Rounding for item `i` of a joined row.
fn row_corners(i: usize, count: usize) -> CornerRadius {
    let (first, last) = (i == 0, i + 1 == count);
    let round = |yes| if yes { RADIUS } else { 0 };
    CornerRadius {
        nw: round(first),
        sw: round(first),
        ne: round(last),
        se: round(last),
    }
}

pub struct Command<'a> {
    pub icon: &'a str,
    pub text: &'a str,
    pub name: &'a str,
    pub enabled: bool,
}

/// Joined buttons that each do something. Returns the index of the one clicked.
pub fn commands(ui: &mut Ui, items: &[Command]) -> Option<usize> {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = -1.0;
        let mut clicked = None;
        // Read the same way round when placed against a right edge.
        let mut order: Vec<_> = items.iter().enumerate().collect();
        if ui.layout().prefer_right_to_left() {
            order.reverse();
        }
        for (i, c) in order {
            let b = MetalButton {
                name: c.name,
                corners: row_corners(i, items.len()),
                ..MetalButton::new(c.icon, c.text)
            };
            if ui.add_enabled(c.enabled, b).on_hover_text(c.name).clicked() {
                clicked = Some(i);
            }
        }
        clicked
    })
    .inner
}

/// A cursor's sizes in joined rows of four, ending with a "+" menu.
/// Each size also has a right-click menu. Returns the size picked.
pub fn size_strip(
    ui: &mut Ui,
    sizes: &[u32],
    current: u32,
    add_menu: impl FnOnce(&mut Ui),
    mut size_menu: impl FnMut(&mut Ui, u32),
) -> Option<u32> {
    const COLUMNS: usize = 4;
    let cells: Vec<Option<u32>> = sizes.iter().copied().map(Some).chain([None]).collect();
    let width = (ui.available_width() / COLUMNS as f32).floor();
    let (mut picked, mut add_button) = (None, None);
    for row in cells.chunks(COLUMNS) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = -1.0;
            for (i, cell) in row.iter().enumerate() {
                let corners = row_corners(i, row.len());
                let min_size = vec2(width, HEIGHT);
                let Some(size) = *cell else {
                    let r = ui.add(MetalButton {
                        name: "Add a size",
                        corners,
                        min_size,
                        ..MetalButton::new(icon::PLUS, "")
                    });
                    add_button = Some(r.on_hover_text("Add a size"));
                    continue;
                };
                let r = ui.add(MetalButton {
                    selected: Some(size == current),
                    corners,
                    min_size,
                    padding: 4.0,
                    ..MetalButton::new("", &size.to_string())
                });
                if r.clicked() || r.secondary_clicked() {
                    picked = Some(size);
                }
                show_menu(Popup::context_menu(&r), |ui| size_menu(ui, size));
                if sizes.len() > 1 {
                    r.on_hover_text(
                        "Right-click to redraw the other sizes from this one, or to remove it.",
                    );
                }
            }
        });
    }
    if let Some(r) = add_button {
        // Its first items are choices, so it stays open until a size is picked.
        let behavior = PopupCloseBehavior::CloseOnClickOutside;
        show_menu(Popup::menu(&r).close_behavior(behavior), add_menu);
    }
    picked
}

// ---- values ----

#[derive(Default)]
pub struct Stepped {
    /// A new change starts here: the moment to record an undo step.
    pub started: bool,
    pub changed: bool,
}

/// A number with minus and plus buttons. It can also be dragged or typed.
pub fn stepper<N: emath::Numeric>(
    ui: &mut Ui,
    name: &str,
    value: &mut N,
    range: RangeInclusive<N>,
    step: f64,
    affix: (&str, &str),
) -> Stepped {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = -1.0;
        let mut out = Stepped::default();
        let (min, max) = (range.start().to_f64(), range.end().to_f64());
        let now = value.to_f64();
        let mut nudge = |ui: &mut Ui, symbol: &str, verb: &str, to: f64, corners| {
            let to = to.clamp(min, max);
            let r = ui.add_enabled(
                to != now,
                MetalButton {
                    name: &format!("{verb} {name}"),
                    corners,
                    padding: 4.0,
                    ..MetalButton::new(symbol, "")
                },
            );
            if r.clicked() {
                *value = N::from_f64(to);
                out = Stepped {
                    started: true,
                    changed: true,
                };
            }
        };
        let left = CornerRadius {
            nw: RADIUS,
            sw: RADIUS,
            ne: 0,
            se: 0,
        };
        nudge(ui, icon::MINUS, "Decrease", now - step, left);

        let (rect, _) = ui.allocate_exact_size(vec2(affix_width(affix), HEIGHT), Sense::hover());
        // Filled in below, once both buttons have had their turn with the value.
        let right = CornerRadius {
            ne: RADIUS,
            se: RADIUS,
            nw: 0,
            sw: 0,
        };
        nudge(ui, icon::PLUS, "Increase", now + step, right);

        let mut field = ui.new_child(UiBuilder::new().max_rect(rect));
        let w = &mut field.visuals_mut().widgets;
        for w in [&mut w.inactive, &mut w.hovered, &mut w.active] {
            w.corner_radius = CornerRadius::ZERO;
        }
        field.spacing_mut().button_padding = vec2(2.0, 4.0);
        field.spacing_mut().interact_size = rect.size();
        let drag = DragValue::new(value)
            .range(range)
            .prefix(affix.0)
            .suffix(affix.1);
        let r = field.add_sized(rect.size(), drag);
        // A whole drag is one undo step, and so is each typed value.
        out.started |= r.drag_started() || (r.changed() && !r.dragged());
        out.changed |= r.changed();
        out
    })
    .inner
}

fn affix_width((prefix, suffix): (&str, &str)) -> f32 {
    30.0 + 9.0 * (prefix.len() + suffix.len()) as f32
}

/// One line of text from `left`, cut short with dots at the end of `row`.
/// Centred vertically in `row`.
pub fn text_line(ui: &Ui, text: &str, size: f32, left: f32, row: Rect, color: Color32) {
    let font = FontId::proportional(size);
    let mut job = text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = text::TextWrapping::truncate_at_width(row.right() - left - 8.0);
    let galley = ui.painter().layout_job(job);
    let at = pos2(left, row.center().y - galley.size().y / 2.0);
    ui.painter().galley(at.round(), galley, color);
}

/// A labelled slider from `-reach` to `reach`, on a track coloured by `track` (given 0 to
/// 1). Arrow keys move it too, and a double-click puts it back in the middle.
pub fn slider(
    ui: &mut Ui,
    name: &str,
    value: &mut f32,
    reach: f32,
    unit: &str,
    track: impl Fn(f32) -> Color32,
) {
    let width = ui.available_width();
    let (rect, mut r) = ui.allocate_exact_size(vec2(width, 38.0), Sense::click_and_drag());
    let bar = Rect::from_min_max(
        rect.left_top() + vec2(6.0, 23.0),
        rect.right_top() + vec2(-6.0, 32.0),
    );
    let old = *value;
    if r.double_clicked() {
        *value = 0.0;
    } else if (r.clicked() || r.dragged())
        && let Some(at) = r.interact_pointer_pos()
    {
        r.request_focus();
        *value = remap_clamp(at.x, bar.x_range(), -reach..=reach).round();
    }
    if r.has_focus() {
        let arrows = EventFilter {
            horizontal_arrows: true,
            ..EventFilter::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(r.id, arrows));
        let pressed = |key| ui.input(|i| i.num_presses(key)) as f32;
        *value += pressed(Key::ArrowRight) - pressed(Key::ArrowLeft);
        *value = value.clamp(-reach, reach);
    }
    if *value != old {
        r.mark_changed();
    }
    r.widget_info(|| WidgetInfo::slider(true, f64::from(*value), name));

    let c = colors(ui.ctx());
    let p = ui.painter();
    let font = FontId::proportional(13.0);
    p.text(rect.min, Align2::LEFT_TOP, name, font.clone(), c.text);
    let number = format!("{value:+}{unit}");
    let number = if *value == 0.0 {
        format!("0{unit}")
    } else {
        number
    };
    p.text(rect.right_top(), Align2::RIGHT_TOP, number, font, c.muted);

    let mut mesh = Mesh::default();
    const STEPS: u32 = 24;
    for i in 0..=STEPS {
        let t = i as f32 / STEPS as f32;
        let x = lerp(bar.x_range(), t);
        mesh.colored_vertex(pos2(x, bar.top()), track(t));
        mesh.colored_vertex(pos2(x, bar.bottom()), track(t));
        if i > 0 {
            let n = i * 2;
            mesh.add_triangle(n - 2, n - 1, n);
            mesh.add_triangle(n - 1, n, n + 1);
        }
    }
    p.add(mesh);
    let line = Stroke::new(1.0, c.outline);
    p.rect_stroke(bar, 0.0, line, StrokeKind::Outside);
    let x = remap(*value, -reach..=reach, bar.x_range()).round();
    let knob = Rect::from_center_size(pos2(x, bar.center().y), vec2(11.0, 19.0));
    surface(p, knob, CornerRadius::same(RADIUS), c, false, &r);
    if r.has_focus() {
        let line = Stroke::new(1.5, c.accent);
        p.rect_stroke(knob, RADIUS, line, StrokeKind::Outside);
    }
}

/// A single-line text field sized to match the buttons.
pub fn text_field(ui: &mut Ui, text: &mut String, width: f32) -> Response {
    let field = TextEdit::singleline(text)
        .char_limit(100)
        .desired_width(width);
    ui.add(field.margin(vec2(8.0, 6.0)))
}

/// The body of a selectable list row. Returns the colour for what goes on it.
pub fn row_surface(ui: &Ui, rect: Rect, r: &Response, selected: bool) -> Color32 {
    let c = colors(ui.ctx());
    if selected || r.hovered() || r.has_focus() {
        surface(
            ui.painter(),
            rect,
            CornerRadius::same(RADIUS),
            c,
            selected,
            r,
        );
    }
    if selected { c.on_accent } else { c.text }
}

/// What a cursor state stands for, whatever the package draws for it.
pub fn role_symbol(p: &Painter, role: Role, center: Pos2, color: Color32) {
    let glyph = match role {
        Role::Arrow => icon::CURSOR,
        Role::Help => icon::QUESTION,
        Role::AppStarting => icon::CIRCLE_NOTCH,
        Role::Wait => icon::HOURGLASS_MEDIUM,
        Role::Crosshair => icon::CROSSHAIR,
        Role::Text => icon::CURSOR_TEXT,
        Role::Pen => icon::PEN_NIB,
        Role::Unavailable => icon::PROHIBIT,
        Role::Move => icon::ARROWS_OUT_CARDINAL,
        Role::UpArrow => icon::ARROW_UP,
        Role::Link => icon::HAND_POINTING,
        Role::Pin => icon::MAP_PIN,
        Role::Person => icon::USER,
        // The font has no diagonal double arrow, so all four are drawn to match.
        Role::SizeNs => return double_arrow(p, center, vec2(0.0, 1.0), color),
        Role::SizeWe => return double_arrow(p, center, vec2(1.0, 0.0), color),
        Role::SizeNwse => return double_arrow(p, center, vec2(1.0, 1.0), color),
        Role::SizeNesw => return double_arrow(p, center, vec2(1.0, -1.0), color),
    };
    p.text(
        center,
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(18.0),
        color,
    );
}

fn double_arrow(p: &Painter, center: Pos2, direction: Vec2, color: Color32) {
    let along = direction.normalized();
    let line = Stroke::new(1.4, color);
    p.line_segment([center - along * 7.5, center + along * 7.5], line);
    for end in [along, -along] {
        let tip = center + end * 7.5;
        for side in [end.rot90(), -end.rot90()] {
            p.line_segment([tip, tip - end * 3.5 + side * 3.5], line);
        }
    }
}
