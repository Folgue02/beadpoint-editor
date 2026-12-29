use crate::art::Art;
use crate::bundled;
use crate::claude;
use crate::document::Document;
use crate::editor::Editor;
use crate::packages::{self, Backdrop, Chosen, Selected, Shown};
use crate::recolor::{Outcome, Recoloring};
use crate::settings;
use crate::strays::Strays;
use crate::studio::{Studio, View};
use crate::style::colors;
use crate::swatches::Swatches;
use crate::updates::{self, Updates};
use crate::widgets::{self, icon};
use cursor_core::{
    Bitmap, Library, LibraryEntry, MAX_STYLES, Package, activity, import, library, package,
    windows_pack, xcursor,
};
use cursor_platform::{Desktop, VERSION};
use eframe::egui::*;
use rfd::FileDialog;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

/// How often to look for packages changed by Claude.
const LOOK_EVERY: Duration = Duration::from_secs(1);
/// About 140 frames a second.
const SHORTEST_FRAME: Duration = Duration::from_millis(7);
/// Seconds without a step after which Claude's next one is a new visit.
const NEW_VISIT: u64 = 600;

type AnyError = Box<dyn std::error::Error + Send + Sync>;

/// Which package an action is about, and which of its variants.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Document,
    Entry(PathBuf, usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    New,
    NewFromCurrent,
    Save,
    Details,
    Edit(PathBuf),
    Delete(PathBuf),
    Apply(Source),
    Restore,
    /// Change the size of the desktop's pointer.
    PointerSize(u32),
    Duplicate(PathBuf),
    /// Open Claude's screen to work on a package.
    Claude(PathBuf),
    /// Open it to make a new one, or on what Claude is doing now.
    NewWithClaude,
    /// Leave that screen.
    LeaveClaude,
    /// Open the window that connects Claude.
    Connection,
    /// Make an iteration the current package.
    GoBack(PathBuf, u32),
    /// Put one variant of an iteration on the desktop, without making it the current one.
    ApplyIteration(PathBuf, u32, usize),
    /// Make a new package of an iteration.
    CopyIteration(PathBuf, u32),
    /// Save the file that connects Claude for desktop.
    SaveExtension,
    /// Pick a picture for a package in the library, and save it.
    ChooseImage(PathBuf),
    RemoveImage(PathBuf),
    /// Show every state of the package being edited.
    Preview,
    ImportPackage,
    ImportFolder,
    ImportCursor,
    ExportPackage(Source),
    ExportWindows(Source),
    ExportLinux(Source),
    ExportCursor,
    /// Name a new variant, or the one being edited.
    NameStyle {
        new: bool,
    },
    /// Open the window that recolours the variant being edited.
    Recolor,
    /// Delete the variant being edited.
    DeleteStyle,
    /// Leave the editor for the packages screen.
    Back,
    Close,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Screen {
    #[default]
    Packages,
    Editor,
    Claude,
}

/// The open package-details dialog, holding edits until they are accepted.
struct Details {
    name: String,
    author: String,
    license: String,
    icon: Option<Arc<Bitmap>>,
    /// Asked for because a new package is being saved.
    saving: bool,
    /// What to carry on with once saved.
    then: Option<Action>,
}

pub struct App {
    pub screen: Screen,
    /// `None` follows the system.
    theme: Option<Theme>,
    theme_file: PathBuf,
    theme_applied: bool,
    pub doc: Document,
    pub editor: Editor,
    pub entries: Vec<LibraryEntry>,
    library: Library,
    desktop: Desktop,
    art: Art,
    preview: bool,
    backdrop: Backdrop,
    /// What the packages screen shows.
    pub selected: Option<Selected>,
    search: String,
    chosen: Chosen,
    /// Which package is on the desktop, remembered between runs.
    applied: Option<(PathBuf, usize)>,
    applied_file: PathBuf,
    bundled_file: PathBuf,
    can_restore: bool,
    /// Read when the packages screen first needs them.
    originals: Option<Option<Package>>,
    show_shortcuts: bool,
    settings: Option<settings::Window>,
    details: Option<Details>,
    /// The open dialog that names a variant: its text, and whether it is a new one.
    naming: Option<(String, bool)>,
    pub recoloring: Option<Recoloring>,
    pub studio: Studio,
    /// The user closed Claude's screen, so it doesn't open again during this visit.
    left_claude: bool,
    activity_file: PathBuf,
    /// The package last noted as open.
    noted_open: Option<PathBuf>,
    activity_seen: Option<(SystemTime, u64)>,
    /// The open window about Claude.
    claude: Option<claude::Window>,
    pub link: claude::Link,
    /// Whether Claude's helper matches, once it has answered.
    helper_check: Option<Receiver<bool>>,
    pub strays: Strays,
    pub updates: Updates,
    /// The library's files as they were last read, and when they were last checked.
    seen: Vec<(PathBuf, Option<SystemTime>, u64)>,
    checked: Instant,
    /// Waiting for the user to confirm losing something.
    confirm: Option<Action>,
    status: Option<(String, bool)>,
    closing: bool,
    /// A file dialog open on its own thread, so that the window keeps answering the
    /// desktop while it waits. Only one at a time.
    picking: Option<Receiver<Picked>>,
    /// When the last frame was started.
    drawn: Instant,
}

fn load_theme(file: &Path) -> Option<Theme> {
    match std::fs::read_to_string(file).ok()?.trim() {
        "dark" => Some(Theme::Dark),
        "light" => Some(Theme::Light),
        _ => None,
    }
}

/// What a file dialog was for, with what the user picked. `None` means cancelled.
enum Picked {
    ImportPackage(Option<PathBuf>),
    ImportCursor(Option<PathBuf>),
    ExportPackage(Package, Option<PathBuf>),
    ExportWindows(Package, Option<PathBuf>),
    ExportLinux(Package, Option<PathBuf>),
    ExportCursor(Vec<u8>, Option<PathBuf>),
    SaveExtension(Vec<u8>, Option<PathBuf>),
    /// The package to give the image to, and the image file.
    ChooseImage(PathBuf, Option<PathBuf>),
    /// An image for the package whose details are open.
    DetailsImage(Option<PathBuf>),
}

fn image_dialog() -> FileDialog {
    FileDialog::new().add_filter("Images", &import::PICTURE_EXTENSIONS)
}

impl App {
    pub fn new(data_dir: PathBuf) -> Result<Self, AnyError> {
        let desktop = Desktop::new(data_dir.clone());
        Self::with_desktop(data_dir, desktop)
    }

    pub fn with_desktop(data_dir: PathBuf, desktop: Desktop) -> Result<Self, AnyError> {
        let colors_file = data_dir.join("colors.json");
        let mut app = Self {
            screen: Screen::default(),
            selected: None,
            search: String::new(),
            chosen: Chosen::new(),
            applied: None,
            applied_file: data_dir.join("applied-package"),
            bundled_file: data_dir.join("bundled-packages"),
            can_restore: false,
            originals: None,
            show_shortcuts: false,
            settings: None,
            details: None,
            naming: None,
            recoloring: None,
            studio: Studio::default(),
            left_claude: false,
            activity_file: activity::file(&data_dir),
            activity_seen: None,
            noted_open: None,
            claude: None,
            link: claude::Link::new(data_dir.clone()),
            helper_check: None,
            strays: Strays::new(data_dir.clone()),
            updates: Updates::new(data_dir.join("updates.json")),
            seen: Vec::new(),
            checked: Instant::now(),
            doc: Document::blank(),
            editor: Editor::default(),
            entries: Vec::new(),
            theme: load_theme(&data_dir.join("theme")),
            theme_file: data_dir.join("theme"),
            theme_applied: false,
            library: Library::open(data_dir.join("library"))?,
            desktop,
            picking: None,
            drawn: Instant::now(),
            art: Art::default(),
            preview: false,
            backdrop: Backdrop::default(),
            confirm: None,
            status: None,
            closing: false,
        };
        app.editor.swatches = Swatches::load(colors_file);
        app.read_activity();
        app.reload()?;
        app.check_desktop();
        Ok(app)
    }

    /// Find out what is on the desktop now.
    fn check_desktop(&mut self) {
        let applied = self.desktop.is_applied();
        self.can_restore = applied && self.desktop.can_restore();
        self.originals = None;
        // A note left from before the user picked other cursors in Windows is stale.
        self.applied = std::fs::read_to_string(&self.applied_file)
            .ok()
            .filter(|_| applied)
            .map(|text| {
                let (path, style) = text.split_once('\n').unwrap_or((&text, ""));
                (path.into(), style.trim().parse().unwrap_or(0))
            });
    }

    fn note_applied(&mut self, applied: Option<(&Path, usize)>) -> Result<(), AnyError> {
        let text = applied.map(|(path, style)| format!("{}\n{style}", path.display()));
        let text = text.unwrap_or_default();
        std::fs::write(&self.applied_file, text.as_bytes())?;
        self.check_desktop();
        Ok(())
    }

    pub fn status(&self) -> Option<&str> {
        self.status.as_ref().map(|(s, _)| s.as_str())
    }

    /// Add or update the packages that come with the app.
    pub fn add_bundled(&mut self) {
        let added = bundled::update(&self.library, &self.bundled_file);
        if let Err(e) = added.map_err(AnyError::from).and_then(|()| self.reload()) {
            self.status = Some((format!("Couldn't add the included packages: {e}"), true));
        }
    }

    fn reload(&mut self) -> Result<(), AnyError> {
        self.seen = self.library.stamps();
        let (entries, failed) = self.library.load()?;
        self.entries = entries;
        self.studio.refresh(&self.library, &self.entries);
        if !failed.is_empty() {
            self.status = Some((format!("Couldn't open {}", failed.join("; ")), true));
        }
        Ok(())
    }

    /// Read what Claude did, if there is anything new. Returns how many steps were known.
    fn read_activity(&mut self) -> Option<usize> {
        let stamp = std::fs::metadata(&self.activity_file).ok();
        let stamp = stamp.and_then(|m| Some((m.modified().ok()?, m.len())));
        if stamp == self.activity_seen {
            return None;
        }
        self.activity_seen = stamp;
        let steps = activity::read(self.activity_file.parent()?);
        let old = std::mem::replace(&mut self.studio.steps, steps);
        // The oldest are dropped at some point, so count from the last one known.
        let Some(last) = old.last() else {
            return Some(0);
        };
        let known = self.studio.steps.iter().rposition(|s| s == last);
        Some(known.map_or(0, |i| i + 1))
    }

    /// Show Claude's screen when it starts on something.
    fn follow_claude(&mut self) {
        let Some(known) = self.read_activity() else {
            return;
        };
        self.studio.refresh(&self.library, &self.entries);
        let steps = &self.studio.steps;
        let (Some(last), Some(first)) = (steps.last(), steps.get(known)) else {
            return;
        };
        let text = format!("Claude: {}", last.text);
        let other = last.version != VERSION;
        let before = known.checked_sub(1).map_or(0, |i| steps[i].when);
        if first.when.saturating_sub(before) > NEW_VISIT {
            self.left_claude = false;
        }
        let busy = self.dialog_open() && self.claude.is_none();
        if self.screen == Screen::Packages && !self.left_claude && !busy {
            self.claude = None;
            self.open_studio(View::Latest);
        } else if self.screen != Screen::Claude {
            self.status = Some((text, false));
        }
        let was = std::mem::replace(&mut self.link.saw_other, other);
        if other
            && !was
            && let Some(warning) = self.link.warning()
        {
            self.status = Some((warning.into(), true));
        }
    }

    /// Find out whether Claude's helper belongs with this program.
    pub fn check_helper(&mut self) {
        let Some(helper) = self.link.helper.clone() else {
            return;
        };
        let (tell, answer) = std::sync::mpsc::channel();
        std::thread::spawn(move || tell.send(claude::is_current(&helper)));
        self.helper_check = Some(answer);
    }

    fn hear_helper(&mut self) {
        let answer = self.helper_check.as_ref().map(|c| c.try_recv());
        if let Some(Ok(current)) = answer {
            self.helper_check = None;
            self.link.outdated = !current;
            if let Some(warning) = self.link.warning() {
                self.status = Some((warning.into(), true));
            }
        }
    }

    /// Whether Claude is connected, or was here before in some other way.
    fn knows_claude(&self) -> bool {
        !self.studio.steps.is_empty() || self.link.status() == claude::Status::Connected
    }

    /// Let Claude know which package the user is looking at.
    fn note_open(&mut self) {
        let path = match (self.screen, &self.selected) {
            (Screen::Claude, _) => self.studio.path.as_ref(),
            (Screen::Editor, _) => self.doc.path.as_ref(),
            (Screen::Packages, Some(Selected::Entry(path))) => Some(path),
            _ => None,
        };
        if path.is_none() || path == self.noted_open.as_ref() {
            return;
        }
        self.noted_open = path.cloned();
        let name = path.and_then(|p| p.file_stem()).unwrap_or_default();
        if let Some(dir) = self.activity_file.parent() {
            // Without it, Claude only has to ask which one is meant.
            let _ = activity::note_open(dir, &name.to_string_lossy());
        }
    }

    fn open_studio(&mut self, view: View) {
        self.studio.open(view, &self.library, &self.entries);
        self.status = None;
        self.screen = Screen::Claude;
    }

    fn dialog_open(&self) -> bool {
        self.confirm.is_some()
            || self.picking.is_some()
            || self.details.is_some()
            || self.naming.is_some()
            || self.recoloring.is_some()
            || self.claude.is_some()
            || self.show_shortcuts
            || self.settings.is_some()
    }

    /// Show what Claude, or anything else, changed in the library since it was last read.
    pub fn check_library(&mut self) {
        self.checked = Instant::now();
        self.follow_claude();
        self.strays.look(&self.library);
        self.updates.tick();
        let now = self.library.stamps();
        if now == self.seen {
            return;
        }
        let known = |p: &Path| self.seen.iter().any(|s| s.0 == p);
        let mut changed = now.iter().filter(|s| !self.seen.contains(s));
        let last = changed.clone().max_by_key(|s| s.1);
        let last = last.map(|s| (s.0.clone(), !known(&s.0)));
        let doc_changed = changed.any(|s| Some(&s.0) == self.doc.path.as_ref());
        if let Err(e) = self.reload() {
            self.status = Some((e.to_string(), true));
            return;
        }
        let Some((path, is_new)) = last else { return };
        if is_new && self.screen == Screen::Packages {
            self.selected = Some(Selected::Entry(path.clone()));
        }
        if !doc_changed {
            return;
        }
        if self.doc.dirty {
            let text = "This package was just changed outside the editor. If you save, yours \
                        becomes the current one, and Claude's stays under Iterations.";
            self.status = Some((text.into(), true));
        } else if let Some(path) = self.doc.path.clone()
            && let Ok(package) = self.entry(&path).map(|e| e.package.clone())
        {
            self.doc.replace(package);
        }
    }

    fn entry(&self, path: &Path) -> Result<&LibraryEntry, AnyError> {
        let found = self.entries.iter().find(|e| e.path == path);
        Ok(found.ok_or("That package is gone")?)
    }

    fn package(&self, source: &Source) -> Result<&Package, AnyError> {
        match source {
            Source::Document => Ok(&self.doc.package),
            Source::Entry(path, _) => Ok(&self.entry(path)?.package),
        }
    }

    /// The one variant a source is about, as a package of its own.
    fn one_style(&self, source: &Source) -> Result<Package, AnyError> {
        let style = match source {
            Source::Document => self.doc.style(),
            Source::Entry(_, style) => *style,
        };
        let mut package = self.package(source)?.only_style(style);
        // A size still to be drawn would be an invisible pointer.
        (package.cursors.values_mut()).for_each(|c| c.drop_undrawn_sizes());
        Ok(package)
    }

    // ---- actions ----

    /// Do something the user asked for, first checking if it would lose work.
    pub fn request(&mut self, action: Action) {
        let replaces_doc = matches!(
            action,
            Action::New | Action::NewFromCurrent | Action::Edit(_) | Action::Back | Action::Close
        );
        if (replaces_doc && self.doc.dirty)
            || matches!(action, Action::Delete(_) | Action::DeleteStyle)
        {
            self.confirm = Some(action);
        } else {
            self.run(action);
        }
    }

    fn run(&mut self, action: Action) {
        match self.perform(action) {
            Ok(Some(message)) => self.status = Some((message, false)),
            Ok(None) => {}
            Err(e) => self.status = Some((e.to_string(), true)),
        }
    }

    fn perform(&mut self, action: Action) -> Result<Option<String>, AnyError> {
        let done = |s: String| Ok(Some(s));
        match action {
            Action::New => self.open(Document::blank()),
            Action::NewFromCurrent => {
                let package = self.desktop.current()?;
                self.open(Document::new(package, None));
                self.doc.dirty = true;
            }
            // A new package needs a name first.
            Action::Save if self.doc.path.is_none() => self.open_details(true, None),
            Action::Save => return self.save().map(Some),
            Action::Details => self.open_details(false, None),
            Action::Edit(path) => {
                let entry = self.entry(&path)?;
                let applied = self.applied.as_ref().map(|(p, s)| (p.as_path(), *s));
                let style = packages::chosen_style(&self.chosen, applied, entry);
                self.open(Document::new(entry.package.clone(), Some(path)));
                self.doc.select_style(style);
            }
            Action::Delete(path) => {
                self.library.remove(&path)?;
                self.reload()?;
                return done("Package deleted".into());
            }
            Action::Apply(source) => {
                let package = self.one_style(&source)?;
                self.desktop.apply(&package)?;
                let mut message = format!("Applied \"{}\" to your desktop", package.name);
                if let Some(note) = self.desktop.note() {
                    message = format!("{message}. {note}");
                }
                // In the editor, what is open is what should be on the desktop.
                let size = matches!(source, Source::Document)
                    .then(|| self.doc.cursor().map(|_| self.doc.size))
                    .flatten();
                let applied = match source {
                    Source::Document => self.doc.path.clone().map(|p| (p, self.doc.style())),
                    Source::Entry(path, style) => Some((path, style)),
                };
                self.note_applied(applied.as_ref().map(|(p, s)| (p.as_path(), *s)))?;
                if let Some(size) = size {
                    self.desktop.set_pixel_size(size)?;
                }
                return done(message);
            }
            Action::Restore => {
                self.desktop.restore()?;
                self.note_applied(None)?;
                return done("Your original cursors are back".into());
            }
            Action::PointerSize(size) => {
                self.desktop.set_pointer_size(size)?;
                return done(format!("Pointer size is now {size}"));
            }
            Action::Preview => self.preview = true,
            Action::ChooseImage(path) => {
                self.pick(move || Picked::ChooseImage(path, image_dialog().pick_file()))
            }
            Action::RemoveImage(path) => {
                self.set_image(&path, None)?;
                return done("Image removed".into());
            }
            Action::Duplicate(path) => {
                let mut copy = self.entry(&path)?.package.clone();
                copy.name += " copy";
                let added = self.library.add(&copy)?;
                self.reload()?;
                self.selected = Some(Selected::Entry(added));
                return done(format!("Added \"{}\"", copy.name));
            }
            Action::NewWithClaude if self.link.warning().is_some() => {
                self.claude = Some(claude::Window::new(&self.link));
            }
            Action::Claude(_) | Action::NewWithClaude if !self.knows_claude() => {
                self.claude = Some(claude::Window::new(&self.link));
            }
            Action::Claude(path) => self.open_studio(View::Package(path)),
            Action::NewWithClaude if self.studio.is_busy() => self.open_studio(View::Latest),
            Action::NewWithClaude => self.open_studio(View::New),
            Action::LeaveClaude => {
                self.left_claude = true;
                self.status = None;
                if let Some(path) = self.studio.path.clone() {
                    self.selected = Some(Selected::Entry(path));
                }
                self.screen = Screen::Packages;
            }
            Action::Connection => self.claude = Some(claude::Window::new(&self.link)),
            Action::GoBack(path, number) => {
                self.library.go_back(&path, number)?;
                self.reload()?;
                self.studio.show_now();
                let what = match number {
                    0 => "how it was before Claude".into(),
                    n => format!("iteration {n}"),
                };
                return done(format!("Back to {what}. Tell Claude how to go on"));
            }
            Action::ApplyIteration(path, number, style) => {
                let package = self.library.iteration(&path, number)?.only_style(style);
                self.desktop.apply(&package)?;
                // The list marks what is on the desktop, and this isn't what the list has.
                self.note_applied(None)?;
                let what = match number {
                    0 => "as it was before Claude".into(),
                    n => format!("iteration {n}"),
                };
                return done(format!(
                    "Applied \"{}\", {what}, to your desktop",
                    package.name
                ));
            }
            Action::CopyIteration(path, number) => {
                let mut copy = self.library.iteration(&path, number)?;
                copy.name += &format!(" {number}");
                self.library.add(&copy)?;
                self.reload()?;
                return done(format!("Added \"{}\" to your packages", copy.name));
            }
            Action::SaveExtension => {
                let helper = self
                    .link
                    .helper
                    .as_ref()
                    .ok_or("The Claude helper is missing")?;
                let bytes = claude::extension(helper)?;
                self.pick(move || {
                    let dialog = FileDialog::new()
                        .add_filter("Claude extension", &[claude::EXTENSION])
                        .set_file_name(format!("Beadpoint.{}", claude::EXTENSION));
                    Picked::SaveExtension(bytes, dialog.save_file())
                });
            }
            Action::Back => {
                // Show the package just worked on, if it was ever saved.
                if let Some(path) = self.doc.path.take() {
                    self.chosen.insert(path.clone(), self.doc.style());
                    self.selected = Some(Selected::Entry(path));
                }
                self.open(Document::blank());
                self.screen = Screen::Packages;
            }
            Action::NameStyle { new } => {
                let name = if new {
                    String::new()
                } else {
                    self.doc.package.style_label(self.doc.style()).to_owned()
                };
                self.naming = Some((name, new));
            }
            Action::Recolor => {
                let room = self.doc.package.style_count() < MAX_STYLES;
                self.recoloring = Some(Recoloring::new(self.doc.cursors(), room));
            }
            Action::DeleteStyle => {
                self.doc.remove_style();
                return done("Variant deleted. It stays in your packages until you save".into());
            }
            Action::Close => self.closing = true,
            Action::ImportPackage => self.pick(|| {
                let dialog =
                    FileDialog::new().add_filter("Cursor packages", &[package::EXTENSION, "zip"]);
                Picked::ImportPackage(dialog.pick_file())
            }),
            Action::ImportFolder => {
                self.pick(|| Picked::ImportPackage(FileDialog::new().pick_folder()))
            }
            Action::ImportCursor => self.pick(|| {
                let dialog =
                    FileDialog::new().add_filter("Cursors and images", &import::CURSOR_EXTENSIONS);
                Picked::ImportCursor(dialog.pick_file())
            }),
            Action::ExportPackage(source) => {
                let package = self.package(&source)?.clone();
                self.pick(move || {
                    let dialog = FileDialog::new()
                        .add_filter("Cursor package", &[package::EXTENSION])
                        .set_file_name(format!("{}.{}", package.name, package::EXTENSION));
                    Picked::ExportPackage(package, dialog.save_file())
                });
            }
            Action::ExportWindows(source) => {
                let package = self.one_style(&source)?;
                self.pick(move || Picked::ExportWindows(package, FileDialog::new().pick_folder()));
            }
            Action::ExportLinux(source) => {
                let package = self.one_style(&source)?;
                self.pick(move || Picked::ExportLinux(package, FileDialog::new().pick_folder()));
            }
            Action::ExportCursor => {
                let cursor = self.doc.cursor().ok_or("There is no cursor to export")?;
                let mut cursor = cursor.clone();
                cursor.drop_undrawn_sizes();
                let (ext, bytes) = windows_pack::encode_native(&cursor.with_standard_sizes())?;
                let name = format!("{}.{ext}", self.doc.role.key());
                self.pick(move || {
                    let dialog = FileDialog::new()
                        .add_filter("Windows cursor", &[ext])
                        .set_file_name(name);
                    Picked::ExportCursor(bytes, dialog.save_file())
                });
            }
        }
        Ok(None)
    }

    /// Open a file dialog on its own thread. A dialog that is already open wins.
    fn pick(&mut self, open: impl FnOnce() -> Picked + Send + 'static) {
        if self.picking.is_some() {
            return;
        }
        let (send, receive) = std::sync::mpsc::channel();
        if cfg!(target_os = "macos") {
            // Windows, and so dialogs, only work on the main thread there.
            _ = send.send(open());
        } else {
            std::thread::spawn(move || _ = send.send(open()));
        }
        self.picking = Some(receive);
    }

    /// Go on with what the user picked, if they didn't cancel.
    fn picked(&mut self, picked: Picked) -> Result<Option<String>, AnyError> {
        let done = |s: String| Ok(Some(s));
        let exported = |path: &Path| done(format!("Exported to {}", path.display()));
        match picked {
            Picked::ImportPackage(Some(path)) => self.import_package(&path).map(Some),
            Picked::ImportCursor(Some(path)) => self.import_cursor(&path).map(Some),
            Picked::ExportPackage(package, Some(path)) => {
                library::export(&package, &path)?;
                exported(&path)
            }
            Picked::ExportWindows(package, Some(parent)) => {
                exported(&windows_pack::export_folder(&package, &parent)?)
            }
            Picked::ExportLinux(package, Some(parent)) => {
                exported(&xcursor::export_folder(&package, &parent)?)
            }
            Picked::ExportCursor(bytes, Some(path)) => {
                std::fs::write(&path, bytes)?;
                exported(&path)
            }
            Picked::SaveExtension(bytes, Some(path)) => {
                std::fs::write(&path, bytes)?;
                done(format!(
                    "Saved {}. Now install it in Claude",
                    path.display()
                ))
            }
            Picked::ChooseImage(package, Some(file)) => {
                let image = Arc::new(import::picture_from_file(&file)?);
                self.set_image(&package, Some(image))?;
                done("Image added".into())
            }
            Picked::DetailsImage(Some(file)) => {
                let image = Arc::new(import::picture_from_file(&file)?);
                if let Some(details) = &mut self.details {
                    details.icon = Some(image);
                }
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    /// Take in what a file dialog gave, once it has closed.
    fn check_picked(&mut self, ctx: &Context) {
        let Some(receiver) = &self.picking else {
            return;
        };
        match receiver.try_recv() {
            Ok(picked) => {
                self.picking = None;
                match self.picked(picked) {
                    Ok(Some(message)) => self.status = Some((message, false)),
                    Ok(None) => {}
                    Err(e) => self.status = Some((e.to_string(), true)),
                }
            }
            Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(100)),
            Err(TryRecvError::Disconnected) => self.picking = None,
        }
    }

    /// Change a saved package's picture.
    pub fn set_image(&mut self, path: &Path, icon: Option<Arc<Bitmap>>) -> Result<(), AnyError> {
        let mut package = self.entry(path)?.package.clone();
        package.icon = icon;
        self.library.save(&package, path)?;
        self.reload()
    }

    fn open(&mut self, doc: Document) {
        let all_sizes = self.doc.all_sizes;
        self.doc = doc;
        self.doc.all_sizes = all_sizes;
        // Start with the drawing that the desktop uses.
        if let Some(size) = self.desktop.pixel_size() {
            self.doc.open_size(size);
        }
        self.editor.reset_view();
        self.preview = false;
        self.screen = Screen::Editor;
    }

    fn open_details(&mut self, saving: bool, then: Option<Action>) {
        let p = &self.doc.package;
        self.details = Some(Details {
            name: p.name.clone(),
            author: p.author.clone(),
            license: p.license.clone(),
            icon: p.icon.clone(),
            saving,
            then,
        });
    }

    fn save(&mut self) -> Result<String, AnyError> {
        if self.doc.package.name.trim().is_empty() {
            self.doc.package.name = "Untitled".into();
        }
        match &self.doc.path {
            Some(path) => {
                let package = &self.doc.package;
                self.library.save(package, path)?;
            }
            None => {
                let added = self.library.add(&self.doc.package)?;
                self.doc.path = Some(added);
            }
        }
        self.doc.dirty = false;
        self.reload()?;
        Ok(format!("Saved \"{}\"", self.doc.package.name))
    }

    pub fn import_package(&mut self, path: &Path) -> Result<String, AnyError> {
        let package = import::package_from_path(path)?;
        let added = self.library.add(&package)?;
        self.reload()?;
        // In the editor, stay there: it may hold unsaved work.
        self.selected = Some(Selected::Entry(added));
        self.search.clear();
        Ok(format!(
            "Imported \"{}\" ({} cursors)",
            package.name,
            package.cursors.len()
        ))
    }

    /// Load a file into the selected state, starting a package if none is open.
    pub fn import_cursor(&mut self, path: &Path) -> Result<String, AnyError> {
        let cursor = import::cursor_from_file(path)?;
        if self.screen == Screen::Packages {
            self.open(Document::blank());
        }
        self.doc.set_cursor(Some(cursor));
        self.editor.reset_view();
        self.screen = Screen::Editor;
        Ok(format!("Imported into \"{}\"", self.doc.role.label()))
    }

    /// Packages and folders join the library; single cursors go in the selected state.
    pub fn import_dropped(&mut self, path: &Path) {
        let ext = path
            .extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        let result = if path.is_dir() || ext == package::EXTENSION || ext == "zip" {
            self.import_package(path)
        } else {
            self.import_cursor(path)
        };
        self.status = Some(match result {
            Ok(message) => (message, false),
            Err(e) => (e.to_string(), true),
        });
    }

    // ---- layout ----

    pub fn ui(&mut self, ctx: &Context) {
        self.apply_theme(ctx);
        self.art.begin(ctx);
        let mut actions = Vec::new();
        ctx.request_repaint_after(LOOK_EVERY);
        if self.checked.elapsed() >= LOOK_EVERY {
            self.check_library();
        }
        self.check_picked(ctx);
        self.hear_helper();

        let dialog_open = self.dialog_open();
        if ctx.input(|i| i.key_pressed(Key::F1)) {
            self.show_shortcuts = !self.show_shortcuts;
        }
        if !dialog_open && self.screen == Screen::Editor {
            self.editor.shortcuts(ctx, &mut self.doc);
            let save = KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
            if ctx.input_mut(|i| i.consume_shortcut(&save)) {
                actions.push(Action::Save);
            }
        }
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for path in dropped.into_iter().filter_map(|f| f.path) {
            self.import_dropped(&path);
        }
        if ctx.input(|i| i.viewport().close_requested()) && self.doc.dirty && !self.closing {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            actions.push(Action::Close);
        }

        if let Some(notice) = self.editor.notice.take() {
            self.status = Some((notice.into(), true));
        }
        if let Some(e) = self.editor.swatches.error.take() {
            self.status = Some((e, true));
        }
        self.app_bar(ctx, &mut actions);
        if self.screen == Screen::Packages {
            self.show_news(ctx);
        }
        match self.screen {
            Screen::Editor => self.editor_screen(ctx, &mut actions),
            Screen::Claude => {
                let pointer = self.desktop.pointer_size().unwrap_or(1);
                let (library, art) = (&self.library, &mut self.art);
                self.studio.screen(ctx, library, pointer, art, &mut actions);
            }
            Screen::Packages => {
                let desktop = &self.desktop;
                let originals = self
                    .originals
                    .get_or_insert_with(|| desktop.originals().ok());
                let shown = Shown {
                    entries: &self.entries,
                    applied: self.applied.as_ref().map(|a| a.0.as_path()),
                    applied_style: self.applied.as_ref().map_or(0, |a| a.1),
                    originals: originals.as_ref(),
                    can_restore: self.can_restore,
                    pointer_size: desktop.pointer_size(),
                };
                let (selected, search) = (&mut self.selected, &mut self.search);
                let (chosen, art) = (&mut self.chosen, &mut self.art);
                packages::screen(ctx, &shown, selected, chosen, search, art, &mut actions);
            }
        }

        self.show_preview(ctx);
        self.show_details(ctx);
        self.show_naming(ctx);
        self.show_recoloring(ctx);
        self.show_claude(ctx, &mut actions);
        self.show_shortcuts(ctx);
        self.show_settings(ctx);
        self.show_confirm(ctx);
        for action in actions {
            self.request(action);
        }
        self.note_open();
        if self.closing {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        self.art.end(ctx);
    }

    fn apply_theme(&mut self, ctx: &Context) {
        if self.theme_applied {
            return;
        }
        self.theme_applied = true;
        if let Some(theme) = self.theme {
            ctx.set_theme(theme);
            // Match the window's title bar.
            let system = match theme {
                Theme::Dark => SystemTheme::Dark,
                Theme::Light => SystemTheme::Light,
            };
            ctx.send_viewport_cmd(ViewportCommand::SetTheme(system));
        }
    }

    fn choose_theme(&mut self, theme: Theme) {
        self.theme = Some(theme);
        self.theme_applied = false;
        let name = if theme == Theme::Dark {
            "dark"
        } else {
            "light"
        };
        if let Err(e) = std::fs::write(&self.theme_file, name) {
            self.status = Some((format!("Couldn't remember the theme: {e}"), true));
        }
    }

    fn app_bar(&mut self, ctx: &Context, actions: &mut Vec<Action>) {
        TopBottomPanel::top("app_bar").show(ctx, |ui| {
            ui.add_space(5.0);
            let bar = ui
                .horizontal(|ui| {
                    if self.screen == Screen::Editor {
                        let r = widgets::button(ui, icon::ARROW_LEFT, "Packages");
                        if r.on_hover_text("Back to your packages").clicked() {
                            actions.push(Action::Back);
                        }
                    } else if self.screen == Screen::Claude {
                        let r = widgets::button(ui, icon::ARROW_LEFT, "Packages");
                        if r.on_hover_text("Back to your packages").clicked() {
                            actions.push(Action::LeaveClaude);
                        }
                        ui.heading("Claude");
                    } else {
                        ui.heading("Beadpoint");
                        let version = concat!("version ", env!("CARGO_PKG_VERSION"));
                        ui.colored_label(colors(ui.ctx()).muted, version);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.screen == Screen::Editor {
                            let size = self.doc.size;
                            let text = match self.doc.cursor().and(self.desktop.pixel_size()) {
                                Some(_) => format!("Apply at {size} px"),
                                None => "Apply to desktop".into(),
                            };
                            let r = widgets::primary_button(ui, icon::DESKTOP, &text);
                            let about = "Use these on your desktop, with the pointer at the size \
                                         that is open";
                            if r.on_hover_text(about).clicked() {
                                actions.push(Action::Apply(Source::Document));
                            }
                        }
                        if widgets::icon_button(ui, icon::GEAR, "Settings").clicked() {
                            self.settings = Some(settings::Window::new(&self.desktop));
                        }
                        if self.screen == Screen::Packages {
                            let r = widgets::button(ui, icon::SPARKLE, "Make with Claude");
                            if r.on_hover_text("Ask Claude for a new package").clicked() {
                                actions.push(Action::NewWithClaude);
                            }
                        }
                        if self.screen == Screen::Claude
                            && widgets::button(ui, icon::PLUGS, "Connection").clicked()
                        {
                            actions.push(Action::Connection);
                        }
                    });
                })
                .response
                .rect;
            if self.screen == Screen::Editor {
                self.package_bar(ui, bar, actions);
            }
            ui.add_space(4.0);
        });
        TopBottomPanel::bottom("status").show(ctx, |ui| match (&self.status, self.screen) {
            (Some((text, true)), _) => _ = ui.colored_label(colors(ui.ctx()).danger, text),
            (Some((text, false)), _) => _ = ui.label(text),
            (None, Screen::Editor) => {
                let tips =
                    "Scroll to zoom, middle-drag to pan, right-drag to measure, F1 for shortcuts";
                ui.colored_label(colors(ui.ctx()).muted, tips);
            }
            (None, Screen::Claude) => {
                let tip = "Claude goes on in your chat with it. Hover a tile to use that cursor";
                ui.colored_label(colors(ui.ctx()).muted, tip);
            }
            (None, Screen::Packages) => {
                ui.colored_label(
                    colors(ui.ctx()).muted,
                    "Drop a package or a folder of cursors here to add it",
                );
            }
        });
    }

    /// The open package's name, its menu and Save, in the middle of the bar.
    fn package_bar(&mut self, ui: &mut Ui, bar: Rect, actions: &mut Vec<Action>) {
        // Centred using the width it had last frame.
        let id = Id::new("package_bar_width");
        let width = ui.data(|d| d.get_temp::<f32>(id));
        let at = Rect::from_center_size(bar.center(), vec2(width.unwrap_or(200.0), bar.height()));
        let layout = Layout::left_to_right(Align::Center);
        let mut ui = ui.new_child(UiBuilder::new().max_rect(at).layout(layout));

        let name = &self.doc.package.name;
        let mut title: String = name.chars().take(30).collect();
        if title.len() < name.len() {
            title += "...";
        }
        if self.doc.dirty {
            title += " (unsaved)";
        }
        widgets::title_menu(&mut ui, &title, "Package menu", |ui| {
            if widgets::menu_item(ui, true, icon::TAG, "Name, author and image...").clicked() {
                actions.push(Action::Details);
            }
            if widgets::menu_item(ui, true, icon::EYE, "Preview all cursors").clicked() {
                actions.push(Action::Preview);
            }
            ui.separator();
            packages::export_items(ui, Source::Document, actions);
        });
        self.style_menu(&mut ui, actions);
        let r = widgets::button(&mut ui, icon::FLOPPY_DISK, "Save");
        if r.on_hover_text(crate::editor::keys("Save to your packages (Ctrl+S)"))
            .clicked()
        {
            actions.push(Action::Save);
        }
        let used = ui.min_rect().width();
        if width.is_none_or(|w| (w - used).abs() > 0.5) {
            ui.data_mut(|d| d.insert_temp(id, used));
            ui.ctx().request_discard("centring the package name");
        }
    }

    /// Switches between the package's variants, and adds, names or deletes them.
    fn style_menu(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let (count, current) = (self.doc.package.style_count(), self.doc.style());
        let title: String = match count {
            1 => "No variants".into(),
            _ => self
                .doc
                .package
                .style_label(current)
                .chars()
                .take(24)
                .collect(),
        };
        let mut picked = None;
        widgets::title_menu(ui, &title, "Variants", |ui| {
            if count > 1 {
                for style in 0..count {
                    let mark = if style == current {
                        icon::CHECK
                    } else {
                        icon::PALETTE
                    };
                    let label = self.doc.package.style_label(style);
                    // Names can repeat, or match another item.
                    ui.push_id(style, |ui| {
                        if widgets::menu_item(ui, true, mark, label).clicked() {
                            picked = Some(style);
                        }
                    });
                }
                ui.separator();
            }
            let r = widgets::menu_item(ui, count < MAX_STYLES, icon::PLUS, "Add a variant...");
            if r.on_hover_text("Starts as a copy of this one").clicked() {
                actions.push(Action::NameStyle { new: true });
            }
            let filled = !self.doc.cursors().is_empty();
            if widgets::menu_item(ui, filled, icon::PAINT_BRUSH, "Recolour...").clicked() {
                actions.push(Action::Recolor);
            }
            if widgets::menu_item(ui, true, icon::TAG, "Rename this variant...").clicked() {
                actions.push(Action::NameStyle { new: false });
            }
            let delete = "Delete this variant...";
            if widgets::danger_item(ui, count > 1, icon::TRASH, delete).clicked() {
                actions.push(Action::DeleteStyle);
            }
        });
        if let Some(style) = picked {
            self.doc.select_style(style);
        }
    }

    fn show_recoloring(&mut self, ctx: &Context) {
        let Some(open) = &mut self.recoloring else {
            return;
        };
        let current = self.doc.package.style_label(self.doc.style());
        let Some(outcome) = open.ui(ctx, current, &mut self.art) else {
            return;
        };
        let done = self.recoloring.take().expect("checked above");
        if matches!(outcome, Outcome::Cancel) {
            return;
        }
        let new = done.recolor.apply(self.doc.cursors());
        if done.as_new {
            let name = done.name.trim();
            self.status = Some((format!("Added the variant \"{name}\""), false));
            self.doc.add_style(name.to_owned(), new);
        } else {
            self.doc.set_cursors(new);
            self.status = Some(("Recoloured this variant".into(), false));
        }
    }

    /// Lines above the packages, for what the user can do now or later.
    fn show_news(&mut self, ctx: &Context) {
        let strays = self.strays.names().join(", ");
        if !strays.is_empty() {
            let text = format!(
                "Claude saved packages in this app's old folder, as its helper is from an older \
                 version: {strays}. Restart Claude, then bring them over."
            );
            let (yes, no) = ("Bring them over", "Leave them");
            match news(ctx, "strays", &text, (icon::DOWNLOAD_SIMPLE, yes), no) {
                Some(true) => self.bring_strays(),
                Some(false) => self.tell(|app| app.strays.leave()),
                None => {}
            }
        }
        if let Some(version) = self.updates.available() {
            let text = format!("Beadpoint {version} is available. You have {VERSION}.");
            let page = updates::page(version);
            let yes = (icon::ARROW_SQUARE_OUT, "Get it");
            match news(ctx, "update", &text, yes, "Skip this version") {
                Some(true) => ctx.open_url(OpenUrl::new_tab(page)),
                Some(false) => self.tell(|app| app.updates.hide()),
                None => {}
            }
        }
    }

    /// Do something that only matters to the user if it fails.
    fn tell(&mut self, run: impl FnOnce(&mut Self) -> cursor_core::Result<()>) {
        if let Err(e) = run(self) {
            self.status = Some((e.to_string(), true));
        }
    }

    fn bring_strays(&mut self) {
        let brought = self.strays.bring(&self.library);
        // Some may have come over before one failed.
        let result = self.reload().and_then(|()| Ok(brought?));
        self.status = Some(match result {
            Ok(all) => {
                if let Some((_, path)) = all.first() {
                    self.selected = Some(Selected::Entry(path.clone()));
                }
                let names: Vec<_> = all.into_iter().map(|(name, _)| name).collect();
                (format!("Brought over {}", names.join(", ")), false)
            }
            Err(e) => (format!("Couldn't bring them over: {e}"), true),
        });
    }

    fn show_claude(&mut self, ctx: &Context, actions: &mut Vec<Action>) {
        let Some(open) = &mut self.claude else {
            return;
        };
        match open.ui(ctx, &self.link) {
            Some(claude::Outcome::SaveFile) => actions.push(Action::SaveExtension),
            Some(claude::Outcome::Close) => self.claude = None,
            None => {}
        }
    }

    fn show_settings(&mut self, ctx: &Context) {
        let Some(open) = &mut self.settings else {
            return;
        };
        match open.ui(ctx, &self.desktop, &mut self.updates) {
            Some(settings::Outcome::Theme(theme)) => self.choose_theme(theme),
            Some(settings::Outcome::Close) => self.settings = None,
            None => {}
        }
    }

    fn show_naming(&mut self, ctx: &Context) {
        let Some((name, new)) = &mut self.naming else {
            return;
        };
        let new = *new;
        let modal = Modal::new(Id::new("name_variant")).show(ctx, |ui| {
            ui.set_width(300.0);
            let current = self.doc.package.style_label(self.doc.style());
            if new {
                ui.heading("Add a variant");
                let text = format!("Starts as a copy of \"{current}\", ready to change.");
                ui.colored_label(colors(ui.ctx()).muted, text);
            } else {
                ui.heading("Rename this variant");
            }
            ui.add_space(6.0);
            let label = ui.colored_label(colors(ui.ctx()).muted, "Variant name");
            let r = widgets::text_field(ui, name, f32::INFINITY).labelled_by(label.id);
            let id = Id::new("name_variant_focused");
            if !ui.data(|d| d.get_temp(id).unwrap_or(false)) {
                ui.data_mut(|d| d.insert_temp(id, true));
                r.request_focus();
            }
            ui.add_space(10.0);
            let named = !name.trim().is_empty();
            let accept = if new { "Add variant" } else { "Rename" };
            let clicked = ui
                .horizontal(|ui| {
                    let ok = ui
                        .add_enabled_ui(named, |ui| {
                            widgets::primary_button(ui, icon::CHECK, accept).clicked()
                        })
                        .inner;
                    let cancel = widgets::button(ui, icon::X, "Cancel").clicked();
                    if ok {
                        Some(true)
                    } else {
                        cancel.then_some(false)
                    }
                })
                .inner;
            let enter = named && ui.input(|i| i.key_pressed(Key::Enter));
            if enter { Some(true) } else { clicked }
        });
        let choice = if modal.should_close() {
            Some(false)
        } else {
            modal.inner
        };
        let Some(accepted) = choice else { return };
        ctx.data_mut(|d| d.remove::<bool>(Id::new("name_variant_focused")));
        let Some((name, _)) = self.naming.take().filter(|_| accepted) else {
            return;
        };
        let name = name.trim().to_owned();
        let style = self.doc.style();
        if new {
            self.doc.add_style(name, self.doc.cursors().clone());
        } else if self.doc.package.style_label(style) != name {
            self.doc.package.rename_style(style, name);
            self.doc.dirty = true;
        }
    }

    fn editor_screen(&mut self, ctx: &Context, actions: &mut Vec<Action>) {
        let Self {
            doc, editor, art, ..
        } = self;
        TopBottomPanel::bottom("frames")
            .exact_height(100.0)
            .show(ctx, |ui| {
                ui.add_space(7.0);
                editor.frames(ui, doc, art);
            });
        SidePanel::left("states")
            .exact_width(196.0)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                editor.states(ui, doc, art, actions);
            });
        SidePanel::left("tools")
            .exact_width(50.0)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                editor.toolbar(ui);
            });
        SidePanel::right("properties")
            .exact_width(200.0)
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    editor.properties(ui, doc, art);
                });
            });
        TopBottomPanel::top("options").show(ctx, |ui| {
            ui.add_space(4.0);
            editor.options(ui, doc);
            ui.add_space(3.0);
        });
        if doc.bitmap().is_some() {
            TopBottomPanel::bottom("view")
                .frame(Frame::new().fill(colors(ctx).canvas).inner_margin(8))
                .show_separator_line(false)
                .show(ctx, |ui| editor.view_bar(ui, doc));
        }
        let backdrop = Frame::new().fill(colors(ctx).canvas);
        CentralPanel::default().frame(backdrop).show(ctx, |ui| {
            editor.canvas(ui, doc, art, actions);
        });
    }

    fn show_shortcuts(&mut self, ctx: &Context) {
        if !self.show_shortcuts {
            return;
        }
        let modal = Modal::new(Id::new("shortcuts")).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.heading("Shortcuts");
            // Room for the title and the button, also in a small window.
            let height = ui.ctx().content_rect().height() - 140.0;
            let list = ScrollArea::vertical()
                .max_height(height)
                // At its full height at once, or the window grows bit by bit.
                .min_scrolled_height(height);
            list.show(ui, |ui| {
                Grid::new("shortcut_list")
                    .num_columns(2)
                    .min_row_height(20.0)
                    .show(ui, |ui| {
                        for (group, items) in crate::editor::SHORTCUTS {
                            ui.colored_label(colors(ui.ctx()).muted, group);
                            ui.end_row();
                            for (keys, what) in items {
                                ui.monospace(crate::editor::keys(keys));
                                ui.label(crate::editor::keys(what));
                                ui.end_row();
                            }
                        }
                    });
            });
            ui.add_space(8.0);
            widgets::button(ui, icon::X, "Close").clicked()
        });
        if modal.inner || modal.should_close() {
            self.show_shortcuts = false;
        }
    }

    fn show_details(&mut self, ctx: &Context) {
        let Some(details) = &mut self.details else {
            return;
        };
        let art = &mut self.art;
        let mut choose = false;
        let modal = Modal::new(Id::new("details")).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.heading(if details.saving {
                "Name your package"
            } else {
                "Package details"
            });
            ui.add_space(6.0);
            for (name, text) in [
                ("Name", &mut details.name),
                ("Author", &mut details.author),
                ("License", &mut details.license),
            ] {
                let label = ui.colored_label(colors(ui.ctx()).muted, name);
                widgets::text_field(ui, text, f32::INFINITY).labelled_by(label.id);
                ui.add_space(4.0);
            }
            ui.colored_label(colors(ui.ctx()).muted, "Image");
            ui.horizontal(|ui| {
                let (tile, _) = ui.allocate_exact_size(Vec2::splat(56.0), Sense::hover());
                ui.painter().rect_filled(tile, 3.0, colors(ui.ctx()).tile);
                if let Some(icon) = &details.icon {
                    art.picture(ui.painter(), icon, tile);
                }
                choose = widgets::button(ui, icon::IMAGE, "Choose image...").clicked();
                if details.icon.is_some()
                    && widgets::icon_button(ui, icon::TRASH, "Remove image").clicked()
                {
                    details.icon = None;
                }
            });
            ui.add_space(4.0);
            let named = !details.name.trim().is_empty();
            if !named {
                ui.colored_label(colors(ui.ctx()).danger, "Give the package a name");
            }
            ui.add_space(6.0);
            let accept = if details.saving {
                "Save package"
            } else {
                "Done"
            };
            let clicked = ui
                .horizontal(|ui| {
                    let ok = widgets::primary_button(ui, icon::CHECK, accept).clicked();
                    let cancel = widgets::button(ui, icon::X, "Cancel").clicked();
                    if ok {
                        Some(true)
                    } else {
                        cancel.then_some(false)
                    }
                })
                .inner;
            let enter = ui.input(|i| i.key_pressed(Key::Enter));
            (if enter { Some(true) } else { clicked }).filter(|ok| named || !ok)
        });
        if choose {
            self.pick(|| Picked::DetailsImage(image_dialog().pick_file()));
            return;
        }
        let choice = if modal.should_close() {
            Some(false)
        } else {
            modal.inner
        };
        let Some(accepted) = choice else { return };
        let details = self.details.take().expect("checked above");
        if !accepted {
            return;
        }
        let p = &mut self.doc.package;
        let new = [
            details.name.trim(),
            details.author.trim(),
            details.license.trim(),
        ];
        if new != [p.name.as_str(), p.author.as_str(), p.license.as_str()] {
            [p.name, p.author, p.license] = new.map(String::from);
            self.doc.dirty = true;
        }
        if details.icon != p.icon {
            p.icon = details.icon;
            self.doc.dirty = true;
        }
        if details.saving {
            self.save_then(details.then);
        }
    }

    /// Save, then carry on. If saving fails, keep the work and show the error.
    fn save_then(&mut self, then: Option<Action>) {
        match self.save() {
            Ok(message) => self.status = Some((message, false)),
            Err(e) => return self.status = Some((e.to_string(), true)),
        }
        if let Some(action) = then {
            self.run(action);
        }
    }

    fn show_preview(&mut self, ctx: &Context) {
        if self.preview && self.screen == Screen::Editor {
            let (backdrop, art) = (&mut self.backdrop, &mut self.art);
            let p = &self.doc.package;
            let title = match p.style_count() {
                1 => p.name.clone(),
                _ => format!("{}, {}", p.name, p.style_label(self.doc.style())),
            };
            self.preview = packages::preview(ctx, &title, self.doc.cursors(), backdrop, art);
        }
    }

    fn show_confirm(&mut self, ctx: &Context) {
        let Some(action) = self.confirm.clone() else {
            return;
        };
        let deleting = match &action {
            Action::Delete(path) => {
                let name = self.entry(path).map_or("", |e| &e.package.name);
                let what = "and any iterations of it will be permanently deleted.";
                Some(("Delete this package?", format!("\"{name}\" {what}")))
            }
            Action::DeleteStyle => {
                let name = self.doc.package.style_label(self.doc.style());
                let what = "and all its cursors will be removed from this package.";
                Some(("Delete this variant?", format!("\"{name}\" {what}")))
            }
            _ => None,
        };
        let modal = Modal::new(Id::new("confirm")).show(ctx, |ui| {
            ui.set_width(340.0);
            let mut choice = None;
            if let Some((heading, text)) = &deleting {
                ui.heading(*heading);
                ui.label(text);
            } else {
                ui.heading("Save your changes?");
                ui.label(format!(
                    "\"{}\" has unsaved changes.",
                    self.doc.package.name
                ));
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if deleting.is_some() {
                    if widgets::danger_button(ui, icon::TRASH, "Delete").clicked() {
                        choice = Some((false, true));
                    }
                } else {
                    if widgets::button(ui, icon::FLOPPY_DISK, "Save changes").clicked() {
                        choice = Some((true, true));
                    }
                    if widgets::danger_button(ui, icon::TRASH, "Discard").clicked() {
                        choice = Some((false, true));
                    }
                }
                if widgets::button(ui, icon::X, "Cancel").clicked() {
                    choice = Some((false, false));
                }
            });
            choice
        });
        let dismissed = modal.should_close();
        match modal.inner {
            Some((save, go_ahead)) => {
                self.confirm = None;
                match (save, go_ahead) {
                    (true, _) if self.doc.path.is_none() => self.open_details(true, Some(action)),
                    (true, _) => self.save_then(Some(action)),
                    (false, true) => self.run(action),
                    (false, false) => {}
                }
            }
            None if dismissed => self.confirm = None,
            None => {}
        }
    }
}

/// A line with something to do about it. True if the user wants to, false if not.
fn news(ctx: &Context, id: &str, text: &str, yes: (&str, &str), no: &str) -> Option<bool> {
    let line = TopBottomPanel::top(Id::new(("news", id)));
    let shown = line.show(ctx, |ui| {
        ui.add_space(3.0);
        let clicked = ui.horizontal_wrapped(|ui| {
            ui.label(text);
            let yes = widgets::button(ui, yes.0, yes.1).clicked();
            let no = widgets::button(ui, icon::X, no).clicked();
            (yes || no).then_some(yes)
        });
        ui.add_space(3.0);
        clicked.inner
    });
    shown.inner
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // There is no vsync to hold back egui's own animations, or a fast mouse.
        std::thread::sleep(SHORTEST_FRAME.saturating_sub(self.drawn.elapsed()));
        self.drawn = Instant::now();
        self.ui(ctx);
    }
}
