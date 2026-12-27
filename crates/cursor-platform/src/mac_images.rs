//! How packages match the cursors that macOS has. Only arithmetic, so that every
//! system can test it.

use cursor_core::{Bitmap, Cursor, Hotspot, Role, Variant};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Side of our cursors on screen at the normal pointer size, in points.
pub const POINTS: u32 = 32;
/// macOS takes no more frames than this, all shown for equally long.
const MAX_FRAMES: usize = 24;

/// The names macOS has for a role, the one to read first. Some roles have none.
pub fn names(role: Role) -> &'static [&'static str] {
    match role {
        Role::Arrow => &[
            "com.apple.coregraphics.Arrow",
            "com.apple.coregraphics.ArrowS",
            "com.apple.coregraphics.ArrowCtx",
            "com.apple.cursor.24",
        ],
        Role::Text => &[
            "com.apple.coregraphics.IBeam",
            "com.apple.coregraphics.IBeamS",
            "com.apple.coregraphics.IBeamXOR",
        ],
        Role::Wait => &["com.apple.coregraphics.Wait"],
        Role::AppStarting => &["com.apple.cursor.4"],
        Role::Link => &["com.apple.cursor.13"],
        Role::Unavailable => &["com.apple.cursor.3"],
        Role::Crosshair => &["com.apple.cursor.7", "com.apple.cursor.8"],
        Role::Help => &["com.apple.cursor.40"],
        Role::Move => &["com.apple.cursor.39", "com.apple.coregraphics.Move"],
        Role::SizeWe => &[
            "com.apple.cursor.28",
            "com.apple.cursor.19",
            "com.apple.cursor.17",
            "com.apple.cursor.18",
            "com.apple.cursor.27",
            "com.apple.cursor.38",
        ],
        Role::SizeNs => &[
            "com.apple.cursor.32",
            "com.apple.cursor.23",
            "com.apple.cursor.21",
            "com.apple.cursor.22",
            "com.apple.cursor.31",
            "com.apple.cursor.36",
        ],
        Role::SizeNwse => &[
            "com.apple.cursor.34",
            "com.apple.cursor.33",
            "com.apple.cursor.35",
        ],
        Role::SizeNesw => &[
            "com.apple.cursor.30",
            "com.apple.cursor.29",
            "com.apple.cursor.37",
        ],
        Role::Pen | Role::UpArrow | Role::Pin | Role::Person => &[],
    }
}

/// Rows of straight RGBA, with the frames of an animation below each other.
#[derive(Clone, Debug, PartialEq)]
pub struct Strip {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// A cursor the way macOS keeps it: the same strip at several resolutions.
#[derive(Clone, Debug, PartialEq)]
pub struct Native {
    /// Size of one frame, in points.
    pub size: (f64, f64),
    pub hotspot: (f64, f64),
    pub frames: usize,
    pub frame_seconds: f64,
    pub strips: Vec<Strip>,
}

/// Which frame to show when, for animations with uneven or too many frames.
fn even_frames(durations: &[u32]) -> (Vec<usize>, f64) {
    let total: u32 = durations.iter().sum();
    let even = durations.windows(2).all(|d| d[0] == d[1]);
    if even && durations.len() <= MAX_FRAMES {
        let each = f64::from(durations[0]) / 1000.0;
        return ((0..durations.len()).collect(), each);
    }
    let shortest = *durations.iter().min().expect("a cursor has a frame");
    let count = (total.div_ceil(shortest) as usize).clamp(1, MAX_FRAMES);
    let each = f64::from(total) / count as f64;
    let shown = |i: usize| {
        let at = (i as f64 + 0.5) * each;
        let mut end = 0.0;
        let found = durations.iter().position(|d| {
            end += f64::from(*d);
            at < end
        });
        found.unwrap_or(durations.len() - 1)
    };
    ((0..count).map(shown).collect(), each / 1000.0)
}

pub fn to_native(cursor: &Cursor) -> Native {
    let (frames, frame_seconds) = even_frames(cursor.durations_ms());
    let largest = cursor.best_size(u32::MAX);
    // For normal and Retina displays, and for a larger pointer if it was drawn.
    let sizes = [1, 2, 4, 8].map(|scale| POINTS * scale);
    let sizes = sizes.into_iter().filter(|s| *s <= largest.max(2 * POINTS));
    let strips = sizes.map(|size| {
        let from = cursor.best_size(size);
        let drawn = &cursor.variants()[&from];
        let mut rgba = Vec::new();
        for i in &frames {
            rgba.extend_from_slice(drawn.frames[*i].resized(size).data());
        }
        Strip {
            width: size as usize,
            height: size as usize * frames.len(),
            rgba,
        }
    });
    let from = cursor.best_size(2 * POINTS);
    let at = cursor.variants()[&from].hotspot;
    let point = |v: u32| f64::from(v * POINTS) / f64::from(from);
    Native {
        size: (f64::from(POINTS), f64::from(POINTS)),
        hotspot: (point(at.x), point(at.y)),
        frames: frames.len(),
        frame_seconds,
        strips: strips.collect(),
    }
}

/// The part of the frames that is drawn on, in points: left, top, right and bottom.
fn drawn_area(n: &Native) -> Option<[f64; 4]> {
    let strip = n.strips.iter().max_by_key(|s| s.width)?;
    let frame_height = strip.height / n.frames;
    let mut area = [n.hotspot.0, n.hotspot.1, n.hotspot.0, n.hotspot.1];
    let scale = strip.width as f64 / n.size.0;
    for (i, p) in strip
        .rgba
        .chunks_exact(4)
        .enumerate()
        .filter(|p| p.1[3] > 0)
    {
        debug_assert_eq!(p.len(), 4);
        let x = (i % strip.width) as f64;
        let y = (i / strip.width % frame_height) as f64;
        area[0] = area[0].min(x / scale);
        area[1] = area[1].min(y / scale);
        area[2] = area[2].max((x + 1.0) / scale);
        area[3] = area[3].max((y + 1.0) / scale);
    }
    Some(area)
}

/// How far to move something, in whole points, for it to fit in our square.
fn shift(from: f64, to: f64) -> f64 {
    let side = f64::from(POINTS);
    if from < 0.0 {
        -from.floor()
    } else if to > side {
        side - to.ceil()
    } else {
        0.0
    }
}

/// macOS cursors have all kinds of shapes and ours are square. Most fit when the empty
/// space around them is left out; larger ones are shrunk.
pub fn from_native(n: &Native) -> Option<Cursor> {
    if n.frames == 0 || n.size.0 < 1.0 || n.size.1 < 1.0 {
        return None;
    }
    let side = f64::from(POINTS);
    let [left, top, right, bottom] = drawn_area(n)?;
    let fits = right.ceil() - left.floor() <= side && bottom.ceil() - top.floor() <= side;
    let (square, dx, dy) = match fits {
        true => (side, shift(left, right), shift(top, bottom)),
        false => (n.size.0.max(n.size.1).ceil(), 0.0, 0.0),
    };
    let mut variants = BTreeMap::new();
    for strip in &n.strips {
        let scale = strip.width as f64 / n.size.0;
        let (drawn, size) = ((square * scale).round(), (side * scale).round());
        let whole = strip.height.is_multiple_of(n.frames) && strip.height > 0;
        if !whole || drawn < 1.0 || size < 1.0 || drawn > f64::from(cursor_core::MAX_SIZE) {
            continue;
        }
        let (dx, dy) = ((dx * scale).round() as i32, (dy * scale).round() as i32);
        let frame_height = strip.height / n.frames;
        let frames = strip.rgba.chunks_exact(strip.width * frame_height * 4);
        let frames = frames.map(|rgba| {
            let mut b = Bitmap::new(drawn as u32);
            for (i, p) in rgba.chunks_exact(4).enumerate() {
                let (x, y) = (i % strip.width, i / strip.width);
                b.set(x as i32 + dx, y as i32 + dy, [p[0], p[1], p[2], p[3]]);
            }
            Arc::new(if drawn == size {
                b
            } else {
                b.resized(size as u32)
            })
        });
        let spot = |at: f64, moved: i32| {
            let at = (at * scale + f64::from(moved)) * size / drawn;
            at.round().clamp(0.0, size - 1.0) as u32
        };
        let hotspot = Hotspot {
            x: spot(n.hotspot.0, dx),
            y: spot(n.hotspot.1, dy),
        };
        let frames = frames.collect();
        variants.insert(size as u32, Variant { hotspot, frames });
    }
    let each = (n.frame_seconds * 1000.0).round().max(1.0) as u32;
    Cursor::new(vec![each; n.frames], variants).ok()
}

/// macOS wants colours multiplied by their opacity.
pub fn premultiplied(rgba: &[u8]) -> Vec<u8> {
    let of = |p: &[u8]| {
        let times = |v: u8| ((u32::from(v) * u32::from(p[3]) + 127) / 255) as u8;
        [times(p[0]), times(p[1]), times(p[2]), p[3]]
    };
    rgba.chunks_exact(4).flat_map(of).collect()
}

pub fn straight(premultiplied: &[u8]) -> Vec<u8> {
    let of = |p: &[u8]| match u32::from(p[3]) {
        0 => [0; 4],
        a => {
            let over = |v: u8| ((u32::from(v) * 255 + a / 2) / a).min(255) as u8;
            [over(p[0]), over(p[1]), over(p[2]), p[3]]
        }
    };
    premultiplied.chunks_exact(4).flat_map(of).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    const RED: [u8; 4] = [255, 0, 0, 255];

    #[test]
    fn a_cursor_survives_the_trip() {
        let mut c = Cursor::blank(64);
        c.frame_mut(64, 0).unwrap().set(10, 20, RED);
        c.set_hotspot(64, 10, 20);
        let n = to_native(&c);
        assert_eq!((n.hotspot, n.frames), ((5.0, 10.0), 1));
        assert_eq!(
            n.strips.iter().map(|s| s.width).collect::<Vec<_>>(),
            [32, 64]
        );
        let back = from_native(&n).unwrap();
        assert_eq!(back.variant(64), c.variant(64));
    }

    #[test]
    fn uneven_and_long_animations_are_evened_out() {
        assert_eq!(even_frames(&[50, 50, 50]), (vec![0, 1, 2], 0.05));
        assert_eq!(even_frames(&[100, 300]), (vec![0, 1, 1, 1], 0.1));
        let (frames, each) = even_frames(&[10; 60]);
        assert_eq!((frames.len(), frames[0], frames[23]), (24, 1, 58));
        assert!((each * 24.0 - 0.6).abs() < 1e-9);
    }

    #[test]
    fn odd_shapes_fit_in_our_square() {
        // Taller than ours, but drawn on near the bottom only.
        let mut rgba = vec![0; 28 * 40 * 4];
        let at = (35 * 28 + 5) * 4;
        rgba[at..at + 4].copy_from_slice(&RED);
        let (width, height) = (28, 40);
        let mut n = Native {
            size: (28.0, 40.0),
            hotspot: (5.0, 35.0),
            frames: 1,
            frame_seconds: 0.0,
            strips: vec![Strip {
                width,
                height,
                rgba,
            }],
        };
        let c = from_native(&n).unwrap();
        let v = c.variant(32).unwrap();
        assert_eq!((v.hotspot.x, v.hotspot.y), (5, 31));
        assert_eq!(v.frames[0].get(5, 31), Some(RED));
        // Drawn on all over: shrunk instead.
        n.strips[0].rgba = RED.repeat(28 * 40);
        let c = from_native(&n).unwrap();
        assert_eq!(c.sizes().collect::<Vec<_>>(), [32]);
        assert_eq!(c.variant(32).unwrap().hotspot.y, 28);
    }

    #[test]
    fn opacity_is_multiplied_in_and_out() {
        let there = premultiplied(&[200, 100, 0, 128, 9, 9, 9, 0]);
        assert_eq!(there, [100, 50, 0, 128, 0, 0, 0, 0]);
        assert_eq!(straight(&there), [199, 100, 0, 128, 0, 0, 0, 0]);
    }

    #[test]
    fn no_name_is_used_twice() {
        let mut all: Vec<_> = Role::ALL.iter().flat_map(|r| names(*r)).collect();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count);
    }
}
