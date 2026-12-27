//! Images from other programs. The toolkit's own clipboard only reads text.

use cursor_core::{bitmap::Patch, import};

/// The image on the system clipboard, or the first one among copied files.
/// This waits for the program that it was copied from.
pub fn image() -> Option<Patch> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    if let Ok(i) = clipboard.get_image() {
        return Patch::from_rgba(i.width as u32, i.height as u32, i.bytes.into_owned());
    }
    let files = clipboard.get().file_list().ok()?;
    files.iter().find_map(|f| import::patch_from_file(f).ok())
}
