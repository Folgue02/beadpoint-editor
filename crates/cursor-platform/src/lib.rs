//! Applying cursors to the desktop, and putting the old ones back.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Desktop;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{Desktop, login};

#[cfg(any(target_os = "macos", test))]
mod mac_images;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
pub use macos::Desktop;

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod unsupported;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub use unsupported::Desktop;

pub mod versions;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Core(#[from] cursor_core::Error),
    #[error("Couldn't read the saved original cursors: {0}")]
    Backup(#[from] serde_json::Error),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

pub const MAX_POINTER_SIZE: u32 = 15;

/// Whether the cursors are set again after logging in, for desktops that would forget them.
#[derive(Clone, Debug, PartialEq)]
pub enum AtLogin {
    /// The system remembers them, or is seen to when applying.
    NotNeeded,
    Off,
    /// Turned on since the last login.
    Waiting,
    Kept,
    /// It ran but couldn't keep them, and this is why.
    Failed(String),
    /// It should have run at the last login, but the desktop didn't start it.
    NeverRan,
}

/// How big a pointer size is on a display without scaling.
pub fn pointer_pixels(size: u32) -> u32 {
    16 + 16 * size
}

/// The option that Claude for desktop is told to start its helper with, and the file in
/// [`data_dir`] that the helper then writes its version to, so the app can tell that it worked.
pub const FOR_DESKTOP: &str = "--for-desktop";
pub const DESKTOP_SEEN: &str = "claude-seen";
/// Of the app and the helper, which are released together.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The option that has the helper print [`about`] and end.
pub const ABOUT: &str = "--about";
/// What the app and the helper have to agree on: their version, and where the packages are.
pub fn about() -> String {
    format!("{VERSION}\n{}", data_dir().display())
}

/// Where the app keeps its packages and the original-cursor backup.
pub fn data_dir() -> std::path::PathBuf {
    settled(&dirs::data_local_dir().unwrap_or_else(std::env::temp_dir))
}

/// The folder from before the app was renamed, which an old helper of Claude may still make
/// and use. `None` if it is [`data_dir`].
pub fn old_data_dir() -> Option<std::path::PathBuf> {
    let old = data_dir().with_file_name(OLD_FOLDER);
    (old != data_dir()).then_some(old)
}

const OLD_FOLDER: &str = "CursorEditor";

/// Our folder in `parent`. It is moved there if it still has the name that the app had
/// before, up to version 0.8.2.
fn settled(parent: &std::path::Path) -> std::path::PathBuf {
    let (new, old) = (parent.join("Beadpoint"), parent.join(OLD_FOLDER));
    if new.exists() || !old.exists() {
        return new;
    }
    // Windows uses the applied cursors right from this folder, so there it has to stay.
    if cfg!(windows) {
        return old;
    }
    if std::fs::rename(&old, &new).is_err() {
        // Claude's helper may have moved it at the same moment.
        return if new.exists() { new } else { old };
    }
    // The only note with a full path in it. Without it, the list just marks nothing.
    let note = new.join("applied-package");
    if let Ok(text) = std::fs::read_to_string(&note) {
        let text = text.replacen(&*old.to_string_lossy(), &new.to_string_lossy(), 1);
        let _ = std::fs::write(note, text);
    }
    new
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::settled;

    #[test]
    fn the_folder_moves_to_the_new_name_once() {
        let tmp = tempfile::tempdir().unwrap();
        let (new, old) = (
            tmp.path().join("Beadpoint"),
            tmp.path().join("CursorEditor"),
        );
        assert_eq!(settled(tmp.path()), new);
        assert!(!new.exists(), "looking makes nothing");

        std::fs::create_dir_all(old.join("library")).unwrap();
        std::fs::write(old.join("library/a.cursorpack"), "mine").unwrap();
        let note = format!("{}/library/a.cursorpack\n1", old.display());
        std::fs::write(old.join("applied-package"), note).unwrap();
        assert_eq!(settled(tmp.path()), new);
        assert!(!old.exists());
        let read = |file: &str| std::fs::read_to_string(new.join(file)).unwrap();
        assert_eq!(read("library/a.cursorpack"), "mine");
        let moved = format!("{}/library/a.cursorpack\n1", new.display());
        assert_eq!(read("applied-package"), moved);

        // One that turns up later never replaces what is there.
        std::fs::create_dir_all(old.join("library")).unwrap();
        assert_eq!(settled(tmp.path()), new);
        assert_eq!(read("library/a.cursorpack"), "mine");
    }
}
