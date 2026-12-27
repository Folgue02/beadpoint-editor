//! Changing the colours of a whole set of cursors at once.

use crate::{Bitmap, Cursor, CursorSet};
use std::collections::HashMap;
use std::sync::Arc;

pub type Rgb = [u8; 3];

/// Most main colours to find in a set.
const MAX_COLORS: usize = 8;

/// One of a set's main colours, and what the user wants instead.
#[derive(Clone, Debug, PartialEq)]
pub struct Swap {
    pub from: Rgb,
    /// `None` follows the overall changes.
    pub to: Option<Rgb>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Recolor {
    /// The most used colour first.
    pub swaps: Vec<Swap>,
    /// Degrees round the colour wheel.
    pub hue: f32,
    /// From -100 (grey) to 100.
    pub saturation: f32,
    /// From -100 (black) to 100 (white).
    pub brightness: f32,
}

impl Recolor {
    /// Nothing changed yet, with the main colours of `set` ready to be swapped.
    pub fn of(set: &CursorSet) -> Self {
        let swap = |from| Swap { from, to: None };
        Self {
            swaps: main_colors(set).into_iter().map(swap).collect(),
            ..Self::default()
        }
    }

    pub fn changes_nothing(&self) -> bool {
        let overall = [self.hue, self.saturation, self.brightness];
        overall == [0.0; 3] && self.swaps.iter().all(|s| self.result(s) == s.from)
    }

    /// What a main colour turns into.
    pub fn result(&self, swap: &Swap) -> Rgb {
        swap.to
            .unwrap_or_else(|| self.overall(swap.from).map(|v| v.round() as u8))
    }

    pub fn apply(&self, set: &CursorSet) -> CursorSet {
        let mut known = HashMap::new();
        let mut color = |c: Rgb| *known.entry(c).or_insert_with(|| self.color(c));
        let mut bitmap = |b: &Arc<Bitmap>| {
            let mut out = (**b).clone();
            for y in 0..b.size() as i32 {
                for x in 0..b.size() as i32 {
                    if let Some([r, g, b, a]) = b.get(x, y).filter(|c| c[3] > 0) {
                        let [r, g, b] = color([r, g, b]);
                        out.set(x, y, [r, g, b, a]);
                    }
                }
            }
            Arc::new(out)
        };
        let recolored = |c: &Cursor| c.map_frames(&mut bitmap);
        set.keys()
            .copied()
            .zip(set.values().map(recolored))
            .collect()
    }

    /// The hue, saturation and brightness changes alone.
    fn overall(&self, c: Rgb) -> [f32; 3] {
        if [self.hue, self.saturation, self.brightness] == [0.0; 3] {
            return c.map(f32::from);
        }
        let (h, s, l) = to_hsl(c);
        let more = |v: f32, percent: f32| {
            let part = percent / 100.0;
            v + part * if part > 0.0 { 1.0 - v } else { v }
        };
        // Greys have no hue to strengthen.
        let s = if s < 0.02 {
            s
        } else {
            more(s, self.saturation)
        };
        from_hsl(h + self.hue, s, more(l, self.brightness))
    }

    /// A pixel between two main colours, as on a soft edge, gets the same blend of what
    /// those two turn into. Shading around a main colour moves along with it.
    fn color(&self, c: Rgb) -> Rgb {
        let base = self.overall(c);
        let change = |s: &Swap| match s.to {
            Some(to) => sub(to.map(f32::from), self.overall(s.from)),
            None => [0.0; 3],
        };
        let p = c.map(f32::from);
        let mut nearest = (f32::MAX, [0.0; 3]);
        for (i, a) in self.swaps.iter().enumerate() {
            let from = a.from.map(f32::from);
            let direct = length(sub(p, from));
            if direct < nearest.0 {
                nearest = (direct, change(a));
            }
            for b in &self.swaps[i + 1..] {
                let along = sub(b.from.map(f32::from), from);
                let t = dot(sub(p, from), along) / dot(along, along).max(1.0);
                if !(0.0..=1.0).contains(&t) {
                    continue;
                }
                let on_line = add(from, along, t);
                let away = length(sub(p, on_line));
                if away < nearest.0 {
                    let (one, two) = (change(a), change(b));
                    nearest = (away, add(one, sub(two, one), t));
                }
            }
        }
        // Leave colours that are nothing like the main ones as they are.
        let (away, change) = nearest;
        let share = ((120.0 - away) / 60.0).clamp(0.0, 1.0);
        add(base, change, share).map(|v| v.round().clamp(0.0, 255.0) as u8)
    }
}

/// The colours that fill the most space, leaving out the blends on soft edges.
pub fn main_colors(set: &CursorSet) -> Vec<Rgb> {
    let frames: Vec<&Arc<Bitmap>> = set
        .values()
        .filter_map(|c| c.frame(c.best_size(64), 0))
        .collect();
    let mut found = count_colors(&frames, true);
    if found.is_empty() {
        found = count_colors(&frames, false);
    }
    let total: u32 = found.iter().map(|f| f.1).sum();
    let mut kept: Vec<([f32; 3], u32)> = Vec::new();
    for (color, count) in found {
        let color = color.map(f32::from);
        let differs = |o: &([f32; 3], u32)| length(sub(color, o.0)) > 48.0;
        if count * 250 >= total && kept.iter().all(differs) {
            kept.push((color, count));
        }
    }
    // What is left of soft edges lies between two other colours and fills little space.
    // Keeping one would hold those edges back when the colours around them change.
    let is_blend = |(color, count): &([f32; 3], u32)| {
        let between = |a: [f32; 3], b: [f32; 3]| {
            let along = sub(b, a);
            let t = dot(sub(*color, a), along) / dot(along, along).max(1.0);
            (0.1..=0.9).contains(&t) && length(sub(*color, add(a, along, t))) < 18.0
        };
        count * 16 < total
            && kept.iter().enumerate().any(|(i, a)| {
                let rest = &kept[i + 1..];
                rest.iter().any(|b| between(a.0, b.0))
            })
    };
    kept.iter()
        .filter(|c| !is_blend(c))
        .take(MAX_COLORS)
        .map(|(c, _)| c.map(|v| v as u8))
        .collect()
}

/// Colours by how many pixels have them, most first. `flat` counts only pixels with
/// similar ones beside them.
fn count_colors(frames: &[&Arc<Bitmap>], flat: bool) -> Vec<(Rgb, u32)> {
    // Nearly equal colours count together, under the most common of them.
    let mut groups: HashMap<Rgb, HashMap<Rgb, u32>> = HashMap::new();
    for frame in frames {
        let solid = |x, y| match frame.get(x, y) {
            Some([r, g, b, a]) if a >= 128 => Some([r, g, b]),
            _ => None,
        };
        for y in 0..frame.size() as i32 {
            for x in 0..frame.size() as i32 {
                let Some(c) = solid(x, y) else { continue };
                let similar = |(dx, dy)| {
                    solid(x + dx, y + dy)
                        .is_some_and(|o| length(sub(c.map(f32::from), o.map(f32::from))) < 20.0)
                };
                let around = [(1, 0), (-1, 0), (0, 1), (0, -1)];
                if !flat || around.into_iter().filter(|d| similar(*d)).count() >= 2 {
                    *groups
                        .entry(c.map(|v| v / 16))
                        .or_default()
                        .entry(c)
                        .or_default() += 1;
                }
            }
        }
    }
    let mut out: Vec<(Rgb, u32)> = groups
        .into_values()
        .filter_map(|g| {
            let total = g.values().sum();
            let common = g.into_iter().max_by_key(|(c, n)| (*n, *c))?;
            Some((common.0, total))
        })
        .collect();
    out.sort_by_key(|(c, n)| (std::cmp::Reverse(*n), *c));
    out
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
/// `a + b * t`
fn add(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [a[0] + b[0] * t, a[1] + b[1] * t, a[2] + b[2] * t]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn length(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

/// Hue in degrees, the others from 0 to 1.
fn to_hsl(c: Rgb) -> (f32, f32, f32) {
    let [r, g, b] = c.map(|v| f32::from(v) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let (l, range) = ((max + min) / 2.0, max - min);
    if range == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = range / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        (g - b) / range
    } else if max == g {
        (b - r) / range + 2.0
    } else {
        (r - g) / range + 4.0
    };
    (h * 60.0, s.min(1.0), l)
}
/// Channels from 0 to 255.
fn from_hsl(h: f32, s: f32, l: f32) -> [f32; 3] {
    let strength = s * l.min(1.0 - l);
    [0.0, 8.0, 4.0].map(|n: f32| {
        let k = (n + h / 30.0).rem_euclid(12.0);
        (l - strength * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Role;

    const WHITE: Rgb = [255; 3];
    const RED: Rgb = [200, 0, 0];

    /// White with a red edge, and a pixel half way between.
    fn set() -> CursorSet {
        let mut c = Cursor::blank(32);
        let b = c.frame_mut(32, 0).unwrap();
        for y in 0..20 {
            b.line((0, y), (3, y), 1, [200, 0, 0, 255]);
            b.line((4, y), (14, y), 1, [255; 4]);
        }
        b.set(20, 20, [228, 128, 128, 90]);
        c.add_size(64);
        CursorSet::from([(Role::Arrow, c)])
    }

    #[test]
    fn hsl_round_trips() {
        for c in [
            [0, 0, 0],
            WHITE,
            RED,
            [12, 200, 99],
            [90, 91, 250],
            [128; 3],
        ] {
            let (h, s, l) = to_hsl(c);
            assert_eq!(from_hsl(h, s, l).map(|v| v.round() as u8), c);
        }
    }

    #[test]
    fn swapping_a_colour_carries_its_soft_edges_along() {
        let set = set();
        let mut r = Recolor::of(&set);
        assert_eq!(
            r.swaps.iter().map(|s| s.from).collect::<Vec<_>>(),
            [WHITE, RED]
        );
        assert!(r.changes_nothing());
        assert_eq!(r.apply(&set), set);

        r.swaps[1].to = Some([0, 0, 200]);
        let out = r.apply(&set);
        let at = |x, y| out[&Role::Arrow].frame(32, 0).unwrap().get(x, y).unwrap();
        assert_eq!(at(1, 5), [0, 0, 200, 255]);
        assert_eq!(at(8, 5), [255; 4]);
        // Half white and half blue now, as see-through as before.
        let [red, green, blue, alpha] = at(20, 20);
        assert!(
            (126..=130).contains(&red) && (126..=130).contains(&green),
            "{red} {green}"
        );
        assert!((226..=230).contains(&blue) && alpha == 90, "{blue} {alpha}");
        assert_eq!(at(30, 30), [0; 4]);
        assert_eq!(out[&Role::Arrow].sizes().count(), 2);
    }

    #[test]
    fn blends_on_edges_are_not_main_colours() {
        let mut set = set();
        let b = set.get_mut(&Role::Arrow).unwrap().frame_mut(32, 0).unwrap();
        // A straight edge blended over two pixels.
        b.line((4, 0), (4, 4), 1, [228, 128, 128, 255]);
        b.line((5, 0), (5, 4), 1, [228, 128, 128, 255]);
        set.get_mut(&Role::Arrow).unwrap().remove_size(64);
        assert_eq!(main_colors(&set), [WHITE, RED]);
    }

    #[test]
    fn overall_changes_and_swaps_work_together() {
        let set = set();
        let mut r = Recolor::of(&set);
        r.hue = 120.0;
        assert_eq!(r.result(&r.swaps[1]), [0, 200, 0]);
        // White has no hue, but can be given a colour of its own, which stays exact.
        assert_eq!(r.result(&r.swaps[0]), WHITE);
        r.swaps[0].to = Some([10, 20, 30]);
        let out = r.apply(&set);
        let frame = out[&Role::Arrow].frame(32, 0).unwrap();
        assert_eq!(frame.get(8, 5), Some([10, 20, 30, 255]));
        assert_eq!(frame.get(1, 5), Some([0, 200, 0, 255]));
        r.swaps[0].to = None;
        r.saturation = -100.0;
        assert_eq!(r.result(&r.swaps[1]), [100; 3]);
        r.brightness = 100.0;
        assert_eq!(r.result(&r.swaps[1]), WHITE);
    }
}
