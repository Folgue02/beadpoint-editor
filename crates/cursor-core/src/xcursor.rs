//! Xcursor files, the cursor format of Linux desktops, and themes made of them.
//!
//! A theme is a folder with an `index.theme` and a `cursors/` folder, where every
//! file is one cursor named after its use, such as `left_ptr`. Each cursor holds
//! all its sizes and frames; desktops pick the size nearest to what they want.

use crate::model::{Cursor, Hotspot, Variant};
use crate::{Bitmap, Error, MAX_FRAMES, MAX_SIZE, Package, Result, Role, invalid};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAGIC: &[u8; 4] = b"Xcur";
const FILE_VERSION: u32 = 0x10000;
const IMAGE_TYPE: u32 = 0xfffd_0002;
const IMAGE_HEADER: u32 = 36;
const MAX_TOC: u32 = 4096;
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// The nominal sizes desktops ask for at common settings and display scales,
/// beside Windows' standard ones.
pub const THEME_SIZES: [u32; 2] = [24, 16];

/// Whether `bytes` start like an Xcursor file.
pub fn is_xcursor(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// Encode every size and frame of a cursor as one file.
pub fn encode(cursor: &Cursor) -> Vec<u8> {
    let images = cursor.variants().len() * cursor.frame_count();
    let mut out = Vec::with_capacity(16 + 12 * images);
    let push = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
    out.extend_from_slice(MAGIC);
    push(&mut out, 16);
    push(&mut out, FILE_VERSION);
    push(&mut out, images as u32);
    let mut position = 16 + 12 * images as u32;
    for (size, v) in cursor.variants() {
        for _ in &v.frames {
            push(&mut out, IMAGE_TYPE);
            push(&mut out, *size);
            push(&mut out, position);
            position += IMAGE_HEADER + size * size * 4;
        }
    }
    for (size, v) in cursor.variants() {
        for (frame, delay) in v.frames.iter().zip(cursor.durations_ms()) {
            for value in [
                IMAGE_HEADER,
                IMAGE_TYPE,
                *size,
                1,
                *size,
                *size,
                v.hotspot.x,
                v.hotspot.y,
                *delay,
            ] {
                push(&mut out, value);
            }
            for px in frame.data().chunks_exact(4) {
                let [r, g, b, a] = [px[0], px[1], px[2], px[3]];
                let pre = |c: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
                push(&mut out, u32::from_be_bytes([a, pre(r), pre(g), pre(b)]));
            }
        }
    }
    out
}

/// Read a cursor. Sizes whose frames don't match the others are left out, and
/// images larger than [`MAX_SIZE`] are skipped.
pub fn decode(bytes: &[u8]) -> Result<Cursor> {
    let read = |at: u32| -> Result<u32> {
        let at = at as usize;
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            .ok_or_else(|| invalid("Xcursor", "it ends too soon"))
    };
    if !is_xcursor(bytes) {
        return Err(invalid("Xcursor", "it doesn't start with the Xcursor mark"));
    }
    let header = read(4)?;
    let entries = read(12)?;
    if header < 16 || entries == 0 || entries > MAX_TOC {
        return Err(invalid("Xcursor", "its table of contents is unusable"));
    }
    // Frames by nominal size, in file order.
    let mut images: BTreeMap<u32, Vec<(Bitmap, Hotspot, u32)>> = BTreeMap::new();
    for i in 0..entries {
        let at = header + 12 * i;
        if read(at)? != IMAGE_TYPE {
            continue;
        }
        let nominal = read(at + 4)?;
        let pos = read(at + 8)?;
        let image_header = read(pos)?;
        if image_header < IMAGE_HEADER || read(pos + 4)? != IMAGE_TYPE {
            return Err(invalid("Xcursor", "an image header is unusable"));
        }
        let (width, height) = (read(pos + 16)?, read(pos + 20)?);
        let (xhot, yhot, delay) = (read(pos + 24)?, read(pos + 28)?, read(pos + 32)?);
        if width == 0 || height == 0 || width > MAX_SIZE || height > MAX_SIZE || nominal == 0 {
            continue;
        }
        let start = (pos + image_header) as usize;
        let len = (width * height * 4) as usize;
        let pixels = bytes
            .get(start..start + len)
            .ok_or_else(|| invalid("Xcursor", "an image ends too soon"))?;
        let square = width.max(height);
        let mut bitmap = Bitmap::new(square);
        for (i, px) in pixels.chunks_exact(4).enumerate() {
            let [b, g, r, a] = [px[0], px[1], px[2], px[3]];
            let un = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a.max(1) as u32).min(255) as u8;
            let (x, y) = ((i as u32 % width) as i32, (i as u32 / width) as i32);
            bitmap.set(
                x,
                y,
                if a == 0 {
                    [0; 4]
                } else {
                    [un(r), un(g), un(b), a]
                },
            );
        }
        let hotspot = Hotspot {
            x: xhot.min(square - 1),
            y: yhot.min(square - 1),
        };
        images
            .entry(nominal)
            .or_default()
            .push((bitmap, hotspot, delay));
    }
    if images.is_empty() {
        return Err(invalid("Xcursor", "it has no usable images"));
    }
    // Keep the frame count most sizes agree on; prefer more frames on a tie.
    let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
    for frames in images.values() {
        *counts.entry(frames.len().min(MAX_FRAMES)).or_default() += 1;
    }
    let frames = *counts.iter().max_by_key(|(n, c)| (**c, **n)).unwrap().0;
    let mut durations = Vec::new();
    let mut variants = BTreeMap::new();
    for list in images.into_values() {
        if list.len().min(MAX_FRAMES) != frames {
            continue;
        }
        let size = list[0].0.size();
        if durations.is_empty() {
            durations = list.iter().take(frames).map(|f| f.2).collect();
        }
        let hotspot = list[0].1;
        let frames = list
            .into_iter()
            .take(frames)
            .map(|f| Arc::new(f.0))
            .collect();
        variants.entry(size).or_insert(Variant { hotspot, frames });
    }
    Cursor::new(durations, variants)
}

/// A copy with every size a theme should carry.
fn for_theme(cursor: &Cursor) -> Cursor {
    let mut out = cursor.with_standard_sizes();
    THEME_SIZES.iter().for_each(|s| out.add_size(*s));
    out
}

/// The names a theme gives a role's cursor: the first is the file, the rest point
/// at it. Roles Linux has no name for get none.
pub fn names(role: Role) -> &'static [&'static str] {
    match role {
        Role::Arrow => &["left_ptr", "default", "arrow", "top_left_arrow"],
        Role::Help => &[
            "question_arrow",
            "help",
            "left_ptr_help",
            "whats_this",
            "dnd-ask",
            "5c6cd98b3f3ebcb1f9c7f1c204630408",
            "d9ce0ab605698f320427677b458ad60b",
        ],
        Role::AppStarting => &[
            "left_ptr_watch",
            "progress",
            "half-busy",
            "00000000000000020006000e7e9ffc3f",
            "08e8e1c95fe2fc01f976f1e063a24ccd",
            "3ecb610c1bf2410f44200f48c40d3599",
        ],
        Role::Wait => &["wait", "watch", "clock", "0426c94ea35c87780ff01dc239897213"],
        Role::Crosshair => &[
            "crosshair",
            "cross",
            "cross_reverse",
            "diamond_cross",
            "tcross",
            "color-picker",
        ],
        Role::Text => &["xterm", "text", "ibeam"],
        Role::Pen => &["pencil", "draft", "draft_small", "draft_large"],
        Role::Unavailable => &[
            "crossed_circle",
            "not-allowed",
            "forbidden",
            "circle",
            "no-drop",
            "dnd-no-drop",
            "dnd_no_drop",
            "03b6e0fcb3499374a867c041f52298f0",
        ],
        Role::SizeNs => &[
            "sb_v_double_arrow",
            "ns-resize",
            "v_double_arrow",
            "double_arrow",
            "size_ver",
            "size-ver",
            "row-resize",
            "split_v",
            "n-resize",
            "s-resize",
            "top_side",
            "bottom_side",
            "00008160000006810000408080010102",
            "2870a09082c103050810ffdffffe0204",
        ],
        Role::SizeWe => &[
            "sb_h_double_arrow",
            "ew-resize",
            "h_double_arrow",
            "size_hor",
            "size-hor",
            "col-resize",
            "split_h",
            "e-resize",
            "w-resize",
            "left_side",
            "right_side",
            "028006030e0e7ebffc7f7070c0600140",
            "14fef782d02440884392942c11205230",
        ],
        Role::SizeNwse => &[
            "bd_double_arrow",
            "nwse-resize",
            "size_fdiag",
            "nw-resize",
            "se-resize",
            "top_left_corner",
            "bottom_right_corner",
            "c7088f0f3e6c8088236ef8e1e3e70000",
        ],
        Role::SizeNesw => &[
            "fd_double_arrow",
            "nesw-resize",
            "size_bdiag",
            "ne-resize",
            "sw-resize",
            "top_right_corner",
            "bottom_left_corner",
            "fcf1c3c7cd4491d801f1e1c78f100000",
        ],
        Role::Move => &[
            "move",
            "fleur",
            "all-scroll",
            "size_all",
            "grabbing",
            "closedhand",
            "dnd-move",
            "dnd-none",
            "4498f0e0c1937ffe01fd06f973665830",
            "9081237383d90e509aa00f00170e968f",
            "fcf21c00b30f7e3f83fe0dfd12e71cff",
        ],
        Role::UpArrow => &["center_ptr", "up-arrow", "up_arrow", "sb_up_arrow"],
        Role::Link => &[
            "hand2",
            "pointer",
            "hand",
            "hand1",
            "pointing_hand",
            "grab",
            "openhand",
            "9d800788f1b08800ae810202380a0822",
            "e29285e634086352946a0e7090d73106",
        ],
        Role::Pin | Role::Person => &[],
    }
}

/// Write a theme folder at `dir`, named `dir`'s own file name to the desktop and
/// after the package to people. Returns the paths written, one per role.
pub fn write_theme(package: &Package, dir: &Path) -> Result<BTreeMap<Role, PathBuf>> {
    let cursors = dir.join("cursors");
    std::fs::create_dir_all(&cursors)?;
    let mut out = BTreeMap::new();
    for (role, cursor) in &package.cursors {
        let Some((first, aliases)) = names(*role).split_first() else {
            continue;
        };
        let path = cursors.join(first);
        std::fs::write(&path, encode(&for_theme(cursor)))?;
        for alias in aliases {
            let link = cursors.join(alias);
            let _ = std::fs::remove_file(&link);
            #[cfg(unix)]
            std::os::unix::fs::symlink(first, &link)?;
            #[cfg(not(unix))]
            std::fs::copy(&path, &link)?;
        }
        out.insert(*role, path);
    }
    let name: String = package.name.chars().filter(|c| !c.is_control()).collect();
    let dir_name = dir.file_name().unwrap_or_default().to_string_lossy();
    std::fs::write(
        dir.join("index.theme"),
        format!("[Icon Theme]\nName={name}\nComment=Made with Beadpoint\nInherits=hicolor\n"),
    )?;
    std::fs::write(
        dir.join("cursor.theme"),
        format!("[Icon Theme]\nInherits={dir_name}\n"),
    )?;
    Ok(out)
}

/// Write a theme folder that anyone can install without this app, by moving it
/// into `~/.local/share/icons`. Returns the new folder.
pub fn export_folder(package: &Package, parent: &Path) -> Result<PathBuf> {
    let name = crate::windows_pack::inf_safe(&package.name).replace(' ', "-");
    let dir = (1..)
        .map(|i| {
            parent.join(if i == 1 {
                name.clone()
            } else {
                format!("{name}-{i}")
            })
        })
        .find(|p| !p.exists())
        .expect("some name is free");
    write_theme(package, &dir)?;
    Ok(dir)
}

/// Where desktops look for themes, from the user's own folders outward.
pub fn search_roots(home: &Path, data_dir: &Path) -> Vec<PathBuf> {
    let mut roots = vec![data_dir.join("icons"), home.join(".icons")];
    if let Some(path) = std::env::var_os("XCURSOR_PATH") {
        roots.extend(std::env::split_paths(&path));
    }
    for system in [
        "/usr/share/icons",
        "/usr/local/share/icons",
        "/usr/share/pixmaps",
    ] {
        roots.push(PathBuf::from(system));
    }
    roots
}

/// The value of a key in an `index.theme`-style file.
pub fn theme_value(text: &str, key: &str) -> Option<String> {
    text.lines()
        .filter_map(|l| l.split_once('='))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case(key))
        .map(|(_, v)| v.trim().trim_matches('"').to_owned())
}

/// Read the theme called `name` from `roots`, following what it inherits, as a
/// package called `label`.
pub fn read_theme(name: &str, roots: &[PathBuf], label: &str) -> Result<Package> {
    let mut package = Package::named(label);
    let mut queue = VecDeque::from([name.to_owned()]);
    let mut seen = BTreeSet::new();
    while let Some(theme) = queue.pop_front() {
        if !seen.insert(theme.clone()) || seen.len() > 16 {
            continue;
        }
        for dir in roots.iter().map(|r| r.join(&theme)).filter(|d| d.is_dir()) {
            let cursors = dir.join("cursors");
            for role in Role::ALL {
                if package.cursors.contains_key(&role) {
                    continue;
                }
                if let Some(cursor) = names(role)
                    .iter()
                    .find_map(|n| read_cursor(&cursors.join(n)).ok())
                {
                    package.cursors.insert(role, cursor);
                }
            }
            if let Ok(index) = std::fs::read_to_string(dir.join("index.theme"))
                && let Some(inherits) = theme_value(&index, "Inherits")
            {
                queue.extend(inherits.split(',').map(|s| s.trim().to_owned()));
            }
        }
    }
    if package.cursors.is_empty() {
        return Err(Error::Other(format!(
            "Couldn't find any cursors of the theme \"{name}\""
        )));
    }
    Ok(package)
}

/// Read a theme from its own folder, such as one someone downloaded.
pub fn read_theme_dir(dir: &Path) -> Result<Package> {
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    let label = std::fs::read_to_string(dir.join("index.theme"))
        .ok()
        .and_then(|t| theme_value(&t, "Name"))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| name.clone().into_owned());
    let parent = dir.parent().map(Path::to_path_buf).unwrap_or_default();
    read_theme(&name, &[parent], &label)
}

fn read_cursor(path: &Path) -> Result<Cursor> {
    if std::fs::metadata(path)?.len() > MAX_FILE_BYTES {
        return Err(Error::Other("That file is too large to be a cursor".into()));
    }
    decode(&std::fs::read(path)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted() -> Cursor {
        let mut c = Cursor::blank(32);
        c.frame_mut(32, 0).unwrap().set(1, 2, [200, 100, 50, 255]);
        c.frame_mut(32, 0).unwrap().set(3, 3, [255, 255, 255, 128]);
        c.set_hotspot(32, 5, 7);
        c.duplicate_frame(0);
        c.set_duration(1, 250);
        c.frame_mut(32, 1).unwrap().set(9, 9, [0, 0, 255, 255]);
        c.add_size(48);
        c
    }

    #[test]
    fn round_trip_keeps_sizes_frames_hotspots_and_timing() {
        let c = painted();
        let back = decode(&encode(&c)).unwrap();
        assert_eq!(back.durations_ms(), c.durations_ms());
        assert_eq!(back.sizes().collect::<Vec<_>>(), [32, 48]);
        assert_eq!(back.variant(32).unwrap().hotspot, Hotspot { x: 5, y: 7 });
        assert_eq!(
            back.frame(32, 0).unwrap().get(1, 2),
            Some([200, 100, 50, 255])
        );
        assert_eq!(back.frame(32, 1).unwrap().get(9, 9), Some([0, 0, 255, 255]));
        // Premultiplying and back rounds, but never by much.
        let [r, g, b, a] = back.frame(32, 0).unwrap().get(3, 3).unwrap();
        assert_eq!(a, 128);
        assert!(r >= 253 && g >= 253 && b >= 253);
    }

    #[test]
    fn rejects_bad_files_without_panicking() {
        assert!(decode(b"Xcur").is_err());
        assert!(decode(b"nope").is_err());
        let mut file = encode(&painted());
        file.truncate(file.len() - 10);
        assert!(decode(&file).is_err());
        // A table pointing past the end.
        let mut file = encode(&painted());
        file[16 + 8..16 + 12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode(&file).is_err());
    }

    #[test]
    fn names_are_unique_across_roles() {
        let mut seen = BTreeSet::new();
        for role in Role::ALL {
            for n in names(role) {
                assert!(seen.insert(*n), "{n} is listed twice");
            }
        }
        assert!(!names(Role::Arrow).is_empty());
    }

    #[test]
    fn theme_is_written_and_read_back_with_inheritance() {
        let tmp = tempfile::tempdir().unwrap();
        let roots = [tmp.path().to_path_buf()];
        let mut base = Package::named("Base");
        base.cursors.insert(Role::Link, painted());
        write_theme(&base, &tmp.path().join("Base")).unwrap();

        let mut top = Package::named("Top\nTheme");
        top.cursors.insert(Role::Arrow, painted());
        top.cursors.insert(Role::Pin, painted());
        let dir = tmp.path().join("Top");
        let files = write_theme(&top, &dir).unwrap();
        assert_eq!(files.len(), 1);
        assert!(dir.join("cursors/default").exists());
        let index = std::fs::read_to_string(dir.join("index.theme")).unwrap();
        assert_eq!(theme_value(&index, "Name").as_deref(), Some("TopTheme"));
        std::fs::write(
            dir.join("index.theme"),
            "[Icon Theme]\nInherits=Base, hicolor\n",
        )
        .unwrap();

        let read = read_theme("Top", &roots, "Mine").unwrap();
        assert_eq!(read.name, "Mine");
        assert_eq!(read.cursors.len(), 2);
        assert_eq!(
            read.cursors[&Role::Arrow].sizes().collect::<Vec<_>>(),
            [16, 24, 32, 48, 64, 96, 128]
        );
        assert_eq!(read_theme_dir(&dir).unwrap().cursors.len(), 2);
        assert!(read_theme("Nope", &roots, "x").is_err());

        // Exports get a file-safe name, and never replace an earlier one.
        let first = export_folder(&top, tmp.path()).unwrap();
        let second = export_folder(&top, tmp.path()).unwrap();
        assert_eq!(first, tmp.path().join("TopTheme"));
        assert_eq!(second, tmp.path().join("TopTheme-2"));
        assert_eq!(read_theme_dir(&second).unwrap().name, "TopTheme");
    }

    #[test]
    fn odd_files_are_read_as_well_as_possible() {
        // A wide image on a nominal size that isn't its width, and a size with
        // a frame count that doesn't match the others.
        let mut file = Vec::new();
        let push = |f: &mut Vec<u8>, v: u32| f.extend_from_slice(&v.to_le_bytes());
        file.extend_from_slice(MAGIC);
        push(&mut file, 16);
        push(&mut file, FILE_VERSION);
        push(&mut file, 3);
        let sizes = [(24u32, 8u32, 4u32), (24, 8, 4), (48, 6, 6)];
        let mut pos = 16 + 12 * 3;
        for (nominal, w, h) in sizes {
            push(&mut file, IMAGE_TYPE);
            push(&mut file, nominal);
            push(&mut file, pos);
            pos += IMAGE_HEADER + w * h * 4;
        }
        for (nominal, w, h) in sizes {
            for v in [IMAGE_HEADER, IMAGE_TYPE, nominal, 1, w, h, 100, 1, 50] {
                push(&mut file, v);
            }
            for _ in 0..w * h {
                push(&mut file, 0x80ff0000);
            }
        }
        let c = decode(&file).unwrap();
        assert_eq!(c.frame_count(), 2);
        assert_eq!(c.sizes().collect::<Vec<_>>(), [8]);
        assert_eq!(c.variant(8).unwrap().hotspot, Hotspot { x: 7, y: 1 });
        assert_eq!(c.frame(8, 0).unwrap().get(0, 0), Some([255, 0, 0, 128]));
        assert_eq!(c.frame(8, 0).unwrap().get(0, 5), Some([0, 0, 0, 0]));
    }
}
