//! Applying cursors to the desktop, and putting the old ones back.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::Desktop;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::Desktop;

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

/// How big a pointer size is on a display without scaling.
pub fn pointer_pixels(size: u32) -> u32 {
    16 + 16 * size
}

/// The option that Claude for desktop is told to start its helper with, and the file in
/// [`data_dir`] that the helper then writes, so the app can tell that it worked.
pub const FOR_DESKTOP: &str = "--for-desktop";
pub const DESKTOP_SEEN: &str = "claude-seen";

/// Where the app keeps its packages and the original-cursor backup.
pub fn data_dir() -> std::path::PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("CursorEditor")
}
