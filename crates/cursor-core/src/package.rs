//! `.cursorpack`: a zip holding `manifest.json` and one PNG per frame.

use crate::model::{Cursor, CursorSet, Hotspot, MAX_STYLES, Package, Style, Variant};
use crate::{Bitmap, Error, MAX_CURSOR_BYTES, MAX_FRAMES, Result, Role, invalid};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor as IoCursor, Read, Seek, Write};
use std::sync::Arc;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

pub const EXTENSION: &str = "cursorpack";
/// Version 2 added variants. Packages without any are still written as version 1, so
/// that older apps can open them.
const VERSION: u32 = 2;
const MAX_ENTRY_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Manifest {
    format_version: u32,
    name: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    license: String,
    /// Whether there is an `icon.png`.
    #[serde(default)]
    icon: bool,
    cursors: Vec<ManifestCursor>,
    /// Name of the variant that `cursors` holds.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    variant_name: String,
    /// The other variants.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    variants: Vec<ManifestStyle>,
}

#[derive(Serialize, Deserialize)]
struct ManifestStyle {
    name: String,
    cursors: Vec<ManifestCursor>,
}

#[derive(Serialize, Deserialize)]
struct ManifestCursor {
    role: Role,
    durations_ms: Vec<u32>,
    sizes: Vec<ManifestSize>,
}

#[derive(Serialize, Deserialize)]
struct ManifestSize {
    size: u32,
    hotspot: [u32; 2],
}

const ICON_PATH: &str = "icon.png";

// Paths are always derived, never read from the manifest.
fn frame_path(style: usize, role: Role, size: u32, frame: usize) -> String {
    let folder = match style {
        0 => String::new(),
        n => format!("variants/{n}/"),
    };
    format!("{folder}cursors/{}/{size}/{frame}.png", role.key())
}

fn describe(cursors: &CursorSet) -> Vec<ManifestCursor> {
    let size = |(size, v): (&u32, &Variant)| ManifestSize {
        size: *size,
        hotspot: [v.hotspot.x, v.hotspot.y],
    };
    cursors
        .iter()
        .map(|(role, c)| ManifestCursor {
            role: *role,
            durations_ms: c.durations_ms().to_vec(),
            sizes: c.variants().iter().map(size).collect(),
        })
        .collect()
}

pub fn encode(package: &Package) -> Result<Vec<u8>> {
    let manifest = Manifest {
        format_version: if package.more_styles.is_empty() {
            1
        } else {
            VERSION
        },
        name: package.name.clone(),
        author: package.author.clone(),
        license: package.license.clone(),
        icon: package.icon.is_some(),
        cursors: describe(&package.cursors),
        variant_name: package.style_name.clone(),
        variants: package
            .more_styles
            .iter()
            .map(|s| ManifestStyle {
                name: s.name.clone(),
                cursors: describe(&s.cursors),
            })
            .collect(),
    };
    let mut zip = ZipWriter::new(IoCursor::new(Vec::new()));
    let options = SimpleFileOptions::default();
    zip.start_file("manifest.json", options)?;
    zip.write_all(&serde_json::to_vec_pretty(&manifest)?)?;
    if let Some(icon) = &package.icon {
        zip.start_file(ICON_PATH, options)?;
        zip.write_all(&icon.to_png()?)?;
    }
    for style in 0..package.style_count() {
        for (role, cursor) in package.style(style) {
            for (size, variant) in cursor.variants() {
                for (i, frame) in variant.frames.iter().enumerate() {
                    zip.start_file(frame_path(style, *role, *size, i), options)?;
                    zip.write_all(&frame.to_png()?)?;
                }
            }
        }
    }
    Ok(zip.finish()?.into_inner())
}

pub fn decode(bytes: &[u8]) -> Result<Package> {
    let mut zip = ZipArchive::new(IoCursor::new(bytes))?;
    let manifest: serde_json::Value =
        serde_json::from_slice(&read_entry(&mut zip, "manifest.json")?)?;
    // Check the version first: a newer manifest may not have today's fields.
    let version = manifest
        .get("format_version")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u32;
    if version > VERSION {
        return Err(Error::NewerFormat(version));
    }
    let manifest: Manifest = serde_json::from_value(manifest)?;

    if manifest.variants.len() >= MAX_STYLES {
        return Err(invalid(".cursorpack", "it has too many variants"));
    }
    let short = |text: String| text.chars().take(200).collect::<String>();

    Ok(Package {
        name: short(manifest.name),
        author: short(manifest.author),
        license: short(manifest.license),
        // A damaged picture is no reason to refuse the cursors.
        icon: manifest
            .icon
            .then(|| Bitmap::from_png(&read_entry(&mut zip, ICON_PATH).ok()?).ok())
            .flatten()
            .map(Arc::new),
        style_name: short(manifest.variant_name),
        cursors: read_cursors(&mut zip, 0, manifest.cursors)?,
        more_styles: manifest
            .variants
            .into_iter()
            .enumerate()
            .map(|(i, s)| {
                Ok(Style {
                    name: short(s.name),
                    cursors: read_cursors(&mut zip, i + 1, s.cursors)?,
                })
            })
            .collect::<Result<_>>()?,
    })
}

fn read_cursors<R: Read + Seek>(
    zip: &mut ZipArchive<R>,
    style: usize,
    listed: Vec<ManifestCursor>,
) -> Result<CursorSet> {
    let mut out = CursorSet::new();
    for c in listed {
        let sizes: BTreeSet<u32> = c.sizes.iter().map(|s| s.size).collect();
        if c.durations_ms.len() > MAX_FRAMES || sizes.len() != c.sizes.len() {
            return Err(invalid(
                ".cursorpack",
                "a cursor has too many frames or repeated sizes",
            ));
        }
        let pixels: u64 = sizes.iter().map(|s| *s as u64 * *s as u64 * 4).sum();
        if pixels.saturating_mul(c.durations_ms.len() as u64) > MAX_CURSOR_BYTES as u64 {
            return Err(invalid(".cursorpack", "a cursor is too large"));
        }
        let mut variants = BTreeMap::new();
        for s in &c.sizes {
            let frames = (0..c.durations_ms.len())
                .map(|i| {
                    let png = read_entry(zip, &frame_path(style, c.role, s.size, i))?;
                    Ok(Arc::new(Bitmap::from_png(&png)?))
                })
                .collect::<Result<_>>()?;
            let hotspot = Hotspot {
                x: s.hotspot[0],
                y: s.hotspot[1],
            };
            variants.insert(s.size, Variant { hotspot, frames });
        }
        out.insert(c.role, Cursor::new(c.durations_ms, variants)?);
    }
    Ok(out)
}

pub(crate) fn read_entry<R: Read + Seek>(zip: &mut ZipArchive<R>, name: &str) -> Result<Vec<u8>> {
    let entry = zip.by_name(name)?;
    let mut out = Vec::new();
    // Limit what is actually unpacked: the size a zip declares can be a lie.
    entry.take(MAX_ENTRY_BYTES + 1).read_to_end(&mut out)?;
    if out.len() as u64 > MAX_ENTRY_BYTES {
        return Err(invalid("package", format!("{name} is too large")));
    }
    Ok(out)
}
