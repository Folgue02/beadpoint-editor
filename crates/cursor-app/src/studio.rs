//! The screen that follows Claude: what it is doing, and its iterations side by side.

use crate::app::{Action, Source};
use crate::art::Art;
use crate::claude;
use crate::packages;
use crate::style::colors;
use crate::widgets::{self, icon};
use cursor_core::activity::{self, Kind, Step};
use cursor_core::{CursorSet, Iteration, Library, LibraryEntry, Package, Role};
use cursor_platform::pointer_pixels;
use eframe::egui::*;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Claude counts as working for this many seconds after a step.
const WORKING: u64 = 90;

/// One state of the package.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    Iteration(u32),
    /// What it is now, if that isn't an iteration.
    Unfinished,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Versus {
    /// The one before.
    #[default]
    Previous,
    Nothing,
    Picked(Pick),
}

/// What to open the screen on.
#[derive(Clone, Debug, PartialEq)]
pub enum View {
    /// Whatever Claude is on.
    Latest,
    /// Asking for a new package. Changes to the latest once Claude starts.
    New,
    Package(PathBuf),
}

struct Known {
    path: PathBuf,
    name: String,
    /// Claude worked on it.
    touched: bool,
}

type Loaded = Result<Arc<Package>, String>;

pub struct Studio {
    /// Oldest first.
    pub steps: Vec<Step>,
    pub path: Option<PathBuf>,
    view: View,
    /// The last step when the view was opened.
    opened_at: Option<Step>,
    /// Whether the message for this package was just copied.
    copied: bool,
    all: Vec<Known>,
    list: Vec<Iteration>,
    current: Option<u32>,
    by_claude: bool,
    now: Option<Arc<Package>>,
    /// `None` is the newest.
    shown: Option<Pick>,
    versus: Versus,
    style: usize,
    only_changes: bool,
    loaded: BTreeMap<u32, Loaded>,
    changed: Option<((Pick, Pick, usize), Vec<Role>)>,
}

impl Default for Studio {
    fn default() -> Self {
        Self {
            steps: Vec::new(),
            path: None,
            view: View::Latest,
            opened_at: None,
            copied: false,
            all: Vec::new(),
            list: Vec::new(),
            current: None,
            by_claude: false,
            now: None,
            shown: None,
            versus: Versus::default(),
            style: 0,
            only_changes: false,
            loaded: BTreeMap::new(),
            changed: None,
        }
    }
}

impl Studio {
    pub fn open(&mut self, view: View, library: &Library, entries: &[LibraryEntry]) {
        self.opened_at = self.steps.last().cloned();
        self.view = view;
        self.refresh(library, entries);
    }

    /// Whether Claude is in the middle of something.
    pub fn is_busy(&self) -> bool {
        self.steps
            .last()
            .is_some_and(|s| is_recent(s) && s.kind != Kind::Finished)
    }

    fn go_to(&mut self, path: Option<PathBuf>) {
        if self.path != path {
            self.path = path;
            self.shown = None;
            self.versus = Versus::Previous;
            self.style = 0;
            self.copied = false;
        }
    }

    /// Read everything again, after Claude or the user did something.
    pub fn refresh(&mut self, library: &Library, entries: &[LibraryEntry]) {
        let known = |e: &LibraryEntry| Known {
            path: e.path.clone(),
            name: e.package.name.clone(),
            touched: library.has_iterations(&e.path),
        };
        self.all = entries.iter().map(known).collect();
        let exists = |p: &PathBuf| entries.iter().any(|e| e.path == *p);
        let go_on = match &self.view {
            View::Latest => false,
            View::New => self.steps.last() != self.opened_at.as_ref(),
            View::Package(path) => !exists(path),
        };
        if go_on {
            self.view = View::Latest;
        }
        let path = match &self.view {
            // One that has only read the guide may be about to start anything.
            View::Latest => self.steps.last().map(|s| library.path_of(&s.package)),
            View::New => None,
            View::Package(path) => Some(path.clone()),
        };
        self.go_to(path.filter(exists));
        self.loaded.clear();
        self.changed = None;
        self.list.clear();
        self.now = None;
        let Some(path) = &self.path else { return };
        self.list = library.iterations(path);
        self.current = library.current(path);
        self.by_claude = library.is_claudes(path);
        let entry = entries.iter().find(|e| e.path == *path);
        self.now = entry.map(|e| Arc::new(e.package.clone()));
        let picks = self.picks();
        self.shown = self.shown.filter(|p| picks.contains(p));
        if let Versus::Picked(p) = self.versus
            && !picks.contains(&p)
        {
            self.versus = Versus::Previous;
        }
    }

    /// Show what the package is now.
    pub fn show_now(&mut self) {
        self.shown = self.current.map(Pick::Iteration);
        self.versus = Versus::Previous;
    }

    /// The steps that led to the package on show, oldest first.
    fn story(&self) -> Vec<&Step> {
        let here = self.path.as_ref().and_then(|p| p.file_stem());
        let mut out = Vec::new();
        // Steps about no package belong to whichever came next.
        let mut next = None;
        for step in self.steps.iter().rev() {
            if !step.package.is_empty() {
                next = Some(step.package.as_str());
            }
            let wanted = match next {
                Some(package) => here.is_some_and(|h| *h == *package),
                None => is_recent(step),
            };
            if wanted {
                out.push(step);
            }
        }
        out.reverse();
        out
    }

    /// The package that Claude is busy with, if that isn't the one on show.
    fn elsewhere(&self) -> Option<&Known> {
        let step = self.steps.last().filter(|s| is_recent(s))?;
        self.all.iter().find(|k| {
            Some(&k.path) != self.path.as_ref()
                && k.path.file_stem().is_some_and(|s| *s == *step.package)
        })
    }

    /// Everything to look at, oldest first.
    fn picks(&self) -> Vec<Pick> {
        let mut all: Vec<_> = self
            .list
            .iter()
            .map(|v| Pick::Iteration(v.number))
            .collect();
        if self.current.is_none() && self.now.is_some() {
            all.push(Pick::Unfinished);
        }
        all
    }

    fn title(&self, pick: Pick) -> String {
        match pick {
            Pick::Iteration(0) => "Before Claude".into(),
            Pick::Iteration(n) => format!("Iteration {n}"),
            Pick::Unfinished if self.by_claude => "In progress".into(),
            Pick::Unfinished if self.list.is_empty() => "Now".into(),
            Pick::Unfinished => "Your edits".into(),
        }
    }

    fn about(&self, pick: Pick) -> String {
        match pick {
            Pick::Iteration(0) => "The package as it was".into(),
            Pick::Iteration(n) => {
                let found = self.list.iter().find(|v| v.number == n);
                found.map_or(String::new(), |v| v.note.text.clone())
            }
            Pick::Unfinished if self.by_claude => "Claude hasn't called this one done yet".into(),
            Pick::Unfinished if self.list.is_empty() => "Not changed by Claude yet".into(),
            Pick::Unfinished => "Changed since the last iteration".into(),
        }
    }

    fn load(&mut self, library: &Library, pick: Pick) -> Loaded {
        let n = match pick {
            Pick::Iteration(n) if Some(n) != self.current => n,
            _ => return self.now.clone().ok_or_else(|| "It is gone".into()),
        };
        let path = self.path.clone().unwrap_or_default();
        let read = || library.iteration(&path, n).map(Arc::new);
        let entry = self.loaded.entry(n);
        entry
            .or_insert_with(|| read().map_err(|e| e.to_string()))
            .clone()
    }

    // ---- the screen ----

    pub fn screen(
        &mut self,
        ctx: &Context,
        library: &Library,
        pointer: u32,
        art: &mut Art,
        actions: &mut Vec<Action>,
    ) {
        SidePanel::left("claude_steps")
            .exact_width(290.0)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(8.0);
                self.state(ui, actions);
                ui.add_space(8.0);
                self.feed(ui);
            });
        CentralPanel::default().show(ctx, |ui| {
            if self.path.is_none() {
                ui.add_space(8.0);
                ui.set_max_width(560.0);
                ui.label(RichText::new("Make a new package").size(20.0));
                ui.label("Ask Claude in your chat. For example:");
                ui.add_space(4.0);
                claude::examples(ui);
                ui.add_space(18.0);
                ui.label(RichText::new("Or change one you have").size(20.0));
                ui.label("Pick it here, then tell Claude what to change.");
                ui.add_space(4.0);
                self.package_menu(ui, "Choose a package", actions);
                return;
            }
            self.header(ui, actions);
            let picks = self.picks();
            let Some(&newest) = picks.last() else { return };
            let shown = self.shown.unwrap_or(newest);
            let at = picks.iter().position(|p| *p == shown).unwrap_or(0);
            let versus = match self.versus {
                Versus::Previous => at.checked_sub(1).map(|i| picks[i]),
                Versus::Nothing => None,
                Versus::Picked(p) => Some(p).filter(|p| *p != shown),
            };
            self.strip(ui, library, &picks, shown, versus, art);
            ui.add_space(6.0);
            self.comparison(ui, library, &picks, shown, versus, pointer, art, actions);
        });
    }

    /// Whether Claude is busy or it is the user's turn.
    fn state(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let c = colors(ui.ctx());
        if let Some(other) = self.elsewhere() {
            let busy = if self.is_busy() {
                format!("Claude is on \"{}\"", other.name)
            } else {
                format!("Claude just finished \"{}\"", other.name)
            };
            ui.add(Label::new(RichText::new(busy).color(c.accent)).wrap());
            if widgets::button(ui, icon::SPARKLE, "Show it").clicked() {
                actions.push(Action::Claude(other.path.clone()));
            }
            ui.separator();
        }
        let mut your_turn = false;
        let (symbol, color, title, about) = match self.story().last() {
            None if self.path.is_none() => (
                icon::SPARKLE,
                c.muted,
                "Ready for Claude",
                "Each step shows up here once Claude starts.",
            ),
            None => {
                your_turn = true;
                (
                    icon::SPARKLE,
                    c.muted,
                    "Ready for Claude",
                    "Tell Claude in your chat what to change in this package.",
                )
            }
            Some(s) if s.kind == Kind::Finished => {
                your_turn = true;
                (
                    icon::CHECK_CIRCLE,
                    c.accent,
                    "Your turn",
                    "Compare, then tell Claude in your chat what to change, or to keep going.",
                )
            }
            Some(s) if is_recent(s) => (
                icon::SPARKLE,
                c.accent,
                "Claude is working",
                "Each step appears here.",
            ),
            Some(_) => (
                icon::PAUSE_CIRCLE,
                c.muted,
                "Claude has stopped",
                "It hasn't finished this iteration. Ask it in your chat to keep going.",
            ),
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(symbol).size(20.0).color(color));
            ui.label(RichText::new(title).size(17.0));
        });
        ui.add(Label::new(RichText::new(about).color(c.muted)).wrap());
        if let Some(package) = self.now.as_ref().filter(|_| your_turn) {
            let (symbol, text) = if self.copied {
                (icon::CHECK, "Copied, now paste it")
            } else {
                (icon::COPY, "Copy a message to start")
            };
            let start = format!("In Beadpoint, change my package \"{}\": ", package.name);
            let r = widgets::button(ui, symbol, text);
            if r.on_hover_text(format!("{start}...")).clicked() {
                ui.ctx().copy_text(start);
                self.copied = true;
            }
        }
        ui.separator();
    }

    fn feed(&self, ui: &mut Ui) {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let c = colors(ui.ctx());
            ui.spacing_mut().item_spacing.y = 2.0;
            for step in self.story().into_iter().rev() {
                let (symbol, color) = match step.kind {
                    Kind::Looked => (icon::EYE, c.muted),
                    Kind::Changed => (icon::PENCIL_SIMPLE, c.text),
                    Kind::Finished => (icon::CHECK_CIRCLE, c.accent),
                };
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(symbol).size(15.0).color(color));
                    ui.vertical(|ui| {
                        ui.add(Label::new(RichText::new(&step.text).color(color)).wrap());
                        let about = ago(step.when);
                        ui.label(RichText::new(about).size(11.0).color(c.muted));
                    });
                });
                ui.add_space(5.0);
            }
        });
    }

    fn header(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        if let Some(package) = &self.now {
            self.package_menu(ui, &package.name, actions);
            ui.add_space(4.0);
        }
    }

    /// Picks which package to work on.
    fn package_menu(&self, ui: &mut Ui, title: &str, actions: &mut Vec<Action>) {
        // In a row of its own, or it would be as wide as the screen.
        ui.horizontal(|ui| {
            widgets::title_menu(ui, title, "Choose a package", |ui| {
                ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    for (i, k) in self.all.iter().enumerate() {
                        let mark = match k.touched {
                            _ if Some(&k.path) == self.path.as_ref() => icon::CHECK,
                            true => icon::SPARKLE,
                            false => icon::PACKAGE,
                        };
                        let name: String = k.name.chars().take(40).collect();
                        // Names can repeat.
                        ui.push_id(i, |ui| {
                            if widgets::menu_item(ui, true, mark, &name).clicked() {
                                actions.push(Action::Claude(k.path.clone()));
                            }
                        });
                    }
                });
            });
        });
    }

    /// A card for each iteration.
    fn strip(
        &mut self,
        ui: &mut Ui,
        library: &Library,
        picks: &[Pick],
        shown: Pick,
        versus: Option<Pick>,
        art: &mut Art,
    ) {
        let cards = |ui: &mut Ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for &pick in picks {
                    let (rect, r) = ui.allocate_exact_size(vec2(196.0, 56.0), Sense::click());
                    let title = self.title(pick);
                    let selected = pick == shown;
                    r.widget_info(|| {
                        let label = format!("Show {title}");
                        WidgetInfo::selected(WidgetType::RadioButton, true, selected, label)
                    });
                    let color = widgets::row_surface(ui, rect, &r, selected);
                    let c = colors(ui.ctx());
                    if !selected {
                        let line = if Some(pick) == versus {
                            Stroke::new(1.5, c.accent)
                        } else {
                            Stroke::new(1.0, c.line)
                        };
                        ui.painter()
                            .rect_stroke(rect, 4.0, line, StrokeKind::Inside);
                    }
                    let tile = Rect::from_min_size(rect.min + vec2(6.0, 6.0), Vec2::splat(44.0));
                    ui.painter().rect_filled(tile, 3.0, c.tile);
                    if let Ok(p) = self.load(library, pick) {
                        let style = self.style.min(p.style_count() - 1);
                        if let Some(cursor) = packages::main_cursor(p.style(style)) {
                            art.cursor_in(ui.painter(), cursor, tile, 32);
                        }
                    }
                    let text = Rect::from_min_max(tile.right_top(), rect.max - vec2(8.0, 6.0));
                    let left = tile.right() + 8.0;
                    let (top, bottom) = text.split_top_bottom_at_fraction(0.52);
                    let mut title = title;
                    if matches!(pick, Pick::Iteration(n) if Some(n) == self.current) {
                        title += " (now)";
                    }
                    let about = self.about(pick);
                    widgets::text_line(ui, &title, 13.5, left, top, color);
                    widgets::text_line(ui, &about, 11.5, left, bottom, color);
                    if r.clicked() {
                        // Keep following along when the newest is picked.
                        self.shown = Some(pick).filter(|p| Some(p) != picks.last());
                        self.versus = Versus::Previous;
                    }
                    r.on_hover_text(about);
                }
            });
        };
        ScrollArea::horizontal()
            .id_salt("iterations")
            .stick_to_right(true)
            .show(ui, cards);
    }

    #[expect(clippy::too_many_arguments)]
    fn comparison(
        &mut self,
        ui: &mut Ui,
        library: &Library,
        picks: &[Pick],
        shown: Pick,
        versus: Option<Pick>,
        pointer: u32,
        art: &mut Art,
        actions: &mut Vec<Action>,
    ) {
        let new = match self.load(library, shown) {
            Ok(p) => p,
            Err(e) => {
                ui.colored_label(colors(ui.ctx()).danger, e);
                return;
            }
        };
        let old = versus.and_then(|v| self.load(library, v).ok());
        self.style = self.style.min(new.style_count() - 1);
        if new.style_count() > 1
            && let Some(style) = packages::style_picker(ui, &new, self.style, art)
        {
            self.style = style;
        }
        let style = self.style.min(new.style_count() - 1);
        let none = CursorSet::new();
        let new_set = new.style(style);
        let old_set = match &old {
            Some(p) if style < p.style_count() => p.style(style),
            _ => &none,
        };
        if let Some(v) = versus {
            let key = (v, shown, style);
            if self.changed.as_ref().is_none_or(|c| c.0 != key) {
                let roles = Role::BY_USE.into_iter();
                let roles = roles.filter(|r| new_set.get(r) != old_set.get(r));
                self.changed = Some((key, roles.collect()));
            }
        }
        let changed = match &self.changed {
            Some((_, roles)) if versus.is_some() => roles.clone(),
            _ => Vec::new(),
        };

        ui.horizontal(|ui| {
            let muted = colors(ui.ctx()).muted;
            ui.colored_label(muted, "Compare with");
            let title = versus.map_or("Nothing".into(), |v| self.title(v));
            widgets::title_menu(ui, &title, "Compare with", |ui| {
                for &pick in picks.iter().rev().filter(|p| **p != shown) {
                    let mark = if Some(pick) == versus {
                        icon::CHECK
                    } else {
                        icon::SPARKLE
                    };
                    if widgets::menu_item(ui, true, mark, &self.title(pick)).clicked() {
                        self.versus = Versus::Picked(pick);
                    }
                }
                if widgets::menu_item(ui, true, icon::X, "Nothing").clicked() {
                    self.versus = Versus::Nothing;
                }
            });
            if versus.is_some() {
                ui.checkbox(&mut self.only_changes, "Only what changed");
                let count = match changed.len() {
                    0 => "Nothing is different".to_owned(),
                    1 => "1 cursor is different".into(),
                    n => format!("{n} cursors are different"),
                };
                let which = match new.style_count() {
                    1 => "",
                    _ => " in this variant",
                };
                ui.colored_label(muted, format!("{count}{which}"));
            }
        });
        ui.add_space(4.0);

        let gap = 8.0;
        let middle = 20.0;
        let width = ui.available_width() - ui.spacing().scroll.allocated_width();
        let side = match versus {
            Some(_) => ((width - middle) / 2.0).floor(),
            None => width,
        };
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            if let Some(v) = versus {
                ui.allocate_ui(vec2(side, 0.0), |ui| {
                    self.caption(ui, side, v, false, actions)
                });
                ui.add_space(middle);
            }
            ui.allocate_ui(vec2(side, 0.0), |ui| {
                self.caption(ui, side, shown, true, actions)
            });
        });
        ui.add_space(4.0);

        let only = self.only_changes && versus.is_some();
        let roles: Vec<Role> = Role::BY_USE
            .into_iter()
            .filter(|r| new_set.contains_key(r) || old_set.contains_key(r))
            .filter(|r| !only || changed.contains(r))
            .collect();
        if roles.is_empty() && !only {
            ui.colored_label(colors(ui.ctx()).muted, "Nothing is drawn yet.");
        }
        let columns = ((side + gap) / (104.0 + gap)).floor().max(1.0);
        let cell = ((side + gap) / columns - gap).floor();
        let mut hovered = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            for row in roles.chunks(columns as usize) {
                let (line, _) = ui.allocate_exact_size(vec2(width, 98.0), Sense::hover());
                let sides = [
                    versus.map(|_| (line.left(), old_set, false)),
                    Some((line.right() - side, new_set, true)),
                ];
                for (left, set, is_new) in sides.into_iter().flatten() {
                    for (i, role) in row.iter().enumerate() {
                        let at = pos2(left + i as f32 * (cell + gap), line.top());
                        let rect = Rect::from_min_size(at, vec2(cell, 98.0));
                        let tile = rect.with_max_y(rect.bottom() - 20.0);
                        let c = colors(ui.ctx());
                        packages::caption(ui.painter(), rect, role.label(), c.muted);
                        let Some(cursor) = set.get(role) else {
                            let line = Stroke::new(1.0, c.line);
                            ui.painter()
                                .rect_stroke(tile, 4.0, line, StrokeKind::Inside);
                            continue;
                        };
                        ui.painter().rect_filled(tile, 4.0, c.tile);
                        let id = ui.id().with((is_new, *role));
                        let r = ui.interact(tile, id, Sense::hover());
                        match r.hover_pos() {
                            Some(at) => hovered = Some((cursor, at)),
                            None => art.cursor_in(ui.painter(), cursor, tile, 48),
                        }
                        if is_new && changed.contains(role) {
                            let line = Stroke::new(2.0, c.accent);
                            ui.painter()
                                .rect_stroke(tile, 4.0, line, StrokeKind::Inside);
                        }
                    }
                }
            }
        });
        if let Some((cursor, at)) = hovered {
            art.as_pointer(ui.ctx(), cursor, at, pointer_pixels(pointer));
        }
    }

    /// Above each side: what it is, and what to do with it.
    fn caption(
        &self,
        ui: &mut Ui,
        width: f32,
        pick: Pick,
        is_new: bool,
        actions: &mut Vec<Action>,
    ) {
        ui.vertical(|ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
            ui.label(RichText::new(self.title(pick)).size(15.0));
            let about = RichText::new(self.about(pick)).color(colors(ui.ctx()).muted);
            ui.add(Label::new(about).truncate());
            let Some(path) = &self.path else { return };
            ui.push_id(is_new, |ui| {
                ui.horizontal_wrapped(|ui| {
                    // Only on one side, so it is clear which one it means.
                    if is_new {
                        let r = widgets::primary_button(ui, icon::DESKTOP, "Apply to desktop");
                        if r.on_hover_text("Try this one on your desktop").clicked() {
                            actions.push(match pick {
                                Pick::Iteration(n) if Some(n) != self.current => {
                                    Action::ApplyIteration(path.clone(), n, self.style)
                                }
                                _ => Action::Apply(Source::Entry(path.clone(), self.style)),
                            });
                        }
                    }
                    let Pick::Iteration(n) = pick else { return };
                    if Some(n) != self.current {
                        let undo = icon::ARROW_COUNTER_CLOCKWISE;
                        let r = widgets::button(ui, undo, "Go on from this one");
                        let hint = "Makes it the current package. Claude goes on from here, and \
                                    the others stay in the list.";
                        if r.on_hover_text(hint).clicked() {
                            actions.push(Action::GoBack(path.clone(), n));
                        }
                    }
                    let r = widgets::button(ui, icon::COPY, "Copy");
                    if r.on_hover_text("Make a new package of it").clicked() {
                        actions.push(Action::CopyIteration(path.clone(), n));
                    }
                });
            });
        });
    }
}

fn is_recent(step: &Step) -> bool {
    activity::now().saturating_sub(step.when) < WORKING
}

/// How long ago a time in seconds since 1970 was.
fn ago(when: u64) -> String {
    let minutes = activity::now().saturating_sub(when) / 60;
    let count = |n: u64, unit: &str| match n {
        1 => format!("1 {unit} ago"),
        _ => format!("{n} {unit}s ago"),
    };
    match minutes {
        0 => "just now".into(),
        1..60 => count(minutes, "minute"),
        60..1440 => count(minutes / 60, "hour"),
        _ => count(minutes / 1440, "day"),
    }
}
