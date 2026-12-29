//! Keeping the cursors after logging in. Some desktops, such as Hyprland, set the cursors
//! from their own configuration whenever they start. So this program, without a window,
//! starts after them, sets ours, and looks after them until the desktop has settled.
//!
//! It is started by systemd where the session tells that when the desktop is ready, and
//! else through the autostart folder. The user's own configuration is left alone.

use super::{Desktop, remove_if_there, run, write_file};
use crate::{AtLogin, Error, Result};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// The option that starts this program as the helper.
pub const KEEP: &str = "--keep-cursors";
const SERVICE: &str = "systemd/user/beadpoint-cursors.service";
/// What `systemctl --user enable` makes.
const ENABLED: &str = "systemd/user/graphical-session.target.wants/beadpoint-cursors.service";
const AUTOSTART: &str = "autostart/beadpoint-cursors.desktop";
const READY: &str = "graphical-session.target";
/// Desktops that run what is in the autostart folder by themselves.
const AUTOSTARTERS: [&str; 12] = [
    "GNOME",
    "KDE",
    "XFCE",
    "X-Cinnamon",
    "Cinnamon",
    "MATE",
    "LXQt",
    "LXDE",
    "Unity",
    "Budgie",
    "Pantheon",
    "COSMIC",
];

/// In a folder that is emptied when the user logs out: how the helper fared, and that it
/// was only turned on since the last login.
const RAN: &str = "beadpoint-ran";
const NEW: &str = "beadpoint-waiting";
const KEPT: &str = "kept";

const WATCH: Duration = Duration::from_secs(30);
/// How often to put the cursors back before leaving it to the other program.
const TRIES: u32 = 3;

impl Desktop {
    /// Whether the cursors are set again after logging in, and how that went.
    pub fn at_login(&self) -> AtLogin {
        if !self.config.join(SERVICE).exists() && !self.config.join(AUTOSTART).exists() {
            return AtLogin::Off;
        }
        let Some(notes) = self.notes() else {
            return AtLogin::Waiting;
        };
        match std::fs::read_to_string(notes.join(RAN)) {
            Ok(text) if text == KEPT => AtLogin::Kept,
            Ok(text) => AtLogin::Failed(text),
            Err(_) if notes.join(NEW).exists() => AtLogin::Waiting,
            Err(_) => AtLogin::NeverRan,
        }
    }

    pub fn set_at_login(&self, on: bool) -> Result<()> {
        let folder = |file: &str| self.config.join(file);
        if on {
            let program = program()?;
            match self.starter() {
                Some(SERVICE) => {
                    write_file(&folder(SERVICE), &service(&program)?)?;
                    let link = folder(ENABLED);
                    remove_if_there(&link)?;
                    std::fs::create_dir_all(link.parent().expect("it is in a folder"))?;
                    std::os::unix::fs::symlink(folder(SERVICE), link)?;
                }
                Some(_) => write_file(&folder(AUTOSTART), &autostart(&program)?)?,
                None => {
                    return Err(Error::Other(format!(
                        "This desktop has no way to start programs that Beadpoint knows. Add this \
                         to what it runs when it starts: \"{}\" {KEEP}",
                        program.display()
                    )));
                }
            }
        } else {
            for file in [ENABLED, SERVICE, AUTOSTART] {
                remove_if_there(&folder(file))?;
            }
        }
        if let Some(notes) = self.notes() {
            remove_if_there(&notes.join(RAN))?;
            if on {
                write_file(&notes.join(NEW), "")?;
            } else {
                remove_if_there(&notes.join(NEW))?;
            }
        }
        self.reload_services();
        Ok(())
    }

    /// Have the helper start from where this program is now, if it is on.
    pub fn refresh_at_login(&self) -> Result<()> {
        let program = program()?;
        for (file, text) in [
            (SERVICE, service(&program)?),
            (AUTOSTART, autostart(&program)?),
        ] {
            let file = self.config.join(file);
            if std::fs::read_to_string(&file).is_ok_and(|old| old != text) {
                write_file(&file, &text)?;
                self.reload_services();
            }
        }
        Ok(())
    }

    /// Set the applied cursors once more, if something else has changed them.
    pub fn set_now(&self) -> Result<()> {
        if !self.is_applied() {
            return Err(Error::Other(
                "Apply a package first, so there are cursors to set".into(),
            ));
        }
        self.announce(&self.theme_in_use(), self.pixels())
    }

    fn notes(&self) -> Option<PathBuf> {
        if self.live {
            std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
        } else {
            Some(self.home.join("run"))
        }
    }

    /// Which file gets the helper started here, if either does.
    fn starter(&self) -> Option<&'static str> {
        if !self.live {
            return Some(SERVICE);
        }
        let mut ready = Command::new("systemctl");
        ready.args(["--user", "--quiet", "is-active", READY]);
        if ready
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
        {
            return Some(SERVICE);
        }
        let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        desktops
            .split(':')
            .any(|d| AUTOSTARTERS.iter().any(|a| a.eq_ignore_ascii_case(d)))
            .then_some(AUTOSTART)
    }

    /// Best effort: systemd reads the files at the next login anyway.
    fn reload_services(&self) {
        if self.live {
            let _ = run("systemctl", &["--user", "daemon-reload"], None);
        }
    }

    fn note_ran(&self, text: &str) {
        if let Some(notes) = self.notes() {
            let _ = write_file(&notes.join(RAN), text);
        }
    }

    /// Whether the desktop still has what we set. Without GSettings there is no telling.
    fn is_set(&self) -> bool {
        let theme = self.gsettings_get("cursor-theme");
        let size = self.gsettings_get("cursor-size");
        theme.is_none_or(|t| t.trim_matches('\'') == self.theme_in_use())
            && size.is_none_or(|s| s == self.pixels().to_string())
    }

    fn keep(&self) -> Result<()> {
        // Someone who chose other cursors since doesn't want ours.
        if !self.is_applied() {
            return Ok(());
        }
        let changes = Changes::watch();
        // The desktop may need a moment before it listens.
        let mut left = 10;
        while let Err(e) = self.set_now() {
            left -= 1;
            if left == 0 {
                return Err(e);
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        self.note_ran(KEPT);
        let Some(changes) = changes else {
            // Nothing says when they change, so set them again once all has started.
            std::thread::sleep(Duration::from_secs(5));
            return if self.is_applied() {
                self.set_now()
            } else {
                Ok(())
            };
        };
        let end = Instant::now() + WATCH;
        let mut put_back = 0;
        while changes.wait(end) {
            if !self.is_applied() {
                return Ok(());
            }
            if self.is_set() {
                continue;
            }
            if put_back == TRIES {
                return Err(Error::Other(
                    "Another program keeps changing the cursors".into(),
                ));
            }
            put_back += 1;
            self.set_now()?;
        }
        Ok(())
    }
}

/// The helper: sets the cursors, and puts them back if they are changed while the desktop
/// starts. After that it ends, so it never argues with what the user picks later.
pub fn keep_cursors(data_dir: PathBuf) -> Result<()> {
    let desktop = Desktop::new(data_dir);
    let kept = desktop.keep();
    match &kept {
        Ok(()) => desktop.note_ran(KEPT),
        Err(e) => desktop.note_ran(&e.to_string()),
    }
    kept
}

/// Hears when the desktop's cursor setting changes, without having to look all the time.
struct Changes {
    monitor: Child,
    heard: Receiver<()>,
}

impl Changes {
    fn watch() -> Option<Self> {
        let mut monitor = Command::new("gsettings")
            .args(["monitor", "org.gnome.desktop.interface"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let lines = BufReader::new(monitor.stdout.take()?).lines();
        let (tell, heard) = channel();
        std::thread::spawn(move || {
            for line in lines.map_while(|l| l.ok()) {
                if line.starts_with("cursor-") && tell.send(()).is_err() {
                    break;
                }
            }
        });
        Some(Self { monitor, heard })
    }

    /// Wait for a change. Returns false at `end`, or if no more will be heard.
    fn wait(&self, end: Instant) -> bool {
        match self
            .heard
            .recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            Ok(()) => {
                // The theme and the size are changed one after the other.
                std::thread::sleep(Duration::from_millis(300));
                while self.heard.try_recv().is_ok() {}
                true
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => false,
        }
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        let _ = self.monitor.kill();
        let _ = self.monitor.wait();
    }
}

/// Where this program is.
fn program() -> Result<PathBuf> {
    // An AppImage runs from a folder that is gone afterwards.
    if let Some(image) = std::env::var_os("APPIMAGE") {
        return Ok(image.into());
    }
    let program = std::env::current_exe()?;
    // Linux says so when the file was replaced while it runs, as by an update.
    let name = program.to_string_lossy();
    Ok(name
        .strip_suffix(" (deleted)")
        .map_or(program.clone(), PathBuf::from))
}

fn path_text(program: &Path) -> Result<&str> {
    program
        .to_str()
        .filter(|p| !p.contains(char::is_control))
        .ok_or_else(|| Error::Other("Beadpoint is in a folder with an unusual name".into()))
}

/// The program's path in quotes, with a backslash before each of `special`.
fn quoted(program: &Path, special: &[char]) -> Result<String> {
    let path = path_text(program)?;
    let mut out = String::from("\"");
    for c in path.chars() {
        if special.contains(&c) {
            out.push('\\');
        }
        out.push(c);
        // Both formats fill in something else for a single one.
        if c == '%' {
            out.push(c);
        }
    }
    Ok(out + "\"")
}

// Uninstalling the app can't remove these files, as they are in the user's own folder. So
// both name the program as something that has to be there, and do nothing without it.

fn service(program: &Path) -> Result<String> {
    let there = path_text(program)?.replace('%', "%%");
    let program = quoted(program, &['"', '\\'])?.replace('$', "$$");
    Ok(format!(
        "# Written by Beadpoint. Turn it off in its settings.\n\
         [Unit]\n\
         Description=Set the cursors chosen in Beadpoint\n\
         After={READY}\n\
         PartOf={READY}\n\
         ConditionPathExists={there}\n\n\
         [Service]\n\
         ExecStart={program} {KEEP}\n\n\
         [Install]\n\
         WantedBy={READY}\n"
    ))
}

fn autostart(program: &Path) -> Result<String> {
    let there = path_text(program)?.replace('\\', "\\\\");
    // Values in these files have a backslash before every backslash as well.
    let program = quoted(program, &['"', '\\', '$', '`'])?.replace('\\', "\\\\");
    Ok(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Beadpoint cursors\n\
         Comment=Set the cursors chosen in Beadpoint\n\
         TryExec={there}\n\
         Exec={program} {KEEP}\n\
         NoDisplay=true\n"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cursor_core::{Cursor, Package, Role};

    #[test]
    fn is_turned_on_and_off() {
        let tmp = tempfile::tempdir().unwrap();
        let desktop = Desktop::pretend(tmp.path().into(), "login");
        let mut package = Package::named("Test");
        package.cursors.insert(Role::Arrow, Cursor::blank(32));
        assert_eq!(desktop.at_login(), AtLogin::Off);
        assert!(desktop.set_now().is_err(), "nothing is applied");
        desktop.apply(&package).unwrap();
        desktop.set_now().unwrap();

        // Twice, as the files are there already the second time.
        for _ in 0..2 {
            desktop.set_at_login(true).unwrap();
            assert_eq!(desktop.at_login(), AtLogin::Waiting);
        }
        let link = desktop.config.join(ENABLED);
        assert!(std::fs::read_to_string(&link).unwrap().contains(KEEP));

        // Logging out empties the folder with the notes.
        let notes = desktop.notes().unwrap();
        std::fs::remove_dir_all(&notes).unwrap();
        assert_eq!(desktop.at_login(), AtLogin::NeverRan);
        desktop.note_ran("Oh no");
        assert_eq!(desktop.at_login(), AtLogin::Failed("Oh no".into()));
        desktop.note_ran(KEPT);
        assert_eq!(desktop.at_login(), AtLogin::Kept);

        // The program moved. That doesn't change what happened at login.
        let file = desktop.config.join(SERVICE);
        write_file(&file, "ExecStart=\"/old/place\" --keep-cursors\n").unwrap();
        desktop.refresh_at_login().unwrap();
        assert!(
            !std::fs::read_to_string(&file)
                .unwrap()
                .contains("/old/place")
        );
        assert_eq!(desktop.at_login(), AtLogin::Kept);

        desktop.restore().unwrap();
        assert_eq!(desktop.at_login(), AtLogin::Off);
        assert!(!file.exists() && link.symlink_metadata().is_err());
        desktop.refresh_at_login().unwrap();
        assert!(!file.exists(), "it stays off");
    }

    #[test]
    fn odd_paths_are_quoted() {
        let odd = Path::new(r#"/a b/50%/$x"\y"#);
        assert!(
            service(odd)
                .unwrap()
                .contains(r#"ExecStart="/a b/50%%/$$x\"\\y" --keep"#)
        );
        assert!(
            autostart(odd)
                .unwrap()
                .contains(r#"Exec="/a b/50%%/\\$x\\"\\\\y" --keep"#)
        );
        assert!(service(Path::new("/a\nb")).is_err());
        // Without the program, neither runs.
        assert!(
            service(odd)
                .unwrap()
                .contains("\nConditionPathExists=/a b/50%%/$x\"\\y\n")
        );
        assert!(
            autostart(odd)
                .unwrap()
                .contains("\nTryExec=/a b/50%/$x\"\\\\y\n")
        );
    }
}
