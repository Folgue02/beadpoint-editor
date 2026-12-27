//! The packages screen: a list on the left, the selected package on the right.

use crate::app::{Action, Source};
use crate::art::Art;
use crate::style::colors;
use crate::widgets::{self, Choice, icon};
use cursor_core::{Bitmap, Cursor, CursorSet, LibraryEntry, Package, Role};
use cursor_platform::{MAX_POINTER_SIZE, pointer_pixels};
use eframe::egui::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Selected {
    Entry(PathBuf),
    /// The cursors the user had before applying anything.
    Originals,
}

/// What this screen shows but doesn't own.
pub struct Shown<'a> {
    pub entries: &'a [LibraryEntry],
    /// The package on the desktop now, if it came from the list.
    pub applied: Option<&'a Path>,
    pub applied_style: usize,
    pub originals: Option<&'a Package>,
    /// A package is applied, so there is something to go back from.
    pub can_restore: bool,
    /// The desktop's setting, if this system has one.
    pub pointer_size: Option<u32>,
}

/// The variant last picked for each package, if not the one it starts with.
pub type Chosen = BTreeMap<PathBuf, usize>;

/// Which variant to show for a package: the one picked, or else the one in use.
pub fn chosen_style(
    chosen: &Chosen,
    applied: Option<(&Path, usize)>,
    entry: &LibraryEntry,
) -> usize {
    let in_use = || applied.filter(|a| a.0 == entry.path).map(|a| a.1);
    let picked = chosen.get(&entry.path).copied().or_else(in_use);
    picked
        .filter(|s| *s < entry.package.style_count())
        .unwrap_or(0)
}

pub fn screen(
    ctx: &Context,
    shown: &Shown,
    selected: &mut Option<Selected>,
    chosen: &mut Chosen,
    search: &mut String,
    art: &mut Art,
    actions: &mut Vec<Action>,
) {
    let exists = |s: &Selected| match s {
        Selected::Entry(path) => shown.entries.iter().any(|e| e.path == *path),
        Selected::Originals => true,
    };
    let current = selected.take().filter(exists).unwrap_or_else(|| {
        let first = || shown.entries.first().map(|e| e.path.as_path());
        let applied = shown
            .applied
            .filter(|p| exists(&Selected::Entry(p.to_path_buf())));
        applied
            .or_else(first)
            .map_or(Selected::Originals, |p| Selected::Entry(p.into()))
    });
    let mut next = current.clone();

    SidePanel::left("package_list")
        .exact_width(290.0)
        .resizable(false)
        .show(ctx, |ui| {
            ui.add_space(6.0);
            list(ui, shown, &mut next, chosen, search, art, actions);
        });
    CentralPanel::default().show(ctx, |ui| {
        ui.add_space(4.0);
        match &current {
            Selected::Entry(path) => {
                if let Some(entry) = shown.entries.iter().find(|e| e.path == *path) {
                    entry_details(ui, shown, entry, chosen, art, actions);
                }
            }
            Selected::Originals => originals_details(ui, shown, art, actions),
        }
    });
    *selected = Some(next);
}

// ---- left: the list ----

fn list(
    ui: &mut Ui,
    shown: &Shown,
    selected: &mut Selected,
    chosen: &Chosen,
    search: &mut String,
    art: &mut Art,
    actions: &mut Vec<Action>,
) {
    ui.horizontal(|ui| {
        if widgets::button(ui, icon::PLUS, "New package").clicked() {
            actions.push(Action::New);
        }
        widgets::menu(ui, icon::DOWNLOAD_SIMPLE, "Import", |ui| {
            if widgets::menu_item(ui, true, icon::PACKAGE, "Package or zip...").clicked() {
                actions.push(Action::ImportPackage);
            }
            if widgets::menu_item(ui, true, icon::FOLDER_OPEN, "Folder of cursors...").clicked() {
                actions.push(Action::ImportFolder);
            }
            if widgets::menu_item(ui, true, icon::CURSOR, "My current cursors").clicked() {
                actions.push(Action::NewFromCurrent);
            }
        });
    });
    let field = TextEdit::singleline(search)
        .hint_text(format!("{} Search", icon::MAGNIFYING_GLASS))
        .margin(vec2(8.0, 6.0))
        .desired_width(f32::INFINITY);
    let r = ui.add(field);
    r.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, "Search packages"));
    ui.add_space(4.0);

    // The user's own cursors stay in view below the scrolling list.
    TopBottomPanel::bottom("originals")
        .frame(Frame::new().inner_margin(Margin::symmetric(0, 8)))
        .show_inside(ui, |ui| {
            let about = if shown.can_restore {
                "Put back what you had before"
            } else {
                "On your desktop now"
            };
            let face = shown.originals.map(face);
            let is = *selected == Selected::Originals;
            if row(ui, "My original cursors", about, face, is, art).clicked() {
                *selected = Selected::Originals;
            }
        });

    let query = search.trim().to_lowercase();
    let matches = |e: &&LibraryEntry| {
        let p = &e.package;
        p.name.to_lowercase().contains(&query) || p.author.to_lowercase().contains(&query)
    };
    let found: Vec<_> = shown.entries.iter().filter(matches).collect();
    if found.is_empty() {
        let text = if shown.entries.is_empty() {
            "No packages yet. Make a new one, import one, or drop files on this window."
        } else {
            "No packages match your search."
        };
        ui.colored_label(colors(ui.ctx()).muted, text);
        return;
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for entry in found {
            let p = &entry.package;
            let about = if shown.applied == Some(entry.path.as_path()) {
                "On your desktop now".to_owned()
            } else {
                let count = match p.cursors.len() {
                    1 => "1 cursor".to_owned(),
                    n => format!("{n} cursors"),
                };
                let count = match p.style_count() {
                    1 => count,
                    n => format!("{n} variants"),
                };
                match p.author.as_str() {
                    "" => count,
                    author => format!("{count} by {author}"),
                }
            };
            let is = matches!(&*selected, Selected::Entry(path) if *path == entry.path);
            let r = row(ui, &p.name, &about, Some(face(p)), is, art);
            if r.clicked() || r.secondary_clicked() {
                *selected = Selected::Entry(entry.path.clone());
            }
            if r.double_clicked() {
                actions.push(Action::Edit(entry.path.clone()));
            }
            widgets::show_menu(Popup::context_menu(&r), |ui| {
                let applied = shown.applied.map(|path| (path, shown.applied_style));
                let source =
                    Source::Entry(entry.path.clone(), chosen_style(chosen, applied, entry));
                if widgets::menu_item(ui, true, icon::DESKTOP, "Apply to desktop").clicked() {
                    actions.push(Action::Apply(source.clone()));
                }
                if widgets::menu_item(ui, true, icon::PENCIL_SIMPLE, "Edit").clicked() {
                    actions.push(Action::Edit(entry.path.clone()));
                }
                if widgets::menu_item(ui, true, icon::SPARKLE, "Edit with Claude").clicked() {
                    actions.push(Action::Claude(entry.path.clone()));
                }
                ui.separator();
                entry_menu(ui, entry, source, actions);
            });
        }
    });
}

/// What stands for a package: its picture, or its most used cursor.
enum Face<'a> {
    Picture(&'a Arc<Bitmap>),
    Cursor(&'a Cursor),
    Nothing,
}

fn face(p: &Package) -> Face<'_> {
    match &p.icon {
        Some(icon) => Face::Picture(icon),
        None => main_cursor(&p.cursors).map_or(Face::Nothing, Face::Cursor),
    }
}

fn draw_face(p: &Painter, face: &Face, tile: Rect, art: &mut Art) {
    p.rect_filled(tile, 3.0, colors(p.ctx()).tile);
    match face {
        Face::Picture(icon) => art.picture(p, icon, tile),
        Face::Cursor(cursor) => art.cursor_in(p, cursor, tile, 48.min(tile.width() as u32 - 8)),
        Face::Nothing => {}
    }
}

fn row(
    ui: &mut Ui,
    name: &str,
    about: &str,
    face: Option<Face>,
    selected: bool,
    art: &mut Art,
) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::click());
    r.widget_info(|| {
        let label = format!("{name}, {about}");
        WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, label)
    });
    let color = widgets::row_surface(ui, rect, &r, selected);
    let p = ui.painter();
    let tile = Rect::from_min_size(rect.min + vec2(7.0, 7.0), Vec2::splat(40.0));
    draw_face(p, &face.unwrap_or(Face::Nothing), tile, art);
    let line = |text: &str, size: f32, y: f32| {
        let line = Rect::from_center_size(pos2(rect.center().x, y), vec2(rect.width(), 0.0));
        widgets::text_line(ui, text, size, tile.right() + 10.0, line, color);
    };
    line(name, 14.0, rect.top() + 18.0);
    line(about, 11.5, rect.top() + 37.0);
    r
}

// ---- right: the selected package ----

/// The name and buttons. `buttons` go from right to left.
fn header(
    ui: &mut Ui,
    name: &str,
    about: &str,
    picture: impl FnOnce(&mut Ui),
    buttons: impl FnOnce(&mut Ui),
) {
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        buttons(ui);
        ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
            picture(ui);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add(Label::new(RichText::new(name).size(20.0)).truncate());
                let about = RichText::new(about).color(colors(ui.ctx()).muted);
                ui.add(Label::new(about).truncate());
            });
        });
    });
    ui.add_space(10.0);
}

/// What the "More" button and a right click on a package both offer.
fn entry_menu(ui: &mut Ui, entry: &LibraryEntry, source: Source, actions: &mut Vec<Action>) {
    if widgets::menu_item(ui, true, icon::COPY, "Duplicate").clicked() {
        actions.push(Action::Duplicate(entry.path.clone()));
    }
    export_items(ui, source, actions);
    ui.separator();
    if widgets::menu_item(ui, true, icon::IMAGE, "Choose image...").clicked() {
        actions.push(Action::ChooseImage(entry.path.clone()));
    }
    let has = entry.package.icon.is_some();
    if widgets::menu_item(ui, has, icon::IMAGE_BROKEN, "Remove image").clicked() {
        actions.push(Action::RemoveImage(entry.path.clone()));
    }
    ui.separator();
    if widgets::danger_item(ui, true, icon::TRASH, "Delete...").clicked() {
        actions.push(Action::Delete(entry.path.clone()));
    }
}

fn entry_details(
    ui: &mut Ui,
    shown: &Shown,
    entry: &LibraryEntry,
    chosen: &mut Chosen,
    art: &mut Art,
    actions: &mut Vec<Action>,
) {
    let p = &entry.package;
    let applied = shown.applied.map(|path| (path, shown.applied_style));
    let style = chosen_style(chosen, applied, entry);
    let source = || Source::Entry(entry.path.clone(), style);
    let mut about = String::new();
    if !p.author.is_empty() {
        about += &format!("by {}, ", p.author);
    }
    about += &format!("{} of {} cursors", p.style(style).len(), Role::ALL.len());
    if applied == Some((entry.path.as_path(), style)) {
        about += ", on your desktop now";
    }
    let mut choose = false;
    let picture = |ui: &mut Ui| {
        let (tile, r) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Package image"));
        draw_face(ui.painter(), &face(p), tile, art);
        if r.hovered() || r.has_focus() {
            let line = Stroke::new(2.0, colors(ui.ctx()).accent);
            ui.painter()
                .rect_stroke(tile, 3.0, line, StrokeKind::Inside);
        }
        choose = r.clicked();
        r.on_hover_text("Choose an image for this package");
        ui.add_space(4.0);
    };
    header(ui, &p.name, &about, picture, |ui| {
        widgets::icon_menu(ui, icon::DOTS_THREE, "More", |ui| {
            entry_menu(ui, entry, source(), actions);
        });
        if widgets::button(ui, icon::PENCIL_SIMPLE, "Edit").clicked() {
            actions.push(Action::Edit(entry.path.clone()));
        }
        let r = widgets::button(ui, icon::SPARKLE, "Edit with Claude");
        if r.on_hover_text("Ask Claude for changes to this package, and compare them")
            .clicked()
        {
            actions.push(Action::Claude(entry.path.clone()));
        }
        let r = widgets::primary_button(ui, icon::DESKTOP, "Apply");
        if r.on_hover_text("Use these on your desktop").clicked() {
            actions.push(Action::Apply(source()));
        }
    });
    if choose {
        actions.push(Action::ChooseImage(entry.path.clone()));
    }
    if p.style_count() > 1
        && let Some(picked) = style_picker(ui, p, style, art)
    {
        chosen.insert(entry.path.clone(), picked);
    }
    let size = pointer_size(ui, shown.pointer_size, actions);
    gallery(ui, p.style(style), size, art);
}

/// The variants side by side, each with its own cursor. Returns the one clicked.
pub fn style_picker(ui: &mut Ui, p: &Package, current: usize, art: &mut Art) -> Option<usize> {
    let mut picked = None;
    ui.colored_label(colors(ui.ctx()).muted, "Variant");
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(6.0);
        for style in 0..p.style_count() {
            let font = FontId::proportional(13.5);
            let color = Color32::PLACEHOLDER;
            let mut job =
                text::LayoutJob::simple_singleline(p.style_label(style).into(), font, color);
            job.wrap = text::TextWrapping::truncate_at_width(200.0);
            let text = ui.painter().layout_job(job);
            let size = vec2(text.size().x + 52.0, 38.0);
            let (rect, r) = ui.allocate_exact_size(size, Sense::click());
            let selected = style == current;
            r.widget_info(|| {
                let label = format!("Variant {}", p.style_label(style));
                WidgetInfo::selected(WidgetType::RadioButton, true, selected, label)
            });
            let color = widgets::row_surface(ui, rect, &r, selected);
            let c = colors(ui.ctx());
            if !selected {
                let line = Stroke::new(1.0, c.line);
                ui.painter()
                    .rect_stroke(rect, 4.0, line, StrokeKind::Inside);
            }
            let tile = Rect::from_min_size(rect.min + vec2(5.0, 5.0), Vec2::splat(28.0));
            ui.painter().rect_filled(tile, 3.0, c.tile);
            if let Some(cursor) = main_cursor(p.style(style)) {
                art.cursor(ui.painter(), cursor, tile.shrink(1.0));
            }
            let at = pos2(tile.right() + 9.0, rect.center().y - text.size().y / 2.0);
            ui.painter().galley(at.round(), text, color);
            if r.clicked() {
                picked = Some(style);
            }
        }
    });
    ui.add_space(8.0);
    picked
}

/// The most used cursor there is.
pub fn main_cursor(cursors: &CursorSet) -> Option<&Cursor> {
    Role::BY_USE.iter().find_map(|r| cursors.get(r))
}

fn originals_details(ui: &mut Ui, shown: &Shown, art: &mut Art, actions: &mut Vec<Action>) {
    let about = if shown.can_restore {
        "What you used before applying a package"
    } else {
        "On your desktop now"
    };
    header(
        ui,
        "My original cursors",
        about,
        |_| {},
        |ui| {
            let undo = icon::ARROW_COUNTER_CLOCKWISE;
            if shown.can_restore && widgets::primary_button(ui, undo, "Put back").clicked() {
                actions.push(Action::Restore);
            }
        },
    );
    let size = pointer_size(ui, shown.pointer_size, actions);
    match shown.originals {
        Some(p) => gallery(ui, &p.cursors, size, art),
        None => {
            let text = "These are built into Windows, so there are no files to show here.";
            ui.colored_label(colors(ui.ctx()).muted, text);
        }
    }
}

/// Sets how big the desktop's pointer is. Returns the size to preview cursors at.
fn pointer_size(ui: &mut Ui, now: Option<u32>, actions: &mut Vec<Action>) -> u32 {
    let Some(now) = now else {
        return 1;
    };
    // Picked but not set yet, as while dragging.
    let id = Id::new("resizing_pointer");
    let mut size = ui.data(|d| d.get_temp(id)).unwrap_or(now);
    let muted = colors(ui.ctx()).muted;
    ui.colored_label(muted, "Pointer size on your desktop");
    ui.horizontal(|ui| {
        let range = 1..=MAX_POINTER_SIZE;
        widgets::stepper(ui, "pointer size", &mut size, range, 1.0, ("", ""));
        ui.colored_label(muted, format!("{} px", pointer_pixels(size)));
        if size != 1 && widgets::button(ui, icon::ARROW_COUNTER_CLOCKWISE, "Normal").clicked() {
            size = 1;
        }
    });
    ui.add_space(8.0);
    // Windows reloads every cursor for this, so not on each step of a drag.
    if ui.input(|i| i.pointer.any_down()) {
        ui.data_mut(|d| d.insert_temp(id, size));
    } else {
        ui.data_mut(|d| d.remove_temp::<u32>(id));
        if size != now {
            actions.push(Action::PointerSize(size));
        }
    }
    size
}

/// Every cursor in a set, animated. Hovering one makes it the pointer, at `size`.
fn gallery(ui: &mut Ui, set: &CursorSet, size: u32, art: &mut Art) {
    ui.colored_label(colors(ui.ctx()).muted, "Hover a tile to use that cursor");
    ui.add_space(2.0);
    let cursors: Vec<_> = Role::BY_USE
        .into_iter()
        .filter_map(|r| Some((r, set.get(&r)?)))
        .collect();
    let mut pointer = None;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let gap = 8.0;
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
        let columns = ((ui.available_width() + gap) / (128.0 + gap))
            .floor()
            .max(1.0);
        let width = ((ui.available_width() + gap) / columns - gap).floor();
        for cells in cursors.chunks(columns as usize) {
            ui.horizontal(|ui| {
                for (role, cursor) in cells {
                    let (rect, r) = ui.allocate_exact_size(vec2(width, 114.0), Sense::hover());
                    let tile = rect.with_max_y(rect.bottom() - 20.0);
                    let c = colors(ui.ctx());
                    ui.painter().rect_filled(tile, 4.0, c.tile);
                    match r.hover_pos().filter(|at| tile.contains(*at)) {
                        Some(at) => pointer = Some((*cursor, at)),
                        None => art.cursor_in(ui.painter(), cursor, tile, 48),
                    }
                    caption(ui.painter(), rect, role.label(), c.muted);
                }
            });
        }
    });
    if let Some((cursor, at)) = pointer {
        art.as_pointer(ui.ctx(), cursor, at, pointer_pixels(size));
    }
}

/// Every cursor in a set, small and animated, for previews in windows.
pub fn tiles(ui: &mut Ui, set: &CursorSet, art: &mut Art) {
    let all: Vec<&Cursor> = Role::BY_USE.iter().filter_map(|r| set.get(r)).collect();
    ui.spacing_mut().item_spacing = Vec2::splat(6.0);
    for row in all.chunks(5) {
        ui.horizontal(|ui| {
            for cursor in row {
                let (tile, _) = ui.allocate_exact_size(vec2(82.0, 64.0), Sense::hover());
                let fill = colors(ui.ctx()).tile;
                ui.painter().rect_filled(tile, 4.0, fill);
                art.cursor_in(ui.painter(), cursor, tile, 48);
            }
        });
    }
}

pub fn caption(p: &Painter, rect: Rect, text: &str, color: Color32) {
    let font = FontId::proportional(11.5);
    p.text(
        rect.center_bottom(),
        Align2::CENTER_BOTTOM,
        text,
        font,
        color,
    );
}

pub fn export_items(ui: &mut Ui, source: Source, actions: &mut Vec<Action>) {
    if widgets::menu_item(ui, true, icon::PACKAGE, "Export .cursorpack...").clicked() {
        actions.push(Action::ExportPackage(source.clone()));
    }
    let r = widgets::menu_item(ui, true, icon::WINDOWS_LOGO, "Export for Windows...");
    if r.on_hover_text("A folder of .cur and .ani files that works without this app")
        .clicked()
    {
        actions.push(Action::ExportWindows(source.clone()));
    }
    let r = widgets::menu_item(ui, true, icon::LINUX_LOGO, "Export for Linux...");
    if r.on_hover_text("A cursor theme folder for ~/.local/share/icons")
        .clicked()
    {
        actions.push(Action::ExportLinux(source));
    }
}

// ---- preview of the package being edited ----

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Backdrop {
    #[default]
    Dark,
    Light,
    Checker,
}

/// Every state at once. Returns false once closed.
pub fn preview(
    ctx: &Context,
    title: &str,
    cursors: &CursorSet,
    backdrop: &mut Backdrop,
    art: &mut Art,
) -> bool {
    let mut open = true;
    let mut pointer = None;
    Window::new(format!("Preview: {title}"))
        .id(Id::new("preview"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_pos(ctx.content_rect().center() - vec2(330.0, 250.0))
        .show(ctx, |ui| {
            let c = colors(ui.ctx());
            ui.horizontal(|ui| {
                ui.colored_label(c.muted, "Hover a tile to use that cursor. Background:");
                let choices = [
                    (Backdrop::Dark, "Dark"),
                    (Backdrop::Light, "Light"),
                    (Backdrop::Checker, "Checker"),
                ]
                .map(|(value, text)| Choice {
                    value,
                    icon: "",
                    text,
                });
                if let Some(b) = widgets::joined(ui, 0.0, *backdrop, &choices) {
                    *backdrop = b;
                }
            });
            ui.spacing_mut().item_spacing = Vec2::splat(8.0);
            for roles in Role::BY_USE.chunks(6) {
                ui.horizontal(|ui| {
                    for role in roles {
                        let (rect, r) = ui.allocate_exact_size(vec2(100.0, 98.0), Sense::hover());
                        let p = ui.painter();
                        let tile = rect.with_max_y(rect.bottom() - 18.0);
                        match backdrop {
                            Backdrop::Dark => _ = p.rect_filled(tile, 4.0, Color32::from_gray(16)),
                            Backdrop::Light => {
                                _ = p.rect_filled(tile, 4.0, Color32::from_gray(245))
                            }
                            Backdrop::Checker => art.checker(p, tile),
                        }
                        let hover = r.hover_pos().filter(|at| tile.contains(*at));
                        match (cursors.get(role), hover) {
                            (Some(cursor), Some(at)) => pointer = Some((cursor, at)),
                            (Some(cursor), None) => art.cursor_in(p, cursor, tile, 48),
                            (None, _) => {
                                let font = FontId::proportional(12.0);
                                let gray = Color32::from_gray(128);
                                p.text(tile.center(), Align2::CENTER_CENTER, "not set", font, gray);
                            }
                        }
                        caption(p, rect, role.label(), c.muted);
                    }
                });
            }
        });
    if let Some((cursor, at)) = pointer {
        art.as_pointer(ctx, cursor, at, 32);
    }
    open
}
