//! Linux desktops: the package becomes an Xcursor theme in the user's icon
//! folder, and every place toolkits look for the theme's name is pointed at it.
//!
//! There is no one setting. Wayland and X11 programs read the `default` theme in
//! the icon folders, or the `XCURSOR_THEME` variable; GTK reads GSettings and
//! `settings.ini`; X11 programs also read `Xcursor.theme` resources; KDE has its
//! own file; and Hyprland takes `hyprctl setcursor` now. When it starts it uses
//! the environment lines in its configuration, which is why there is [`login`].

pub mod login;

use crate::{AtLogin, Error, Result};
use cursor_core::{Package, xcursor};
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Our themes are named `Beadpoint-<number>`.
const PREFIX: &str = "Beadpoint-";
/// What came before the number up to version 0.8.2.
const OLD_PREFIX: &str = "CursorEditor-";
const DEFAULT_PIXELS: u32 = 24;
/// Newer versions of Hyprland are set up in Lua, and no longer read the other format.
const HYPR_CONF: &str = "hypr/beadpoint.conf";
const HYPR_LUA: &str = "hypr/beadpoint.lua";
/// Their names up to version 0.8.2. Kept up only if the user's configuration loads them.
const OLD_HYPR_CONF: &str = "hypr/cursor-editor.conf";
const OLD_HYPR_LUA: &str = "hypr/cursor-editor.lua";

/// One key in a settings file.
#[derive(Clone, Serialize, Deserialize)]
struct Key {
    path: PathBuf,
    section: Option<String>,
    key: String,
    /// What goes between the key and its value.
    sep: String,
}

/// Everything changed by an apply, exactly as it was. `None` means absent.
#[derive(Serialize, Deserialize)]
struct Backup {
    /// The theme the desktop had, and its size in pixels.
    theme: String,
    pixels: u32,
    /// Files that are wholly ours, by path.
    files: Vec<(PathBuf, Option<String>)>,
    /// Lines in the user's own settings files.
    lines: Vec<(Key, Option<String>)>,
    /// `gsettings get` of the theme, if GSettings is there.
    gsettings: Option<String>,
    /// Settings files that weren't there before, so they don't stay for a size alone.
    #[serde(default)]
    created: Vec<PathBuf>,
}

pub struct Desktop {
    home: PathBuf,
    /// The user's icon folder, where themes go.
    icons: PathBuf,
    config: PathBuf,
    data_dir: PathBuf,
    /// Tests work on a made-up home and never run desktop commands.
    live: bool,
}

impl Desktop {
    pub fn new(data_dir: PathBuf) -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| data_dir.clone());
        let data = dirs::data_dir().unwrap_or_else(|| home.join(".local/share"));
        let config = dirs::config_dir().unwrap_or_else(|| home.join(".config"));
        Self {
            icons: data.join("icons"),
            home,
            config,
            data_dir,
            live: true,
        }
    }

    /// For tests: works in a made-up home folder under `data_dir` and never
    /// touches the real desktop. `name` must be unique within the test program.
    pub fn pretend(data_dir: PathBuf, name: &str) -> Self {
        let home = data_dir.join(format!("home-{name}"));
        Self {
            icons: home.join(".local/share/icons"),
            config: home.join(".config"),
            home,
            data_dir,
            live: false,
        }
    }

    /// The pointer's size, from 1 (normal) to 15, on the same scale as Windows.
    pub fn pointer_size(&self) -> Option<u32> {
        let pixels = self.pixels();
        Some(((pixels.saturating_sub(32) + 8) / 16 + 1).min(crate::MAX_POINTER_SIZE))
    }

    /// Change the pointer's size, whichever cursors are in use.
    pub fn set_pointer_size(&self, size: u32) -> Result<()> {
        let size = size.clamp(1, crate::MAX_POINTER_SIZE);
        self.point(&self.theme_in_use(), crate::pointer_pixels(size))
    }

    /// The pointer's size in pixels.
    pub fn pixel_size(&self) -> Option<u32> {
        Some(self.pixels())
    }
    /// Change the pointer's size to this many pixels.
    pub fn set_pixel_size(&self, pixels: u32) -> Result<()> {
        self.point(&self.theme_in_use(), pixels)
    }

    pub fn can_restore(&self) -> bool {
        self.backup_path().exists()
    }

    /// Make `package` the desktop's cursors. Roles it lacks fall back to the
    /// desktop's stock cursors, as themes have no way to borrow single cursors.
    pub fn apply(&self, package: &Package) -> Result<()> {
        if package.cursors.is_empty() {
            return Err(Error::Other(
                "This package has no cursors to apply yet".into(),
            ));
        }
        // Keep the first backup while our cursors are active. If the user has since
        // picked another theme, that is the original now.
        if !self.can_restore() || !self.is_applied() {
            self.save_backup()?;
        }
        let backup = self.load_backup()?;
        // A new folder each time, so that programs notice the change of theme.
        let dir = (1..)
            .map(|i| self.icons.join(format!("{PREFIX}{i}")))
            .find(|p| !p.exists())
            .unwrap();
        let theme = dir.file_name().unwrap().to_string_lossy().into_owned();
        xcursor::write_theme(package, &dir)?;
        if let Err(e) = self.point(&theme, self.pixels()) {
            // Don't leave a half-applied set behind.
            let _ = self.put_back(&backup);
            let _ = std::fs::remove_dir_all(&dir);
            return Err(e);
        }
        self.remove_themes_except(Some(&dir));
        Ok(())
    }

    /// Put back exactly what was there before the first apply.
    pub fn restore(&self) -> Result<()> {
        self.put_back(&self.load_backup()?)?;
        std::fs::remove_file(self.backup_path())?;
        self.remove_themes_except(None);
        if self.at_login() != AtLogin::Off {
            self.set_at_login(false)?;
        }
        Ok(())
    }

    /// Whether the desktop is using cursors this app applied.
    pub fn is_applied(&self) -> bool {
        is_ours(&self.theme_in_use())
    }

    /// The cursors in use now, as an editable package.
    pub fn current(&self) -> Result<Package> {
        self.read_theme(&self.theme_in_use(), "My current cursors")
    }

    /// The user's own cursors, whether or not a package is applied over them.
    pub fn originals(&self) -> Result<Package> {
        if !self.can_restore() || !self.is_applied() {
            return self.current();
        }
        self.read_theme(&self.load_backup()?.theme, "My original cursors")
    }

    /// Something the user should know after applying, if anything.
    pub fn note(&self) -> Option<String> {
        if !self.live || std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
            return None;
        }
        let lua = self.config.join("hypr/hyprland.lua").exists();
        let files = if lua {
            [HYPR_LUA, OLD_HYPR_LUA]
        } else {
            [HYPR_CONF, OLD_HYPR_CONF]
        };
        let loaded = files.iter().any(|f| self.hyprland_loads(f));
        (!loaded && self.at_login() == AtLogin::Off)
            .then(|| "Hyprland may change it back when you log in. Settings can keep it".into())
    }

    /// Whether the user's Hyprland configuration mentions our file.
    fn hyprland_loads(&self, ours: &str) -> bool {
        let ours = Path::new(ours);
        let name = ours.file_name().unwrap_or_default().to_string_lossy();
        let files = std::fs::read_dir(self.config.join("hypr"));
        files.into_iter().flatten().flatten().any(|e| {
            e.path().extension() == ours.extension()
                && !e.path().ends_with(ours)
                && std::fs::read_to_string(e.path()).is_ok_and(|t| t.contains(&*name))
        })
    }

    fn read_theme(&self, theme: &str, label: &str) -> Result<Package> {
        let roots = if self.live {
            xcursor::search_roots(&self.home, self.icons.parent().unwrap_or(&self.home))
        } else {
            vec![self.icons.clone(), self.home.join(".icons")]
        };
        Ok(xcursor::read_theme(theme, &roots, label)?)
    }

    /// The theme's name as the desktop sees it.
    fn theme_in_use(&self) -> String {
        let from_default = |dir: &Path| {
            std::fs::read_to_string(dir.join("default/index.theme"))
                .ok()
                .and_then(|t| xcursor::theme_value(&t, "Inherits"))
                .map(|v| v.split(',').next().unwrap_or("").trim().to_owned())
                .filter(|v| !v.is_empty() && v != "default")
        };
        from_default(&self.icons)
            .or_else(|| from_default(&self.home.join(".icons")))
            .or_else(|| {
                self.live
                    .then(|| std::env::var("XCURSOR_THEME").ok())
                    .flatten()
                    .filter(|v| !v.is_empty())
            })
            .or_else(|| self.gsettings_get("cursor-theme"))
            .unwrap_or_else(|| "Adwaita".into())
    }

    /// The pointer's size in pixels, as the desktop sees it.
    fn pixels(&self) -> u32 {
        let from_file = line_of(&self.size_keys()[0])
            .ok()
            .flatten()
            .and_then(|l| l.split_once('=').map(|(_, v)| v.trim().parse().ok()))
            .flatten();
        from_file
            .or_else(|| {
                self.live
                    .then(|| std::env::var("XCURSOR_SIZE").ok()?.parse().ok())
                    .flatten()
            })
            .or_else(|| self.gsettings_get("cursor-size")?.parse().ok())
            .filter(|p| *p > 0)
            .unwrap_or(DEFAULT_PIXELS)
    }

    fn key(&self, path: &str, section: &str, key: &str, sep: &str) -> Key {
        Key {
            path: self.config.join(path),
            section: Some(section.into()).filter(|s: &String| !s.is_empty()),
            key: key.into(),
            sep: sep.into(),
        }
    }

    /// Where the theme's name is written, in the user's own settings files.
    fn theme_keys(&self) -> Vec<Key> {
        let mut keys = vec![
            self.key(
                "gtk-3.0/settings.ini",
                "Settings",
                "gtk-cursor-theme-name",
                "=",
            ),
            self.key(
                "gtk-4.0/settings.ini",
                "Settings",
                "gtk-cursor-theme-name",
                "=",
            ),
            Key {
                path: self.home.join(".Xresources"),
                section: None,
                key: "Xcursor.theme".into(),
                sep: ": ".into(),
            },
        ];
        if self.config.join("kcminputrc").exists() {
            keys.push(self.key("kcminputrc", "Mouse", "cursorTheme", "="));
        }
        keys
    }
    fn size_keys(&self) -> Vec<Key> {
        let mut keys = vec![
            self.key(
                "gtk-3.0/settings.ini",
                "Settings",
                "gtk-cursor-theme-size",
                "=",
            ),
            self.key(
                "gtk-4.0/settings.ini",
                "Settings",
                "gtk-cursor-theme-size",
                "=",
            ),
            Key {
                path: self.home.join(".Xresources"),
                section: None,
                key: "Xcursor.size".into(),
                sep: ": ".into(),
            },
        ];
        if self.config.join("kcminputrc").exists() {
            keys.push(self.key("kcminputrc", "Mouse", "cursorSize", "="));
        }
        keys
    }
    /// Files that are entirely ours once a package is applied.
    fn own_files(&self) -> Vec<PathBuf> {
        let mut files = vec![
            self.icons.join("default/index.theme"),
            self.config.join(HYPR_CONF),
            self.config.join(HYPR_LUA),
        ];
        if self.home.join(".icons").is_dir() {
            files.push(self.home.join(".icons/default/index.theme"));
        }
        files
    }

    /// Point everything at `theme`, at `pixels` size.
    fn point(&self, theme: &str, pixels: u32) -> Result<()> {
        let default =
            format!("[Icon Theme]\nName=Default\nComment=Default Cursor Theme\nInherits={theme}\n");
        let hypr = format!(
            "# Written by Beadpoint. Source this at the end of hyprland.conf.\n\
             env = XCURSOR_THEME,{theme}\nenv = XCURSOR_SIZE,{pixels}\n\
             env = HYPRCURSOR_THEME,{theme}\nenv = HYPRCURSOR_SIZE,{pixels}\n"
        );
        let lua = format!(
            "-- Written by Beadpoint. Load this at the end of hyprland.lua.\n\
             hl.env(\"XCURSOR_THEME\", \"{theme}\")\nhl.env(\"XCURSOR_SIZE\", \"{pixels}\")\n\
             hl.env(\"HYPRCURSOR_THEME\", \"{theme}\")\nhl.env(\"HYPRCURSOR_SIZE\", \"{pixels}\")\n"
        );
        for path in self.own_files() {
            let text = if path.ends_with(HYPR_CONF) {
                &hypr
            } else if path.ends_with(HYPR_LUA) {
                &lua
            } else {
                &default
            };
            write_file(&path, text)?;
        }
        for (old, text) in [(OLD_HYPR_CONF, &hypr), (OLD_HYPR_LUA, &lua)] {
            let path = self.config.join(old);
            if self.hyprland_loads(old) {
                write_file(&path, text)?;
            } else {
                remove_if_there(&path)?;
            }
        }
        for key in self.theme_keys() {
            set_line(&key, Some(theme))?;
        }
        for key in self.size_keys() {
            set_line(&key, Some(&pixels.to_string()))?;
        }
        self.announce(theme, pixels)
    }

    /// Tell what is running, without writing to any file.
    fn announce(&self, theme: &str, pixels: u32) -> Result<()> {
        self.gsettings_set("cursor-theme", &format!("'{theme}'"));
        self.gsettings_set("cursor-size", &pixels.to_string());
        self.tell_desktop(theme, pixels)
    }

    fn put_back(&self, backup: &Backup) -> Result<()> {
        for (path, text) in &backup.files {
            match text {
                Some(text) => write_file(path, text)?,
                None => remove_if_there(path)?,
            }
        }
        // Older backups don't list all of these.
        for name in [HYPR_LUA, HYPR_CONF, OLD_HYPR_LUA, OLD_HYPR_CONF] {
            let file = self.config.join(name);
            if !backup.files.iter().any(|(path, _)| *path == file) {
                remove_if_there(&file)?;
            }
        }
        // Hyprland complains about sourcing a file that is gone.
        for name in [HYPR_CONF, OLD_HYPR_CONF] {
            if self.hyprland_loads(name) {
                write_file(&self.config.join(name), "# Beadpoint isn't in use.\n")?;
            }
        }
        for (key, old) in &backup.lines {
            put_line(key, old.as_deref())?;
        }
        for path in &backup.created {
            for key in self.size_keys().iter().filter(|k| k.path == *path) {
                set_line(key, None)?;
            }
            let left = std::fs::read_to_string(path).unwrap_or_default();
            if left
                .lines()
                .all(|l| l.trim().is_empty() || l.trim().starts_with('['))
            {
                remove_if_there(path)?;
            }
        }
        if let Some(value) = &backup.gsettings {
            self.gsettings_set("cursor-theme", value);
        }
        self.tell_desktop(&backup.theme, backup.pixels)
    }

    /// Make the change now, where a running desktop can.
    fn tell_desktop(&self, theme: &str, pixels: u32) -> Result<()> {
        if !self.live {
            return Ok(());
        }
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            run("hyprctl", &["setcursor", theme, &pixels.to_string()], None)?;
        }
        if std::env::var_os("SWAYSOCK").is_some() {
            let size = pixels.to_string();
            let _ = run(
                "swaymsg",
                &["seat", "*", "xcursor_theme", theme, &size],
                None,
            );
        }
        self.tell_new_programs(theme, pixels);
        if std::env::var_os("DISPLAY").is_some() {
            let resources = format!("Xcursor.theme: {theme}\nXcursor.size: {pixels}\n");
            run("xrdb", &["-merge", "-"], Some(&resources))?;
        }
        Ok(())
    }

    /// Change the variables that programs are started with from now on. Best effort, as it
    /// only matters to those that draw the pointer themselves.
    fn tell_new_programs(&self, theme: &str, pixels: u32) {
        let pixels = pixels.to_string();
        let variables = [
            ("XCURSOR_THEME", theme),
            ("XCURSOR_SIZE", &*pixels),
            ("HYPRCURSOR_THEME", theme),
            ("HYPRCURSOR_SIZE", &*pixels),
        ];
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            if self.config.join("hypr/hyprland.lua").exists() {
                let lines = variables.map(|(name, value)| format!("hl.env({name:?}, {value:?})"));
                let _ = run("hyprctl", &["eval", &lines.join(" ")], None);
            } else {
                for (name, value) in variables {
                    let line = format!("{name},{value}");
                    let _ = run("hyprctl", &["keyword", "env", &line], None);
                }
            }
        }
        // systemd starts programs too. Only what it has already is changed: anything added
        // would stay when the user picks other cursors elsewhere.
        let known = Command::new("systemctl")
            .args(["--user", "show-environment"])
            .stderr(Stdio::null())
            .output();
        let known = known.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        let known = known.unwrap_or_default();
        let has = |name: &str| known.lines().any(|l| l.split('=').next() == Some(name));
        let lines: Vec<String> = variables
            .iter()
            .filter(|(name, _)| has(name))
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        if !lines.is_empty() {
            let mut arguments = vec!["--user", "set-environment"];
            arguments.extend(lines.iter().map(String::as_str));
            let _ = run("systemctl", &arguments, None);
        }
    }

    fn gsettings_get(&self, key: &str) -> Option<String> {
        if !self.live {
            return None;
        }
        let out = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", key])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let value = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        out.status.success().then_some(value)
    }
    /// Best effort: GSettings may not be installed, or have no desktop schema.
    fn gsettings_set(&self, key: &str, value: &str) {
        if self.live {
            let _ = run(
                "gsettings",
                &["set", "org.gnome.desktop.interface", key, value],
                None,
            );
        }
    }

    fn backup_path(&self) -> PathBuf {
        self.data_dir.join("original-cursors.json")
    }

    fn save_backup(&self) -> Result<()> {
        let files = self
            .own_files()
            .into_iter()
            .map(|p| {
                let text = match std::fs::read_to_string(&p) {
                    Ok(t) => Some(t),
                    Err(e) if e.kind() == ErrorKind::NotFound => None,
                    Err(e) => return Err(e.into()),
                };
                Ok((p, text))
            })
            .collect::<Result<Vec<_>>>()?;
        let lines = self
            .theme_keys()
            .into_iter()
            .map(|k| Ok((k.clone(), line_of(&k)?)))
            .collect::<Result<Vec<_>>>()?;
        let created = self
            .theme_keys()
            .iter()
            .map(|k| k.path.clone())
            .filter(|p| !p.exists())
            .collect();
        let backup = Backup {
            created,
            theme: self.theme_in_use(),
            pixels: self.pixels(),
            files,
            lines,
            gsettings: self.gsettings_get("cursor-theme"),
        };
        std::fs::create_dir_all(&self.data_dir)?;
        let temp = self.backup_path().with_extension("tmp");
        std::fs::write(&temp, serde_json::to_vec_pretty(&backup)?)?;
        Ok(std::fs::rename(temp, self.backup_path())?)
    }

    fn load_backup(&self) -> Result<Backup> {
        Ok(serde_json::from_slice(&std::fs::read(self.backup_path())?)?)
    }

    fn remove_themes_except(&self, keep: Option<&Path>) {
        let Ok(items) = std::fs::read_dir(&self.icons) else {
            return;
        };
        for path in items.flatten().map(|i| i.path()) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if is_ours(&name) && Some(path.as_path()) != keep {
                // Best effort: a leftover theme is harmless.
                let _ = std::fs::remove_dir_all(path);
            }
        }
    }
}

fn is_ours(theme: &str) -> bool {
    theme.starts_with(PREFIX) || theme.starts_with(OLD_PREFIX)
}

fn run(program: &str, args: &[&str], stdin: Option<&str>) -> Result<()> {
    use std::io::Write;
    let mut child = match Command::new(program)
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        // Not installed: nothing to tell.
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    if let Some(text) = stdin {
        // The program may have quit before reading everything.
        let _ = child.stdin.take().unwrap().write_all(text.as_bytes());
    }
    let out = child.wait_with_output()?;
    if out.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    Err(Error::Other(format!(
        "{program} didn't accept the change: {why}"
    )))
}

fn write_file(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(std::fs::write(path, text)?)
}

fn remove_if_there(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

fn is_key(line: &str, key: &str) -> bool {
    line.trim_start()
        .strip_prefix(key)
        .is_some_and(|rest| rest.trim_start().starts_with(['=', ':']))
}

/// The lines of a settings file, and where its section's keys are.
fn locate(lines: &[String], section: Option<&str>) -> Option<(usize, usize)> {
    let Some(section) = section else {
        return Some((0, lines.len()));
    };
    let header = format!("[{section}]");
    let start = lines.iter().position(|l| l.trim() == header)? + 1;
    let end = lines[start..]
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .map_or(lines.len(), |i| start + i);
    Some((start, end))
}

fn read_lines(path: &Path) -> Result<Option<Vec<String>>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text.lines().map(String::from).collect())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// The line setting `key`, if there is one.
fn line_of(key: &Key) -> Result<Option<String>> {
    let Some(lines) = read_lines(&key.path)? else {
        return Ok(None);
    };
    let Some((start, end)) = locate(&lines, key.section.as_deref()) else {
        return Ok(None);
    };
    Ok(lines[start..end]
        .iter()
        .find(|l| is_key(l, &key.key))
        .cloned())
}

fn set_line(key: &Key, value: Option<&str>) -> Result<()> {
    put_line(
        key,
        value
            .map(|v| format!("{}{}{v}", key.key, key.sep))
            .as_deref(),
    )
}

/// Replace, add or remove the line setting `key`. A missing file is only
/// created to add a line.
fn put_line(key: &Key, line: Option<&str>) -> Result<()> {
    let mut lines = match read_lines(&key.path)? {
        Some(lines) => lines,
        None if line.is_none() => return Ok(()),
        None => Vec::new(),
    };
    let (start, end) = match locate(&lines, key.section.as_deref()) {
        Some(range) => range,
        None if line.is_none() => return Ok(()),
        None => {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(format!("[{}]", key.section.as_deref().unwrap()));
            (lines.len(), lines.len())
        }
    };
    let at = lines[start..end]
        .iter()
        .position(|l| is_key(l, &key.key))
        .map(|i| start + i);
    match (at, line) {
        (Some(i), Some(l)) => lines[i] = l.to_owned(),
        (Some(i), None) => _ = lines.remove(i),
        (None, Some(l)) => lines.insert(end, l.to_owned()),
        (None, None) => {}
    }
    write_file(&key.path, &(lines.join("\n") + "\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cursor_core::{Cursor, Role};

    /// A desktop in a made-up home; the real one is never touched.
    struct Scratch {
        desktop: Desktop,
        _tmp: tempfile::TempDir,
    }
    impl Scratch {
        fn new(name: &str) -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let desktop = Desktop::pretend(tmp.path().into(), name);
            Self { desktop, _tmp: tmp }
        }
        fn gtk3(&self) -> PathBuf {
            self.desktop.config.join("gtk-3.0/settings.ini")
        }
        fn read(&self, path: &Path) -> Option<String> {
            std::fs::read_to_string(path).ok()
        }
        fn state(&self) -> Vec<Option<String>> {
            let mut files = self.desktop.own_files();
            files.push(self.gtk3());
            files.push(self.desktop.home.join(".Xresources"));
            files.iter().map(|p| self.read(p)).collect()
        }
        /// A theme of the user's own, as the originals.
        fn install(&self, name: &str) {
            let mut p = Package::named(name);
            p.cursors.insert(Role::Arrow, Cursor::blank(24));
            p.cursors.insert(Role::Link, Cursor::blank(24));
            xcursor::write_theme(&p, &self.desktop.icons.join(name)).unwrap();
            write_file(
                &self.desktop.icons.join("default/index.theme"),
                &format!("[Icon Theme]\nInherits={name}\n"),
            )
            .unwrap();
        }
    }

    fn arrow_only() -> Package {
        let mut p = Package::named("Test");
        p.cursors.insert(Role::Arrow, Cursor::blank(32));
        p
    }

    #[test]
    fn apply_then_restore_is_exact() {
        let s = Scratch::new("exact");
        s.install("Mine");
        write_file(
            &s.gtk3(),
            "[Settings]\ngtk-theme-name=Adwaita\ngtk-cursor-theme-name=Mine\n\n[Other]\nx=1\n",
        )
        .unwrap();
        let before = s.state();

        s.desktop.apply(&arrow_only()).unwrap();
        let theme = s.desktop.theme_in_use();
        assert!(theme.starts_with(PREFIX));
        assert!(
            s.desktop
                .icons
                .join(&theme)
                .join("cursors/left_ptr")
                .exists()
        );
        let gtk = s.read(&s.gtk3()).unwrap();
        assert!(gtk.contains(&format!("gtk-cursor-theme-name={theme}\n")));
        assert!(gtk.contains("gtk-theme-name=Adwaita") && gtk.ends_with("[Other]\nx=1\n"));
        let x = s.read(&s.desktop.home.join(".Xresources")).unwrap();
        assert_eq!(x, format!("Xcursor.theme: {theme}\nXcursor.size: 24\n"));
        assert!(s.desktop.config.join("gtk-4.0/settings.ini").exists());
        assert!(
            s.read(&s.desktop.config.join(HYPR_CONF))
                .unwrap()
                .contains(&theme)
        );
        assert_eq!(s.desktop.current().unwrap().cursors.len(), 1);

        // A second apply must not mistake our cursors for the originals.
        s.desktop.apply(&arrow_only()).unwrap();
        s.desktop.restore().unwrap();
        // The size stays, as on Windows; it isn't part of the backup.
        let without_size = |text: Option<String>| {
            text.map(|t| {
                t.lines()
                    .filter(|l| !l.contains("cursor-theme-size") && !l.contains("Xcursor.size"))
                    .map(|l| format!("{l}\n"))
                    .collect::<String>()
            })
        };
        let after: Vec<_> = s.state().into_iter().map(without_size).collect();
        assert_eq!(after, before);
        // Files made only for us are gone again.
        assert!(!s.desktop.home.join(".Xresources").exists());
        assert!(!s.desktop.config.join("gtk-4.0/settings.ini").exists());
        assert!(!s.desktop.can_restore());
        assert!(!s.desktop.icons.join(theme).exists());
        assert_eq!(s.desktop.current().unwrap().cursors.len(), 2);
    }

    #[test]
    fn pointer_size_maps_pixels_to_the_slider() {
        let s = Scratch::new("size");
        assert_eq!(s.desktop.pointer_size(), Some(1));
        for (size, pixels) in [(3, 64), (15, 256), (99, 256), (0, 32)] {
            s.desktop.set_pointer_size(size).unwrap();
            assert_eq!(s.desktop.pixels(), pixels);
            assert_eq!(s.desktop.pointer_size(), Some(size.clamp(1, 15)));
        }
        for (pixels, size) in [(50, 2), (16, 1), (24, 1), (900, 15)] {
            set_line(&s.desktop.size_keys()[0], Some(&pixels.to_string())).unwrap();
            assert_eq!(s.desktop.pointer_size(), Some(size));
        }
        assert!(!s.desktop.is_applied());
    }

    #[test]
    fn originals_stay_readable_while_applied() {
        let s = Scratch::new("originals");
        s.install("Mine");
        let before = s.desktop.originals().unwrap();
        assert!(!s.desktop.is_applied());
        s.desktop.apply(&arrow_only()).unwrap();
        assert!(s.desktop.is_applied());
        assert_eq!(s.desktop.originals().unwrap().cursors, before.cursors);
        assert_eq!(s.desktop.current().unwrap().cursors.len(), 1);
        s.desktop.restore().unwrap();
        assert!(!s.desktop.is_applied());
    }

    #[test]
    fn switching_packages_does_not_leak_roles() {
        let s = Scratch::new("switch");
        let mut both = arrow_only();
        both.cursors.insert(Role::Link, Cursor::blank(32));
        s.desktop.apply(&both).unwrap();
        s.desktop.apply(&arrow_only()).unwrap();
        assert_eq!(s.desktop.current().unwrap().cursors.len(), 1);
        let themes = std::fs::read_dir(&s.desktop.icons)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with(PREFIX))
            .count();
        assert_eq!(themes, 1);
    }

    #[test]
    fn cursors_chosen_elsewhere_become_the_originals() {
        let s = Scratch::new("elsewhere");
        s.install("First");
        s.desktop.apply(&arrow_only()).unwrap();
        s.install("Second");
        s.desktop.apply(&arrow_only()).unwrap();
        s.desktop.restore().unwrap();
        assert_eq!(s.desktop.theme_in_use(), "Second");
    }

    #[test]
    fn hyprland_files_are_noticed_once_loaded() {
        let s = Scratch::new("hypr");
        s.desktop.apply(&arrow_only()).unwrap();
        let theme = s.desktop.theme_in_use();
        let ours = s.desktop.config.join(HYPR_LUA);
        let wanted = format!("hl.env(\"XCURSOR_THEME\", \"{theme}\")");
        assert!(s.read(&ours).unwrap().contains(&wanted));
        // Our own file doesn't count.
        assert!(!s.desktop.hyprland_loads(HYPR_LUA));
        let main = s.desktop.config.join("hypr/hyprland.lua");
        write_file(&main, "pcall(dofile, \"x/beadpoint.lua\")\n").unwrap();
        assert!(s.desktop.hyprland_loads(HYPR_LUA) && !s.desktop.hyprland_loads(HYPR_CONF));
        s.desktop.restore().unwrap();
        assert!(!ours.exists() && main.exists());
    }

    #[test]
    fn what_was_applied_under_the_old_name_is_still_ours() {
        let s = Scratch::new("renamed");
        s.install("Mine");
        s.desktop.apply(&arrow_only()).unwrap();
        // As version 0.8.2 would have left it.
        let now = s.desktop.theme_in_use();
        let icons = &s.desktop.icons;
        std::fs::rename(icons.join(&now), icons.join("CursorEditor-4")).unwrap();
        s.desktop.point("CursorEditor-4", 24).unwrap();
        let old = s.desktop.config.join(OLD_HYPR_LUA);
        write_file(&old, "old").unwrap();
        assert!(s.desktop.is_applied());

        s.desktop.apply(&arrow_only()).unwrap();
        assert!(s.desktop.theme_in_use().starts_with(PREFIX));
        assert!(!s.desktop.icons.join("CursorEditor-4").exists() && !old.exists());
        // One that the user's configuration loads keeps working.
        let main = s.desktop.config.join("hypr/hyprland.lua");
        write_file(&main, "pcall(dofile, \"x/cursor-editor.lua\")\n").unwrap();
        s.desktop.apply(&arrow_only()).unwrap();
        assert!(s.read(&old).unwrap().contains(PREFIX));

        s.desktop.restore().unwrap();
        assert_eq!(s.desktop.theme_in_use(), "Mine");
        assert!(!old.exists() && !s.desktop.config.join(HYPR_LUA).exists());
    }

    #[test]
    fn settings_lines_are_edited_in_place() {
        let tmp = tempfile::tempdir().unwrap();
        let key = Key {
            path: tmp.path().join("new/settings.ini"),
            section: Some("Settings".into()),
            key: "k".into(),
            sep: "=".into(),
        };
        // Nothing to remove, so nothing is made.
        set_line(&key, None).unwrap();
        assert!(!key.path.exists());
        set_line(&key, Some("1")).unwrap();
        assert_eq!(
            std::fs::read_to_string(&key.path).unwrap(),
            "[Settings]\nk=1\n"
        );
        write_file(&key.path, "[A]\nk = 0\n[Settings]\n  k = old\n[B]\n").unwrap();
        set_line(&key, Some("2")).unwrap();
        assert_eq!(line_of(&key).unwrap().as_deref(), Some("k=2"));
        assert_eq!(
            std::fs::read_to_string(&key.path).unwrap(),
            "[A]\nk = 0\n[Settings]\nk=2\n[B]\n"
        );
        set_line(&key, None).unwrap();
        assert_eq!(
            std::fs::read_to_string(&key.path).unwrap(),
            "[A]\nk = 0\n[Settings]\n[B]\n"
        );
        assert!(!is_key("key=1", "k") && is_key("k :1", "k"));
    }
}
