use crate::{Bitmap, MAX_FRAMES, MAX_SIZE, Result, Role, STANDARD_SIZES, invalid};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The pixel that does the pointing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hotspot {
    pub x: u32,
    pub y: u32,
}

impl Hotspot {
    pub fn scaled(self, from: u32, to: u32) -> Self {
        let scale = |v: u32| (v * to / from.max(1)).min(to.saturating_sub(1));
        Self {
            x: scale(self.x),
            y: scale(self.y),
        }
    }
}

/// One cursor drawn at one size. Frames are shared so undo snapshots stay cheap.
#[derive(Clone, Debug, PartialEq)]
pub struct Variant {
    pub hotspot: Hotspot,
    pub frames: Vec<Arc<Bitmap>>,
}

impl Variant {
    pub fn resized(&self, from: u32, to: u32) -> Self {
        Self {
            hotspot: self.hotspot.scaled(from, to),
            frames: self
                .frames
                .iter()
                .map(|f| Arc::new(f.resized(to)))
                .collect(),
        }
    }
}

/// A cursor: the same animation at one or more sizes.
///
/// Invariant: there is at least one size and one frame, and every size has
/// exactly one image per entry in `durations_ms`.
#[derive(Clone, Debug, PartialEq)]
pub struct Cursor {
    durations_ms: Vec<u32>,
    variants: BTreeMap<u32, Variant>,
}

impl Cursor {
    pub fn blank(size: u32) -> Self {
        let bitmap = Bitmap::new(size);
        let variant = Variant {
            hotspot: Hotspot::default(),
            frames: vec![Arc::new(bitmap)],
        };
        Self {
            durations_ms: vec![100],
            variants: BTreeMap::from([(variant.frames[0].size(), variant)]),
        }
    }

    pub fn new(durations_ms: Vec<u32>, mut variants: BTreeMap<u32, Variant>) -> Result<Self> {
        if durations_ms.is_empty() || durations_ms.len() > MAX_FRAMES {
            return Err(invalid("cursor", "unsupported number of frames"));
        }
        if variants.is_empty() {
            return Err(invalid("cursor", "it has no images"));
        }
        for (size, v) in &mut variants {
            if *size == 0 || *size > MAX_SIZE {
                return Err(invalid("cursor", "unsupported image size"));
            }
            if v.frames.len() != durations_ms.len() || v.frames.iter().any(|f| f.size() != *size) {
                return Err(invalid("cursor", "its frames don't match"));
            }
            v.hotspot.x = v.hotspot.x.min(size - 1);
            v.hotspot.y = v.hotspot.y.min(size - 1);
        }
        let durations_ms = durations_ms
            .into_iter()
            .map(|d| d.clamp(1, 60_000))
            .collect();
        Ok(Self {
            durations_ms,
            variants,
        })
    }

    pub fn durations_ms(&self) -> &[u32] {
        &self.durations_ms
    }
    pub fn frame_count(&self) -> usize {
        self.durations_ms.len()
    }
    pub fn is_animated(&self) -> bool {
        self.frame_count() > 1
    }
    pub fn sizes(&self) -> impl Iterator<Item = u32> + '_ {
        self.variants.keys().copied()
    }
    pub fn variants(&self) -> &BTreeMap<u32, Variant> {
        &self.variants
    }
    pub fn variant(&self, size: u32) -> Option<&Variant> {
        self.variants.get(&size)
    }

    /// The best stored size for drawing at `size`: the next one up, else the largest.
    pub fn best_size(&self, size: u32) -> u32 {
        let next_up = self.variants.range(size..).next();
        *next_up
            .or(self.variants.last_key_value())
            .expect("never empty")
            .0
    }

    pub fn frame(&self, size: u32, frame: usize) -> Option<&Arc<Bitmap>> {
        self.variants.get(&size)?.frames.get(frame)
    }
    pub fn frame_mut(&mut self, size: u32, frame: usize) -> Option<&mut Bitmap> {
        self.variants
            .get_mut(&size)?
            .frames
            .get_mut(frame)
            .map(Arc::make_mut)
    }

    /// A copy with every image replaced by one of the same size.
    pub fn map_frames(&self, mut f: impl FnMut(&Arc<Bitmap>) -> Arc<Bitmap>) -> Self {
        let mut out = self.clone();
        for v in out.variants.values_mut() {
            for frame in &mut v.frames {
                let new = f(frame);
                assert_eq!(new.size(), frame.size(), "the size must stay the same");
                *frame = new;
            }
        }
        out
    }

    /// The frame showing `ms` after the animation started.
    pub fn frame_at(&self, ms: u64) -> usize {
        let total: u64 = self.durations_ms.iter().map(|d| *d as u64).sum();
        let mut left = ms % total;
        for (i, d) in self.durations_ms.iter().enumerate() {
            if left < *d as u64 {
                return i;
            }
            left -= *d as u64;
        }
        0
    }

    pub fn set_hotspot(&mut self, size: u32, x: u32, y: u32) {
        if let Some(v) = self.variants.get_mut(&size) {
            v.hotspot = Hotspot {
                x: x.min(size - 1),
                y: y.min(size - 1),
            };
        }
    }
    pub fn set_duration(&mut self, frame: usize, ms: u32) {
        if let Some(d) = self.durations_ms.get_mut(frame) {
            *d = ms.clamp(1, 60_000);
        }
    }

    /// Add a size, drawn from the closest existing one.
    pub fn add_size(&mut self, size: u32) {
        self.add_size_from(size, self.best_size(size));
    }
    /// Add a size, drawn from the one given.
    pub fn add_size_from(&mut self, size: u32, from: u32) {
        let size = size.clamp(1, MAX_SIZE);
        if let Some(v) = self.variants.get(&from)
            && !self.variants.contains_key(&size)
        {
            let v = v.resized(from, size);
            self.variants.insert(size, v);
        }
    }
    /// Add a size with nothing drawn yet. The hotspot is where the other sizes have it.
    pub fn add_empty_size(&mut self, size: u32) {
        let size = size.clamp(1, MAX_SIZE);
        if !self.variants.contains_key(&size) {
            let from = self.best_size(size);
            let variant = Variant {
                hotspot: self.variants[&from].hotspot.scaled(from, size),
                frames: vec![Arc::new(Bitmap::new(size)); self.frame_count()],
            };
            self.variants.insert(size, variant);
        }
    }
    /// Leave out the sizes that nobody has drawn, unless that is all of them.
    pub fn drop_undrawn_sizes(&mut self) {
        let drawn = |v: &Variant| v.frames.iter().any(|f| !f.is_clear());
        if self.variants.values().any(drawn) {
            self.variants.retain(|_, v| drawn(v));
        }
    }
    pub fn remove_size(&mut self, size: u32) {
        if self.variants.len() > 1 {
            self.variants.remove(&size);
        }
    }
    /// Bring what changed in one frame at `size` since `before` to the other sizes.
    pub fn carry_over(&mut self, before: &Self, size: u32, frame: usize) {
        let (Some(old), Some(new)) = (before.frame(size, frame), self.frame(size, frame).cloned())
        else {
            return;
        };
        for (other, v) in self.variants.iter_mut().filter(|(s, _)| **s != size) {
            if let Some(was) = before.frame(*other, frame) {
                v.frames[frame] = Arc::new(was.with_change(old, &new));
            }
        }
    }
    /// Move the hotspot to the same place at every size.
    pub fn set_hotspots(&mut self, size: u32, x: u32, y: u32) {
        self.set_hotspot(size, x, y);
        if let Some(hotspot) = self.variants.get(&size).map(|v| v.hotspot) {
            for (other, v) in self.variants.iter_mut().filter(|(s, _)| **s != size) {
                v.hotspot = hotspot.scaled(size, *other);
            }
        }
    }
    /// Redraw every other size from this one.
    pub fn rebuild_sizes_from(&mut self, source: u32) {
        let Some(v) = self.variants.get(&source).cloned() else {
            return;
        };
        for (size, other) in self.variants.iter_mut().filter(|(s, _)| **s != source) {
            *other = v.resized(source, *size);
        }
    }
    /// A copy that also has every size Windows commonly asks for.
    pub fn with_standard_sizes(&self) -> Self {
        let mut out = self.clone();
        for size in STANDARD_SIZES {
            if !self.variants.contains_key(&size) {
                let from = self.best_size(size);
                out.variants
                    .insert(size, self.variants[&from].resized(from, size));
            }
        }
        out
    }

    /// Copy a frame and insert the copy after it.
    pub fn duplicate_frame(&mut self, frame: usize) {
        if frame < self.frame_count() && self.frame_count() < MAX_FRAMES {
            self.durations_ms
                .insert(frame + 1, self.durations_ms[frame]);
            for v in self.variants.values_mut() {
                v.frames.insert(frame + 1, v.frames[frame].clone());
            }
        }
    }
    pub fn remove_frame(&mut self, frame: usize) {
        if self.frame_count() > 1 && frame < self.frame_count() {
            self.durations_ms.remove(frame);
            for v in self.variants.values_mut() {
                v.frames.remove(frame);
            }
        }
    }
    /// Move a frame, shifting the ones in between.
    pub fn move_frame(&mut self, from: usize, to: usize) {
        for i in from..to {
            self.swap_frames(i, i + 1);
        }
        for i in (to..from).rev() {
            self.swap_frames(i, i + 1);
        }
    }

    pub fn swap_frames(&mut self, a: usize, b: usize) {
        if a < self.frame_count() && b < self.frame_count() {
            self.durations_ms.swap(a, b);
            for v in self.variants.values_mut() {
                v.frames.swap(a, b);
            }
        }
    }
}

/// At most one cursor per role.
pub type CursorSet = BTreeMap<Role, Cursor>;

/// A version of a package's cursors, such as another colour. Users see these as
/// "variants"; in code, [`Variant`] is one size of one cursor.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    pub name: String,
    pub cursors: CursorSet,
}

/// Most styles in one package.
pub const MAX_STYLES: usize = 32;

/// A named set of cursors, in one or more styles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    pub name: String,
    pub author: String,
    pub license: String,
    /// A picture that stands for the package in lists.
    pub icon: Option<Arc<Bitmap>>,
    /// The first style, and the only one most packages have.
    pub cursors: CursorSet,
    /// Name of the first style; may be empty.
    pub style_name: String,
    /// The other styles, numbered from 1.
    pub more_styles: Vec<Style>,
}

impl Package {
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    pub fn style_count(&self) -> usize {
        1 + self.more_styles.len()
    }
    /// What to call a style. The first one doesn't need a name of its own.
    pub fn style_label(&self, style: usize) -> &str {
        let name = match style {
            0 => &self.style_name,
            _ => self.more_styles.get(style - 1).map_or("", |s| &s.name),
        };
        if name.is_empty() { "Original" } else { name }
    }
    /// The cursors of a style. One that doesn't exist gives the first.
    pub fn style(&self, style: usize) -> &CursorSet {
        let other = style.checked_sub(1).and_then(|i| self.more_styles.get(i));
        other.map_or(&self.cursors, |s| &s.cursors)
    }
    pub fn style_mut(&mut self, style: usize) -> &mut CursorSet {
        let other = style
            .checked_sub(1)
            .and_then(|i| self.more_styles.get_mut(i));
        other.map_or(&mut self.cursors, |s| &mut s.cursors)
    }
    /// Add a style at the end, and return its number.
    pub fn add_style(&mut self, name: String, cursors: CursorSet) -> usize {
        self.more_styles.push(Style { name, cursors });
        self.more_styles.len()
    }
    pub fn rename_style(&mut self, style: usize, name: String) {
        match style {
            0 => self.style_name = name,
            _ => {
                if let Some(s) = self.more_styles.get_mut(style - 1) {
                    s.name = name;
                }
            }
        }
    }
    /// Remove a style; those after it move up. The last one left always stays.
    pub fn remove_style(&mut self, style: usize) {
        if style >= self.style_count() || self.more_styles.is_empty() {
            return;
        }
        if style == 0 {
            let next = self.more_styles.remove(0);
            self.style_name = next.name;
            self.cursors = next.cursors;
        } else {
            self.more_styles.remove(style - 1);
        }
    }
    /// Just one style, as a package of its own.
    pub fn only_style(&self, style: usize) -> Self {
        let name = if self.style_count() > 1 {
            format!("{} - {}", self.name, self.style_label(style))
        } else {
            self.name.clone()
        };
        Self {
            name,
            author: self.author.clone(),
            license: self.license.clone(),
            icon: self.icon.clone(),
            cursors: self.style(style).clone(),
            ..Self::default()
        }
    }
}
