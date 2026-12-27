//! Windows animated cursors: a RIFF file whose frames are whole `.cur` files.

use crate::cur::{decode_images, encode_frame, u32_at};
use crate::model::{Cursor, Variant};
use crate::{MAX_CURSOR_BYTES, MAX_FRAMES, Result, invalid};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Windows refuses the whole file if any image in a frame starts further in than
/// this. That is undocumented, and only affects `.ani`, not `.cur`; it was found by
/// testing, and `windows_accepts_our_files` guards it.
const MAX_IMAGE_START: usize = u16::MAX as usize;

fn bad(reason: &str) -> crate::Error {
    invalid(".ani", reason)
}

// Durations are stored in 1/60 s steps.
fn ticks_to_ms(ticks: u32) -> u32 {
    ((ticks as u64 * 1000 + 30) / 60).clamp(1, 60_000) as u32
}
fn ms_to_ticks(ms: u32) -> u32 {
    ((ms as u64 * 60 + 500) / 1000).max(1) as u32
}

fn chunks(mut b: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let len = u32_at(b, 4)? as usize;
        // Some files in the wild overstate the last chunk; take what is there.
        let end = 8usize.saturating_add(len).min(b.len());
        let item = (&b[..4], &b[8..end]);
        b = b.get(end + (len & 1)..).unwrap_or(&[]);
        Some(item)
    })
}

pub fn decode(bytes: &[u8]) -> Result<Cursor> {
    if bytes.get(..4) != Some(b"RIFF") || bytes.get(8..12) != Some(b"ACON") {
        return Err(bad("the header is wrong"));
    }
    let (mut default_rate, mut raw_frames) = (6, Vec::new());
    let (mut rates, mut sequence) = (None, None);
    let numbers = |d: &[u8]| -> Vec<u32> {
        d.chunks_exact(4)
            .take(MAX_FRAMES + 1)
            .map(|c| u32_at(c, 0).unwrap())
            .collect()
    };
    for (id, data) in chunks(&bytes[12..]) {
        match id {
            b"anih" => {
                default_rate = u32_at(data, 28).ok_or_else(|| bad("it is cut short"))?;
                let flags = u32_at(data, 32).ok_or_else(|| bad("it is cut short"))?;
                if flags & 1 == 0 {
                    return Err(bad("raw bitmap frames aren't supported"));
                }
            }
            b"rate" => rates = Some(numbers(data)),
            b"seq " => sequence = Some(numbers(data)),
            b"LIST" if data.starts_with(b"fram") => {
                raw_frames.extend(
                    chunks(&data[4..])
                        .filter(|(id, _)| *id == b"icon")
                        .map(|(_, d)| d),
                );
            }
            _ => {}
        }
    }
    let sequence = sequence.unwrap_or_else(|| (0..raw_frames.len() as u32).collect());
    if sequence.is_empty() || sequence.len() > MAX_FRAMES || raw_frames.len() > MAX_FRAMES {
        return Err(bad("unsupported number of frames"));
    }

    let mut images = Vec::new();
    let mut bytes_used = 0;
    for raw in raw_frames {
        let decoded: BTreeMap<_, _> = decode_images(raw)?
            .into_iter()
            .map(|(s, (h, b))| (s, (h, Arc::new(b))))
            .collect();
        bytes_used += decoded.keys().map(|s| (s * s * 4) as usize).sum::<usize>();
        if bytes_used > MAX_CURSOR_BYTES {
            return Err(bad("it is too large"));
        }
        images.push(decoded);
    }

    // Keep the sizes every frame has. If there are none, scale to the first frame's.
    let first = images.first().ok_or_else(|| bad("it has no frames"))?;
    let common: Vec<u32> = first
        .keys()
        .copied()
        .filter(|s| images.iter().all(|i| i.contains_key(s)))
        .collect();
    if common.is_empty() {
        let size = *first
            .last_key_value()
            .expect("decoded images are never empty")
            .0;
        for set in &mut images {
            let (from, (hotspot, image)) = set
                .last_key_value()
                .map(|(s, v)| (*s, v.clone()))
                .expect("never empty");
            set.insert(
                size,
                (hotspot.scaled(from, size), Arc::new(image.resized(size))),
            );
        }
        return build(&images, &[size], &sequence, rates, default_rate);
    }
    build(&images, &common, &sequence, rates, default_rate)
}

type FrameSet = BTreeMap<u32, (crate::Hotspot, Arc<crate::Bitmap>)>;

fn build(
    images: &[FrameSet],
    sizes: &[u32],
    sequence: &[u32],
    rates: Option<Vec<u32>>,
    default_rate: u32,
) -> Result<Cursor> {
    let mut variants = BTreeMap::new();
    for size in sizes {
        let frames = sequence
            .iter()
            .map(|i| Some(images.get(*i as usize)?[size].1.clone()))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| bad("the frame order is wrong"))?;
        variants.insert(
            *size,
            Variant {
                hotspot: images[0][size].0,
                frames,
            },
        );
    }
    let durations = (0..sequence.len())
        .map(|i| {
            rates
                .as_ref()
                .and_then(|r| r.get(i).copied())
                .unwrap_or(default_rate)
        })
        .map(ticks_to_ms)
        .collect();
    Cursor::new(durations, variants)
}

/// Encode every frame so Windows accepts it: compress the big sizes if needed and,
/// if that isn't enough, leave some out. The largest is kept, because scaling down
/// from it looks better than scaling up from a smaller one.
fn encode_frames(cursor: &Cursor) -> Result<Vec<Vec<u8>>> {
    let mut cursor = cursor.clone();
    loop {
        for png_from in [256, 96, 48] {
            let frames = (0..cursor.frame_count())
                .map(|i| encode_frame(&cursor, i, png_from))
                .collect::<Result<Vec<_>>>()?;
            if frames
                .iter()
                .all(|(_, last_start)| *last_start <= MAX_IMAGE_START)
            {
                return Ok(frames.into_iter().map(|(bytes, _)| bytes).collect());
            }
        }
        // A single size always fits, so there is a second largest here.
        let sizes: Vec<u32> = cursor.sizes().collect();
        cursor.remove_size(sizes[sizes.len() - 2]);
    }
}

/// Encode as `.ani`. Very detailed cursors may lose an in-between size.
pub fn encode(cursor: &Cursor) -> Result<Vec<u8>> {
    let ticks: Vec<u32> = cursor
        .durations_ms()
        .iter()
        .map(|d| ms_to_ticks(*d))
        .collect();
    let count = ticks.len() as u32;
    let le = |v: &[u32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();

    let mut out = b"ACON".to_vec();
    push_chunk(
        &mut out,
        b"anih",
        &le(&[36, count, count, 0, 0, 0, 0, ticks[0], 1]),
    );
    push_chunk(&mut out, b"rate", &le(&ticks));
    let mut list = b"fram".to_vec();
    for frame in encode_frames(cursor)? {
        push_chunk(&mut list, b"icon", &frame);
    }
    push_chunk(&mut out, b"LIST", &list);
    let mut file = Vec::new();
    push_chunk(&mut file, b"RIFF", &out);
    Ok(file)
}

fn push_chunk(out: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) {
    out.extend(id);
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    if data.len() % 2 == 1 {
        out.push(0);
    }
}
