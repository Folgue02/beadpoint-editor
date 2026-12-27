//! The cursor package format, native cursor conversion and image operations.
//!
//! Nothing here touches the OS configuration or draws UI, so all of it can be
//! tested without a desktop. Files parsed here are untrusted downloads: every
//! parser is bounds-checked and has explicit size limits.

pub mod activity;
pub mod ani;
pub mod bitmap;
pub mod cur;
pub mod import;
pub mod library;
pub mod model;
pub mod package;
pub mod recolor;
pub mod role;
pub mod windows_pack;
pub mod xcursor;

pub use bitmap::Bitmap;
pub use library::{Iteration, Library, LibraryEntry};
pub use model::{Cursor, CursorSet, Hotspot, MAX_STYLES, Package, Style, Variant};
pub use role::Role;

/// Largest cursor image edge, in pixels.
pub const MAX_SIZE: u32 = 256;
/// Most animation frames in one cursor.
pub const MAX_FRAMES: usize = 512;
/// Most decoded pixel data accepted for one cursor.
pub const MAX_CURSOR_BYTES: usize = 256 * 1024 * 1024;
/// Sizes Windows asks for at common display scales.
pub const STANDARD_SIZES: [u32; 5] = [32, 48, 64, 96, 128];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("This isn't a valid {kind} file: {reason}")]
    Invalid { kind: &'static str, reason: String },
    #[error("Couldn't read the image: {0}")]
    Image(#[from] image::ImageError),
    #[error("Couldn't read the zip file: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("Couldn't read the package manifest: {0}")]
    Json(#[from] serde_json::Error),
    #[error("This package needs a newer version of the app (format {0})")]
    NewerFormat(u32),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn invalid(kind: &'static str, reason: impl Into<String>) -> Error {
    Error::Invalid {
        kind,
        reason: reason.into(),
    }
}
