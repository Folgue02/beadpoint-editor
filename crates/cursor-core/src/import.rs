//! Turning files people already have into cursors and packages.

use crate::bitmap::{Patch, decode_limited};
use crate::model::{Cursor, Hotspot, Package, Variant};
use crate::package::read_entry;
use crate::{Bitmap, Error, MAX_FRAMES, Result, Role, STANDARD_SIZES, ani, cur, package, xcursor};
use image::{AnimationDecoder, ImageDecoder, ImageFormat, Limits, codecs::gif::GifDecoder};
use std::collections::BTreeMap;
use std::io::Cursor as IoCursor;
use std::path::Path;
use std::sync::Arc;
use zip::ZipArchive;

const MAX_IMAGE_EDGE: u32 = 4096;
const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;

/// Extensions [`cursor_from_bytes`] is meant for.
pub const CURSOR_EXTENSIONS: [&str; 9] = [
    "cur", "ani", "ico", "png", "gif", "bmp", "jpg", "jpeg", "webp",
];

pub const PICTURE_EXTENSIONS: [&str; 9] = [
    "png", "jpg", "jpeg", "webp", "gif", "bmp", "ico", "cur", "ani",
];

/// A picture for a package: centred on a see-through square, shrunk if it is large.
pub fn picture_from_file(path: &Path) -> Result<Bitmap> {
    let bytes = read_file(path)?;
    let known = image::guess_format(&bytes).ok();
    let Some(format) = known.filter(|f| *f != image::ImageFormat::Ico) else {
        let cursor = cursor_from_bytes(&bytes)?;
        let largest = cursor.best_size(u32::MAX);
        let frame = cursor.frame(largest, 0).expect("a cursor has a frame");
        return Ok((**frame).clone());
    };
    let img = decode_limited(&bytes, format, MAX_IMAGE_EDGE)?;
    let edge = img.width().max(img.height());
    let mut square = image::RgbaImage::new(edge, edge);
    let middle = |v: u32| i64::from((edge - v) / 2);
    image::imageops::replace(&mut square, &img, middle(img.width()), middle(img.height()));
    Bitmap::from_image_fitted(&square)
}

/// An image to put on top of a drawing, in its own proportions.
pub fn patch_from_file(path: &Path) -> Result<Patch> {
    let bytes = read_file(path)?;
    let known = image::guess_format(&bytes).ok();
    match known.filter(|f| *f != image::ImageFormat::Ico) {
        Some(format) => Ok(Patch::from_image(&decode_limited(
            &bytes,
            format,
            MAX_IMAGE_EDGE,
        )?)),
        None => {
            let picture = picture_from_file(path)?;
            let size = picture.size() as i32;
            Ok(picture.copy_rect(0, 0, size, size))
        }
    }
}

fn read_file(path: &Path) -> Result<Vec<u8>> {
    if std::fs::metadata(path)?.len() > MAX_FILE_BYTES {
        return Err(Error::Other("That file is too large to be a cursor".into()));
    }
    Ok(std::fs::read(path)?)
}

/// Read one cursor from a `.cur`, `.ani`, `.ico` or ordinary image file.
pub fn cursor_from_file(path: &Path) -> Result<Cursor> {
    cursor_from_bytes(&read_file(path)?)
}

pub fn cursor_from_bytes(bytes: &[u8]) -> Result<Cursor> {
    if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"ACON") {
        return ani::decode(bytes);
    }
    if bytes.starts_with(&[0, 0, 1, 0]) || bytes.starts_with(&[0, 0, 2, 0]) {
        return cur::decode(bytes);
    }
    if xcursor::is_xcursor(bytes) {
        return xcursor::decode(bytes);
    }
    let format = image::guess_format(bytes)?;
    let (durations, frames) = if format == ImageFormat::Gif {
        decode_gif(bytes)?
    } else {
        let img = decode_limited(bytes, format, MAX_IMAGE_EDGE)?;
        (vec![100], vec![Arc::new(Bitmap::from_image_fitted(&img)?)])
    };
    let size = frames[0].size();
    let variant = Variant {
        hotspot: Hotspot::default(),
        frames,
    };
    let mut cursor = Cursor::new(durations, BTreeMap::from([(size, variant)]))?;
    // Big pictures also need versions at real cursor sizes.
    for s in STANDARD_SIZES.into_iter().filter(|s| *s < size) {
        cursor.add_size(s);
    }
    Ok(cursor)
}

fn decode_gif(bytes: &[u8]) -> Result<(Vec<u32>, Vec<Arc<Bitmap>>)> {
    let mut decoder = GifDecoder::new(IoCursor::new(bytes))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_EDGE);
    limits.max_image_height = Some(MAX_IMAGE_EDGE);
    decoder.set_limits(limits)?;
    let (mut durations, mut frames) = (Vec::new(), Vec::new());
    for frame in decoder.into_frames().take(MAX_FRAMES) {
        let frame = frame?;
        let (num, den) = frame.delay().numer_denom_ms();
        let ms = num / den.max(1);
        // Browsers treat very short GIF delays as 100 ms, so authors rely on it.
        durations.push(if ms < 20 { 100 } else { ms });
        frames.push(Arc::new(Bitmap::from_image_fitted(frame.buffer())?));
    }
    if frames.is_empty() {
        return Err(Error::Other("That GIF has no frames".into()));
    }
    Ok((durations, frames))
}

/// Read a `.cursorpack`, a zip or folder of Windows cursors, or a Linux cursor theme.
pub fn package_from_path(path: &Path) -> Result<Package> {
    let fallback = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut files = Vec::new();
    if path.is_dir() && path.join("cursors").is_dir() {
        return xcursor::read_theme_dir(path);
    }
    if path.is_dir() {
        for entry in std::fs::read_dir(path)? {
            let path = entry?.path();
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if path.is_file() && wanted(&name) {
                files.push((name, read_file(&path)?));
            }
        }
        // read_dir order varies; sort so the same folder always imports the same way.
        files.sort();
    } else {
        let bytes = read_file(path)?;
        let mut zip = ZipArchive::new(IoCursor::new(&bytes))?;
        if zip.index_for_name("manifest.json").is_some() {
            return package::decode(&bytes);
        }
        let mut names: Vec<String> = zip
            .file_names()
            .flatten()
            .filter(|n| wanted(n))
            .map(|n| n.into_owned())
            .collect();
        names.sort();
        for full in names.into_iter().take(256) {
            let data = read_entry(&mut zip, &full)?;
            files.push((base_name(&full).to_owned(), data));
        }
    }
    package_from_files(fallback, &files)
}

fn wanted(name: &str) -> bool {
    let lower = name.to_lowercase();
    [".cur", ".ani", ".inf"].iter().any(|e| lower.ends_with(e))
}
fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn package_from_files(name: String, files: &[(String, Vec<u8>)]) -> Result<Package> {
    let mut package = Package::named(name);
    // An installer script says exactly which file is which; names are a fallback.
    if let Some((_, inf)) = files
        .iter()
        .find(|(n, _)| n.to_lowercase().ends_with(".inf"))
    {
        for (role, file) in roles_from_inf(&decode_text(inf)) {
            if let Some((_, data)) = files.iter().find(|(n, _)| n.eq_ignore_ascii_case(&file))
                && let Ok(cursor) = cursor_from_bytes(data)
            {
                package.cursors.insert(role, cursor);
            }
        }
    }
    if package.cursors.is_empty() {
        for (file, data) in files {
            let stem = file.rsplit_once('.').map_or(file.as_str(), |(s, _)| s);
            if let Some(role) = Role::guess(stem)
                && !package.cursors.contains_key(&role)
                && let Ok(cursor) = cursor_from_bytes(data)
            {
                package.cursors.insert(role, cursor);
            }
        }
    }
    if package.cursors.is_empty() {
        return Err(Error::Other(
            "No cursors recognised there. You can still import files one at a time.".into(),
        ));
    }
    Ok(package)
}

fn decode_text(bytes: &[u8]) -> String {
    match bytes {
        [0xFF, 0xFE, rest @ ..] => String::from_utf16_lossy(
            &rest
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect::<Vec<_>>(),
        ),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// Find the line registering the scheme; its paths are in Windows' role order.
fn roles_from_inf(text: &str) -> Vec<(Role, String)> {
    let strings: Vec<(String, &str)> = text
        .lines()
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_lowercase(), v.trim().trim_matches('"')))
        .collect();
    let Some(line) = text.lines().find(|l| {
        let l = l.to_lowercase();
        l.trim_start().starts_with("hkcu") && l.contains("cursors\\schemes")
    }) else {
        return Vec::new();
    };
    let list = line.splitn(5, ',').nth(4).unwrap_or("");
    Role::ALL
        .into_iter()
        .zip(list.split(','))
        .filter_map(|(role, path)| {
            let file = base_name(path.trim().trim_matches('"')).trim();
            let file = match file.strip_prefix('%').and_then(|f| f.strip_suffix('%')) {
                Some(key) => strings.iter().find(|(k, _)| *k == key.to_lowercase())?.1,
                None => file,
            };
            (!file.is_empty()).then(|| (role, file.to_owned()))
        })
        .collect()
}
