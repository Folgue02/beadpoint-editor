//! Windows `.cur` (and `.ico`) files.

use crate::model::{Cursor, Hotspot, Variant};
use crate::{Bitmap, MAX_SIZE, Result, invalid};
use std::collections::BTreeMap;
use std::sync::Arc;

const PNG_MAGIC: &[u8] = b"\x89PNG\r\n\x1a\n";

fn bad(reason: &str) -> crate::Error {
    invalid(".cur", reason)
}
pub(crate) fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        b.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}
pub(crate) fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

pub fn decode(bytes: &[u8]) -> Result<Cursor> {
    Cursor::new(
        vec![100],
        decode_images(bytes)?
            .into_iter()
            .map(|(size, (hotspot, bmp))| {
                (
                    size,
                    Variant {
                        hotspot,
                        frames: vec![Arc::new(bmp)],
                    },
                )
            })
            .collect(),
    )
}

/// The best image for each size in the file.
pub(crate) fn decode_images(bytes: &[u8]) -> Result<BTreeMap<u32, (Hotspot, Bitmap)>> {
    let header = |at| u16_at(bytes, at).ok_or_else(|| bad("it is too short"));
    let kind = header(2)?;
    if header(0)? != 0 || !(kind == 1 || kind == 2) {
        return Err(bad("the header is wrong"));
    }
    let mut best: BTreeMap<u32, (u16, Hotspot, Bitmap)> = BTreeMap::new();
    let mut last_error = bad("it has no images");
    for i in 0..header(4)?.min(64) as usize {
        match decode_entry(bytes, 6 + i * 16, kind == 2) {
            Ok((depth, hotspot, bmp)) => {
                let size = bmp.size();
                if best.get(&size).is_none_or(|(d, ..)| depth > *d) {
                    best.insert(size, (depth, hotspot, bmp));
                }
            }
            Err(e) => last_error = e,
        }
    }
    if best.is_empty() {
        return Err(last_error);
    }
    Ok(best
        .into_iter()
        .map(|(size, (_, h, b))| (size, (h, b)))
        .collect())
}

fn decode_entry(bytes: &[u8], at: usize, is_cursor: bool) -> Result<(u16, Hotspot, Bitmap)> {
    let short = || bad("it is cut short");
    let len = u32_at(bytes, at + 8).ok_or_else(short)? as usize;
    let offset = u32_at(bytes, at + 12).ok_or_else(short)? as usize;
    let hotspot = if is_cursor {
        Hotspot {
            x: u16_at(bytes, at + 4).ok_or_else(short)? as u32,
            y: u16_at(bytes, at + 6).ok_or_else(short)? as u32,
        }
    } else {
        Hotspot::default()
    };
    let end = offset.checked_add(len).ok_or_else(short)?;
    let data = bytes.get(offset..end).ok_or_else(short)?;
    if data.starts_with(PNG_MAGIC) {
        return Ok((32, hotspot, Bitmap::from_png(data)?));
    }
    let (depth, bmp) = decode_dib(data)?;
    Ok((depth, hotspot, bmp))
}

/// A headerless BMP: colour rows followed by a 1-bit transparency mask.
fn decode_dib(d: &[u8]) -> Result<(u16, Bitmap)> {
    let short = || bad("an image is cut short");
    let header = u32_at(d, 0).ok_or_else(short)? as usize;
    let width = u32_at(d, 4).ok_or_else(short)?;
    let height = (u32_at(d, 8).ok_or_else(short)? as i32).unsigned_abs() / 2;
    let bpp = u16_at(d, 14).ok_or_else(short)?;
    let compression = u32_at(d, 16).ok_or_else(short)?;
    let used = u32_at(d, 32).ok_or_else(short)? as usize;
    if header < 40 || compression != 0 || ![1, 4, 8, 24, 32].contains(&bpp) {
        return Err(bad("an image uses an unsupported format"));
    }
    if width == 0 || height == 0 || width > MAX_SIZE || height > MAX_SIZE {
        return Err(bad("an image has an unsupported size"));
    }
    let colors = match bpp {
        1..=8 if used == 0 => 1usize << bpp,
        1..=8 => used.min(256),
        _ => 0,
    };
    let (w, h, bits) = (width as usize, height as usize, bpp as usize);
    let stride = (w * bits).div_ceil(32) * 4;
    let mask_stride = w.div_ceil(32) * 4;
    let pixels_at = header.checked_add(colors * 4).ok_or_else(short)?;
    let pixels = d
        .get(pixels_at..)
        .and_then(|p| p.get(..stride * h))
        .ok_or_else(short)?;
    let mask = &d[pixels_at + stride * h..];

    let mut raw = Vec::with_capacity(w * h);
    for y in 0..h {
        let row = &pixels[(h - 1 - y) * stride..][..stride];
        for x in 0..w {
            let bgra = if bits >= 24 {
                let p = &row[x * bits / 8..];
                [p[0], p[1], p[2], if bits == 32 { p[3] } else { 0 }]
            } else {
                let shift = 8 - bits - (x * bits) % 8;
                let index = (row[x * bits / 8] >> shift) as usize & ((1 << bits) - 1);
                let c = d
                    .get(header + index * 4..header + index * 4 + 3)
                    .ok_or_else(short)?;
                [c[0], c[1], c[2], 0]
            };
            let masked = mask
                .get((h - 1 - y) * mask_stride + x / 8)
                .is_some_and(|b| b >> (7 - x % 8) & 1 == 1);
            raw.push((bgra, masked));
        }
    }
    let has_alpha = raw.iter().any(|(c, _)| c[3] != 0);
    let mut out = Bitmap::new(width.max(height));
    for (i, ([b, g, r, a], masked)) in raw.into_iter().enumerate() {
        let color = if has_alpha {
            [r, g, b, a]
        } else if !masked {
            [r, g, b, 255]
        } else if r | g | b != 0 {
            // "Invert the screen" pixels have no RGBA equivalent; black stays visible.
            [0, 0, 0, 255]
        } else {
            [0; 4]
        };
        out.set((i % w) as i32, (i / w) as i32, color);
    }
    Ok((bpp, out))
}

/// Encode one frame, storing images of `png_from` pixels and up as PNG. Also
/// returns how far into the file the last image starts.
pub(crate) fn encode_frame(
    cursor: &Cursor,
    frame: usize,
    png_from: u32,
) -> Result<(Vec<u8>, usize)> {
    let mut images = Vec::new();
    for (size, variant) in cursor.variants() {
        let image = &variant.frames[frame];
        let data = if *size >= png_from {
            image.to_png()?
        } else {
            encode_dib(image)
        };
        images.push((*size, variant.hotspot, data));
    }
    // Biggest last, so that every image starts as early as possible.
    images.sort_by_key(|(_, _, data)| data.len());

    let mut dir = Vec::new();
    for v in [0u16, 2, images.len() as u16] {
        dir.extend(v.to_le_bytes());
    }
    let mut offset = 6 + images.len() * 16;
    let mut last_start = offset;
    for (size, hotspot, data) in &images {
        let edge = if *size >= 256 { 0 } else { *size as u8 };
        dir.extend([edge, edge, 0, 0]);
        dir.extend((hotspot.x as u16).to_le_bytes());
        dir.extend((hotspot.y as u16).to_le_bytes());
        dir.extend((data.len() as u32).to_le_bytes());
        dir.extend((offset as u32).to_le_bytes());
        last_start = offset;
        offset += data.len();
    }
    dir.extend(images.into_iter().flat_map(|(_, _, data)| data));
    Ok((dir, last_start))
}

/// Encode a cursor as `.cur`. Only the first frame is kept.
pub fn encode(cursor: &Cursor) -> Result<Vec<u8>> {
    Ok(encode_frame(cursor, 0, MAX_SIZE)?.0)
}

fn encode_dib(image: &Bitmap) -> Vec<u8> {
    let size = image.size();
    let mask_stride = (size.div_ceil(32) * 4) as usize;
    let mut out = Vec::new();
    out.extend(40u32.to_le_bytes());
    out.extend(size.to_le_bytes());
    out.extend((size * 2).to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(32u16.to_le_bytes());
    out.extend([0; 24]);
    let mut mask = Vec::new();
    for y in (0..size as i32).rev() {
        let mut bits = vec![0u8; mask_stride];
        for x in 0..size as i32 {
            let [r, g, b, a] = image.get(x, y).expect("in bounds");
            out.extend(if a == 0 { [0; 4] } else { [b, g, r, a] });
            if a == 0 {
                bits[x as usize / 8] |= 0x80 >> (x % 8);
            }
        }
        mask.extend(bits);
    }
    out.extend(mask);
    out
}
