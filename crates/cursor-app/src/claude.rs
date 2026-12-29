//! Connecting the user's own Claude, so it can make packages.

use crate::style::colors;
use crate::widgets::{self, icon};
use cursor_core::library;
use cursor_platform::versions::{self, Via};
use cursor_platform::{ABOUT, DESKTOP_SEEN, FOR_DESKTOP, VERSION};
use eframe::egui::*;
use serde_json::{Value, json};
use std::io::{Cursor, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use zip::{ZipWriter, write::SimpleFileOptions};

#[cfg(windows)]
const HELPER: &str = "beadpoint-mcp.exe";
#[cfg(not(windows))]
const HELPER: &str = "beadpoint-mcp";
pub const EXTENSION: &str = "mcpb";

/// The program that gives Claude its tools. It is installed beside this one.
pub fn helper() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.with_file_name(HELPER);
    path.exists().then_some(path)
}

/// A program to run without a window of its own.
pub(crate) fn quiet(program: &Path) -> std::process::Command {
    let mut run = std::process::Command::new(program);
    run.stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        run.creation_flags(CREATE_NO_WINDOW);
    }
    run
}

/// Whether a helper is of this version, and works on the same packages. An older one may do
/// neither, for example when only the app was built again.
pub fn is_current(helper: &Path) -> bool {
    // One that doesn't know the option says so, and prints nothing here.
    quiet(helper)
        .arg(ABOUT)
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim_end() == cursor_platform::about())
}

/// Where Claude for desktop keeps its settings, if it is installed.
#[cfg(not(windows))]
pub fn find_settings() -> Option<PathBuf> {
    let folder = dirs::config_dir()?.join("Claude");
    folder
        .is_dir()
        .then(|| folder.join("claude_desktop_config.json"))
}

#[cfg(windows)]
pub fn find_settings() -> Option<PathBuf> {
    // The packaged edition of Claude sees its own copy of this folder.
    let packages = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Packages");
    let packaged = std::fs::read_dir(packages).into_iter().flatten().flatten();
    let packaged = packaged
        .filter(|i| i.file_name().to_string_lossy().starts_with("Claude_"))
        .map(|i| i.path().join(r"LocalCache\Roaming\Claude"));
    let normal = PathBuf::from(std::env::var_os("APPDATA")?).join("Claude");
    let folder = packaged.chain([normal]).find(|p| p.is_dir())?;
    Some(folder.join("claude_desktop_config.json"))
}

type AnyError = Box<dyn std::error::Error + Send + Sync>;

const SERVERS: &str = "mcpServers";
const NAME: &str = "beadpoint";
/// What it was called before, up to version 0.8.2.
const OLD_NAME: &str = "cursor-editor";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Status {
    NoClaude,
    NotConnected,
    /// It was connected, but Claude has since written its settings without it.
    Lost,
    /// Claude starts the helper of another copy of the app.
    Elsewhere,
    /// The helper beside this program is of another version.
    Outdated,
    /// Claude reads its settings when it starts, and keeps the helper it has until then.
    NeedsRestart,
    Connected,
}

/// The connection to Claude for desktop: an entry in its settings.
pub struct Link {
    /// Claude's settings file. `None` if it isn't installed.
    pub settings: Option<PathBuf>,
    /// The program that Claude talks to. `None` if it is missing.
    pub helper: Option<PathBuf>,
    /// The helper isn't [current](is_current).
    pub outdated: bool,
    /// Claude's latest step was made by a helper of another version.
    pub saw_other: bool,
    data_dir: PathBuf,
}

/// How long a connection that is behind is worth a warning. One that wasn't used for this long
/// may be gone, which nothing tells us.
const RECENT: Duration = Duration::from_secs(7 * 24 * 60 * 60);

impl Link {
    /// Not looking for Claude yet, so that tests never find the real one.
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            settings: None,
            helper: None,
            outdated: false,
            saw_other: false,
            data_dir,
        }
    }

    /// Notes that the user asked to connect.
    fn wanted_file(&self) -> PathBuf {
        self.data_dir.join("claude-connect")
    }
    fn seen_file(&self) -> PathBuf {
        self.data_dir.join(DESKTOP_SEEN)
    }

    fn entry(&self) -> Option<Value> {
        let helper = self.helper.as_ref()?.to_str()?;
        Some(json!({ "command": helper, "args": [FOR_DESKTOP] }))
    }

    pub fn status(&self) -> Status {
        let Some(settings) = &self.settings else {
            return Status::NoClaude;
        };
        let there = read(settings).ok().map(|s| s[SERVERS][NAME].clone());
        let ours = self.entry();
        if ours.is_none() || there != ours {
            let other = there.is_some_and(|t| t["command"].is_string());
            return if ours.is_some() && other {
                Status::Elsewhere
            } else if self.wanted_file().exists() {
                Status::Lost
            } else {
                Status::NotConnected
            };
        }
        if self.outdated {
            Status::Outdated
        } else if self.seen_version().as_deref() == Some(VERSION) {
            Status::Connected
        } else {
            Status::NeedsRestart
        }
    }

    /// The version of the helper that Claude started last.
    fn seen_version(&self) -> Option<String> {
        std::fs::read_to_string(self.seen_file()).ok()
    }

    /// The connections made without the button that still start an older helper, as seen since
    /// this version of the app was first opened.
    pub fn behind(&self) -> Vec<Via> {
        let time = |file: &Path| file.metadata().and_then(|m| m.modified()).ok();
        let Some(updated) = time(&versions::app_file(&self.data_dir)) else {
            return Vec::new();
        };
        let is_behind = |via: &Via| {
            let file = via.seen_file(&self.data_dir);
            let version = std::fs::read_to_string(&file).unwrap_or_default();
            let used = time(&file).filter(|t| *t >= updated);
            // One from the future was used just now, by a clock that has changed since.
            let recent = used.is_some_and(|t| t.elapsed().is_ok_and(|e| e < RECENT));
            recent && versions::is_newer(VERSION, &version)
        };
        let others = Via::ALL.into_iter().filter(|v| *v != Via::Desktop);
        others.filter(is_behind).collect()
    }

    /// What the user should know without asking: that Claude's changes may not show up here.
    pub fn warning(&self) -> Option<&'static str> {
        let known = match self.status() {
            Status::Elsewhere => Some(
                "Claude is connected to another copy of Beadpoint. Choose Make with Claude to \
                 connect it to this one",
            ),
            Status::Outdated => Some(
                "Claude's helper is of another version than Beadpoint, so its packages may not \
                 show up here. Choose Make with Claude to see what to do",
            ),
            Status::NeedsRestart if self.seen_version().is_some() => {
                Some("Beadpoint was updated. Restart Claude if it is open, so that it is too")
            }
            _ => None,
        };
        let others = self.saw_other || !self.behind().is_empty();
        known.or(others.then_some(
            "Claude uses a helper from another version of Beadpoint. Choose Make with Claude to \
             see what to do",
        ))
    }

    pub fn connect(&self) -> Result<(), AnyError> {
        let settings = self.settings.as_ref().ok_or("Claude isn't installed")?;
        let entry = self.entry().ok_or("The Claude helper is missing")?;
        let mut all = read(settings)?;
        let servers = all
            .as_object_mut()
            .expect("read makes sure")
            .entry(SERVERS)
            .or_insert_with(|| json!({}));
        let servers = servers.as_object_mut().ok_or(NOT_UNDERSTOOD)?;
        servers.insert(NAME.into(), entry);
        self.write(settings, &all)?;
        // What Claude did before says nothing about this time.
        if let Err(e) = std::fs::remove_file(self.seen_file())
            && e.kind() != ErrorKind::NotFound
        {
            return Err(e.into());
        }
        Ok(std::fs::write(self.wanted_file(), "")?)
    }

    /// Move a connection made under the app's old name to this one.
    pub fn carry_over(&self) -> Result<(), AnyError> {
        let (Some(settings), Some(entry)) = (&self.settings, self.entry()) else {
            return Ok(());
        };
        let mut all = read(settings)?;
        let Some(servers) = all.get_mut(SERVERS).and_then(Value::as_object_mut) else {
            return Ok(());
        };
        let old = servers.get(OLD_NAME).and_then(|e| e["command"].as_str());
        if !old.is_some_and(|c| c.contains("cursor-editor-mcp")) {
            return Ok(());
        }
        servers.shift_remove(OLD_NAME);
        servers.entry(NAME).or_insert(entry);
        self.write(settings, &all)?;
        // Claude has to start the new helper first. An empty note says that it had an old one.
        Ok(std::fs::write(self.seen_file(), "")?)
    }

    pub fn disconnect(&self) -> Result<(), AnyError> {
        if let Some(settings) = &self.settings {
            let mut all = read(settings)?;
            if let Some(servers) = all[SERVERS].as_object_mut()
                && [NAME, OLD_NAME].map(|n| servers.shift_remove(n)) != [None, None]
            {
                self.write(settings, &all)?;
            }
        }
        for file in [self.wanted_file(), self.seen_file()] {
            if let Err(e) = std::fs::remove_file(file)
                && e.kind() != ErrorKind::NotFound
            {
                return Err(e.into());
            }
        }
        Ok(())
    }

    fn write(&self, settings: &Path, all: &Value) -> Result<(), AnyError> {
        if settings.exists() {
            let backup = self.data_dir.join("claude-settings-backup.json");
            std::fs::copy(settings, backup)?;
        }
        Ok(library::write_whole(
            settings,
            &serde_json::to_vec_pretty(all)?,
        )?)
    }
}

const NOT_UNDERSTOOD: &str = "Claude's settings file has something in it that this app doesn't \
                              understand, so it was left alone";

/// Claude's settings, which are always an object.
fn read(settings: &Path) -> Result<Value, AnyError> {
    let text = match std::fs::read_to_string(settings) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(json!({})),
        Err(e) => return Err(e.into()),
    };
    // Some editors put an invisible mark at the start.
    let text = text.trim_start_matches('\u{feff}');
    if text.trim().is_empty() {
        return Ok(json!({}));
    }
    match serde_json::from_str(text) {
        Ok(all @ Value::Object(_)) => Ok(all),
        _ => Err(NOT_UNDERSTOOD.into()),
    }
}

/// What to ask Claude for.
pub fn examples(ui: &mut Ui) {
    let muted = colors(ui.ctx()).muted;
    for idea in [
        "Make me a frosty blue cursor package, with a turning snowflake for busy.",
        "Give me three takes on the arrow as variants, so I can pick one.",
        "I liked iteration 2 more. Go on from that one, and only make the hand rounder.",
    ] {
        ui.add(Label::new(RichText::new(format!("\"{idea}\"")).color(muted)).wrap());
    }
    ui.add_space(4.0);
    let limits = "Claude can add and change packages, but can't delete them or apply them \
                      to your desktop. That stays with you.";
    ui.add(Label::new(limits).wrap());
}

/// The open window.
pub struct Window {
    status: Status,
    checked: Instant,
    copied: bool,
    error: Option<String>,
}

pub enum Outcome {
    Close,
    SaveFile,
}

impl Window {
    pub fn new(link: &Link) -> Self {
        Self {
            status: link.status(),
            checked: Instant::now(),
            copied: false,
            error: None,
        }
    }

    fn did(&mut self, link: &Link, result: Result<(), AnyError>) {
        self.error = result.err().map(|e| e.to_string());
        self.status = link.status();
        self.checked = Instant::now();
    }

    pub fn ui(&mut self, ctx: &Context, link: &Link) -> Option<Outcome> {
        // It changes when Claude starts, or writes its settings.
        if self.checked.elapsed() >= Duration::from_secs(1) {
            self.status = link.status();
            self.checked = Instant::now();
        }
        let height = ctx.content_rect().height() - 60.0;
        let modal = Modal::new(Id::new("claude")).show(ctx, |ui| {
            ui.set_width(470.0);
            // Else it is held to the space below the top of the window as it was last.
            ui.set_max_height(height);
            let area = ScrollArea::vertical().max_height(height - 40.0);
            let out = area.show(ui, |ui| self.content(ui, link)).inner;
            ui.add_space(8.0);
            let close = widgets::button(ui, icon::X, "Close").clicked();
            if close { Some(Outcome::Close) } else { out }
        });
        if modal.should_close() {
            return Some(Outcome::Close);
        }
        modal.inner
    }

    fn content(&mut self, ui: &mut Ui, link: &Link) -> Option<Outcome> {
        ui.heading("Make packages with Claude");
        let about = "Connect your own Claude, then ask it for cursors. It draws them into \
                         your packages, looks at the result and improves it. You see every step \
                         here, and can compare its iterations.";
        ui.add(Label::new(about).wrap());
        ui.add_space(10.0);
        let mut out = None;
        if let Some(helper) = &link.helper {
            self.connection(ui, link);
            behind(ui, link, self.status);
            ui.add_space(10.0);
            ui.strong("Then ask for something like");
            examples(ui);
            ui.add_space(6.0);
            CollapsingHeader::new("Other ways to connect").show(ui, |ui| {
                out = self.other_ways(ui, helper);
            });
        } else {
            let text = "The part that connects to Claude is missing. Installing Beadpoint \
                            again brings it back.";
            let danger = colors(ui.ctx()).danger;
            ui.add(Label::new(RichText::new(text).color(danger)).wrap());
        }
        out
    }

    fn connection(&mut self, ui: &mut Ui, link: &Link) {
        let c = colors(ui.ctx());
        let (symbol, color, title, about) = match self.status {
            Status::NoClaude => (
                icon::WARNING_CIRCLE,
                c.muted,
                "Claude for desktop isn't installed",
                "Install it and sign in, then open this window again.",
            ),
            Status::NotConnected => (
                icon::PLUGS,
                c.muted,
                "Not connected",
                "This adds Beadpoint to the tools in Claude for desktop.",
            ),
            Status::Lost => (
                icon::WARNING_CIRCLE,
                c.danger,
                "The connection was removed",
                "Claude saved its settings without it. Quit Claude first, then connect again.",
            ),
            Status::Elsewhere => (
                icon::WARNING_CIRCLE,
                c.danger,
                "Claude uses another copy of Beadpoint",
                "Its packages may not show up here. Quit Claude first, then connect it to this one.",
            ),
            Status::Outdated => (
                icon::WARNING_CIRCLE,
                c.danger,
                "Claude's helper is of another version",
                "Its packages may not show up here. Install Beadpoint again, or build the helper \
                 with \"cargo build -p cursor-mcp\". Then restart Claude and Beadpoint.",
            ),
            Status::NeedsRestart => (
                icon::ARROWS_CLOCKWISE,
                c.accent,
                "Restart Claude to finish",
                "Right-click Claude's icon near the clock and choose Quit. Closing its window \
                 isn't enough. Then open Claude again.",
            ),
            Status::Connected => (
                icon::CHECK_CIRCLE,
                c.accent,
                "Connected",
                "Claude can use Beadpoint. Ask it for a package in a new chat.",
            ),
        };
        Frame::new()
            .stroke(Stroke::new(1.0, c.line))
            .corner_radius(4)
            .inner_margin(12)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(symbol).size(20.0).color(color));
                    ui.label(RichText::new(title).size(15.0));
                });
                ui.add(Label::new(RichText::new(about).color(c.muted)).wrap());
                ui.add_space(6.0);
                match self.status {
                    Status::NoClaude => {
                        ui.hyperlink_to("Get Claude", "https://claude.ai/download");
                    }
                    Status::NotConnected | Status::Lost | Status::Elsewhere => {
                        if widgets::primary_button(ui, icon::PLUGS, "Connect to Claude").clicked() {
                            self.did(link, link.connect());
                        }
                    }
                    Status::Outdated | Status::NeedsRestart | Status::Connected => {
                        if widgets::button(ui, icon::X, "Disconnect").clicked() {
                            self.did(link, link.disconnect());
                        }
                    }
                }
                if let Some(e) = &self.error {
                    ui.add(Label::new(RichText::new(e).color(c.danger)).wrap());
                }
            });
    }

    fn other_ways(&mut self, ui: &mut Ui, helper: &Path) -> Option<Outcome> {
        ui.strong("Claude Code");
        ui.label("Run this command once in a terminal:");
        let command = command(helper);
        let code = RichText::new(&command).monospace().size(11.5);
        ui.add(Label::new(code).wrap());
        let (symbol, text) = if self.copied {
            (icon::CHECK, "Copied")
        } else {
            (icon::COPY, "Copy command")
        };
        if widgets::button(ui, symbol, text).clicked() {
            ui.ctx().copy_text(command);
            self.copied = true;
        }
        ui.add_space(6.0);
        ui.strong("Extension file");
        let about = "If the button above doesn't work: in Claude, open Settings > Extensions > \
                     Advanced settings > Install Extension, and pick this file.";
        ui.add(Label::new(about).wrap());
        let save = widgets::button(ui, icon::DOWNLOAD_SIMPLE, "Save extension file...");
        save.clicked().then_some(Outcome::SaveFile)
    }
}

/// How to bring the other connections up to date.
fn behind(ui: &mut Ui, link: &Link, status: Status) {
    let mut all = link.behind();
    let explained = matches!(
        status,
        Status::Elsewhere | Status::Outdated | Status::NeedsRestart
    );
    if all.is_empty() && link.saw_other && !explained {
        all.push(Via::Other);
    }
    let c = colors(ui.ctx());
    for via in all {
        let what = match via {
            Via::Extension => "The extension in Claude is from an older version",
            Via::Code => "Claude Code uses a helper from an older version",
            Via::Desktop | Via::Other => "Claude uses a helper from another version",
        };
        ui.add_space(8.0);
        ui.add(Label::new(RichText::new(what).color(c.danger)).wrap());
        ui.add(Label::new(RichText::new(via.fix()).color(c.muted)).wrap());
    }
}

fn command(helper: &Path) -> String {
    let path = helper.display();
    let option = Via::Code.option().expect("it has one");
    format!("claude mcp add --scope user beadpoint -- \"{path}\" {option}")
}

/// This system, as an extension file names it.
const SYSTEM: &str = if cfg!(windows) {
    "win32"
} else if cfg!(target_os = "macos") {
    "darwin"
} else {
    "linux"
};

/// Everything Claude for desktop needs, in one file it can install.
pub fn extension(helper: &Path) -> Result<Vec<u8>, AnyError> {
    let inside = format!("server/{HELPER}");
    let manifest = json!({
        "manifest_version": "0.3",
        "name": "beadpoint",
        "display_name": "Beadpoint",
        "version": env!("CARGO_PKG_VERSION"),
        "description": "Make and edit cursor packages in Beadpoint",
        "author": { "name": "Beadpoint" },
        "icon": "icon.png",
        "server": {
            "type": "binary",
            "entry_point": inside,
            "mcp_config": { "command": format!("${{__dirname}}/{inside}"), "args": [Via::Extension.option()] },
        },
        "tools_generated": true,
        "compatibility": { "platforms": [SYSTEM] },
    });
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    zip.start_file("manifest.json", options)?;
    zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    zip.start_file("icon.png", options)?;
    zip.write_all(include_bytes!("../../../assets/icon.png"))?;
    zip.start_file(inside, options)?;
    zip.write_all(&std::fs::read(helper)?)?;
    Ok(zip.finish()?.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(settings: Option<&str>) -> (tempfile::TempDir, Link) {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("claude_desktop_config.json");
        if let Some(text) = settings {
            std::fs::write(&file, text).unwrap();
        }
        let mut link = Link::new(tmp.path().into());
        link.settings = Some(file);
        link.helper = Some(r"C:\Some where\beadpoint-mcp.exe".into());
        (tmp, link)
    }
    fn text(link: &Link) -> String {
        std::fs::read_to_string(link.settings.as_ref().unwrap()).unwrap()
    }

    #[test]
    fn connecting_leaves_everything_else_as_it_was() {
        let before = r#"{"z":{"on":true},"mcpServers":{"other":{"command":"x","env":{"K":"v"}}},"a":[1,2.5,"\u00e9"]}"#;
        let (tmp, link) = link(Some(before));
        assert_eq!(link.status(), Status::NotConnected);
        link.connect().unwrap();
        assert_eq!(link.status(), Status::NeedsRestart);
        let all: Value = serde_json::from_str(&text(&link)).unwrap();
        let ours = &all["mcpServers"]["beadpoint"];
        assert_eq!(ours["command"], r"C:\Some where\beadpoint-mcp.exe");
        let backup = tmp.path().join("claude-settings-backup.json");
        assert_eq!(std::fs::read_to_string(backup).unwrap(), before);

        // The helper says when Claude has started it.
        std::fs::write(tmp.path().join(DESKTOP_SEEN), VERSION).unwrap();
        assert_eq!(link.status(), Status::Connected);

        link.disconnect().unwrap();
        assert_eq!(link.status(), Status::NotConnected);
        let after: Value = serde_json::from_str(&text(&link)).unwrap();
        // The same, in the same order.
        assert_eq!(after.to_string(), before.replace("\\u00e9", "\u{e9}"));
    }

    #[test]
    fn a_connection_from_before_the_rename_moves_over() {
        let old = r#"{"mcpServers":{"other":{"command":"x"},"cursor-editor":{"command":"/a/cursor-editor-mcp","args":["--for-desktop"]}}}"#;
        let (tmp, link) = link(Some(old));
        std::fs::write(tmp.path().join("claude-connect"), "").unwrap();
        std::fs::write(tmp.path().join(DESKTOP_SEEN), "").unwrap();
        assert_eq!(link.status(), Status::Lost);
        link.carry_over().unwrap();
        assert_eq!(link.status(), Status::NeedsRestart);
        let all: Value = serde_json::from_str(&text(&link)).unwrap();
        let names: Vec<_> = all[SERVERS].as_object().unwrap().keys().collect();
        assert_eq!(names, ["other", "beadpoint"]);

        // Someone else's by that name, or none at all, stays as it is.
        for other in [
            r#"{"mcpServers":{"cursor-editor":{"command":"npx"}}}"#,
            "{}",
        ] {
            std::fs::write(link.settings.as_ref().unwrap(), other).unwrap();
            link.carry_over().unwrap();
            assert_eq!(text(&link), other);
        }
    }

    #[test]
    fn warns_about_a_helper_that_does_not_match() {
        let (tmp, mut link) = link(None);
        assert_eq!(link.warning(), None);
        link.connect().unwrap();
        assert_eq!(link.warning(), None, "nothing is wrong yet");
        let seen = tmp.path().join(DESKTOP_SEEN);
        std::fs::write(&seen, VERSION).unwrap();
        assert_eq!((link.status(), link.warning()), (Status::Connected, None));

        // Claude has gone on with the one from before an update. The first ones left it empty.
        for old in ["", "0.0.1"] {
            std::fs::write(&seen, old).unwrap();
            assert_eq!(link.status(), Status::NeedsRestart);
            assert!(link.warning().unwrap().contains("Restart"));
        }
        std::fs::write(&seen, VERSION).unwrap();
        link.outdated = true;
        assert_eq!(link.status(), Status::Outdated);
        assert!(link.warning().is_some());
        link.outdated = false;

        // The app was installed, and Claude still starts the one built from source.
        link.helper = Some("/usr/bin/beadpoint-mcp".into());
        assert_eq!(link.status(), Status::Elsewhere);
        assert!(link.warning().is_some());
        link.connect().unwrap();
        assert_eq!(
            (link.status(), link.warning()),
            (Status::NeedsRestart, None)
        );
        assert!(!is_current(&tmp.path().join("missing")));
    }

    #[test]
    fn knows_which_other_connections_are_behind() {
        let (tmp, mut link) = link(None);
        let seen = |via: Via, version: &str| {
            std::fs::write(via.seen_file(tmp.path()), version).unwrap();
        };
        seen(Via::Code, "0.0.1");
        assert!(link.behind().is_empty(), "no update is known of");
        versions::note_app(tmp.path()).unwrap();
        seen(Via::Extension, "0.0.1");
        seen(Via::Code, VERSION);
        seen(Via::Other, "99.0.0");
        assert_eq!(link.behind(), [Via::Extension]);
        assert!(link.warning().is_some());
        // Used last before the update, so it may be right by now.
        let file = std::fs::File::options()
            .write(true)
            .open(Via::Extension.seen_file(tmp.path()))
            .unwrap();
        file.set_modified(std::time::UNIX_EPOCH).unwrap();
        assert_eq!((link.behind(), link.warning()), (vec![], None));
        link.saw_other = true;
        assert!(link.warning().is_some());
    }

    #[test]
    fn notices_when_claude_drops_it() {
        let (_tmp, link) = link(Some("{}"));
        link.connect().unwrap();
        std::fs::write(link.settings.as_ref().unwrap(), "{}").unwrap();
        assert_eq!(link.status(), Status::Lost);
        link.connect().unwrap();
        assert_eq!(link.status(), Status::NeedsRestart);
    }

    #[test]
    fn settings_it_cannot_read_are_left_alone() {
        for odd in ["{ oops", "[1]", r#"{"mcpServers":[]}"#] {
            let (_tmp, link) = link(Some(odd));
            assert!(link.connect().is_err());
            assert_eq!(text(&link), odd);
            assert_eq!(link.status(), Status::NotConnected);
        }
        // None yet, or an empty one, is fine.
        for start in [None, Some(""), Some("\u{feff}{}")] {
            let (_tmp, link) = link(start);
            link.connect().unwrap();
            assert_eq!(link.status(), Status::NeedsRestart);
        }
    }
}
