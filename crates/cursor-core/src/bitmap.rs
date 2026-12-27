use crate::{MAX_SIZE, Result, invalid};
use image::{ImageFormat, ImageReader, Limits, Rgba, Rgba32FImage, RgbaImage, imageops};
use std::io::Cursor as IoCursor;

/// A square RGBA image with straight (non-premultiplied) alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bitmap {
    size: u32,
    data: Vec<u8>,
}

/// A rectangle of pixels cut from a [`Bitmap`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    width: i32,
    pixels: Vec<[u8; 4]>,
}

impl Patch {
    pub fn width(&self) -> i32 {
        self.width
    }
    pub fn height(&self) -> i32 {
        self.pixels.len() as i32 / self.width
    }
    /// From rows of straight RGBA bytes. A large image is shrunk to a workable size.
    pub fn from_rgba(width: u32, height: u32, bytes: Vec<u8>) -> Option<Self> {
        let img = RgbaImage::from_raw(width, height, bytes)?;
        (width > 0 && height > 0).then(|| Self::from_image(&img))
    }
    pub(crate) fn from_image(img: &RgbaImage) -> Self {
        let edge = img.width().max(img.height());
        if edge <= Self::MAX_EDGE {
            return Self {
                width: img.width() as i32,
                pixels: img.pixels().map(|p| p.0).collect(),
            };
        }
        let shrunk = |v: u32| {
            let v = u64::from(v) * u64::from(Self::MAX_EDGE) / u64::from(edge);
            (v as u32).max(1)
        };
        Self::from_image(&resize_rgba(img, shrunk(img.width()), shrunk(img.height())))
    }
    /// Longest side of an image from elsewhere.
    pub const MAX_EDGE: u32 = 2 * MAX_SIZE;

    /// Stretched to these sides. Enlarging keeps crisp pixels, shrinking smooths.
    pub fn resized(&self, width: i32, height: i32) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let (w, h) = (self.width, self.height());
        if width < w || height < h {
            let bytes = self.pixels.concat();
            let img = RgbaImage::from_raw(w as u32, h as u32, bytes).expect("whole rows");
            return Self::from_image(&resize_rgba(&img, width as u32, height as u32));
        }
        let from = |x: i32, y: i32| self.pixels[(y * h / height * w + x * w / width) as usize];
        let rows = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
        Self {
            width,
            pixels: rows.map(|(x, y)| from(x, y)).collect(),
        }
    }
    /// Mirrored left to right, or top to bottom.
    pub fn flipped(&self, horizontal: bool) -> Self {
        let rows = self.pixels.chunks(self.width as usize);
        let pixels = if horizontal {
            rows.flat_map(|r| r.iter().rev()).copied().collect()
        } else {
            rows.rev().flatten().copied().collect()
        };
        Self {
            width: self.width,
            pixels,
        }
    }
}

impl Bitmap {
    pub fn new(size: u32) -> Self {
        let size = size.clamp(1, MAX_SIZE);
        Self {
            size,
            data: vec![0; (size * size * 4) as usize],
        }
    }

    pub fn size(&self) -> u32 {
        self.size
    }
    /// Whether nothing is drawn on it.
    pub fn is_clear(&self) -> bool {
        self.data.chunks_exact(4).all(|p| p[3] == 0)
    }
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn get(&self, x: i32, y: i32) -> Option<[u8; 4]> {
        let i = self.index(x, y)?;
        Some(self.data[i..i + 4].try_into().unwrap())
    }

    pub fn set(&mut self, x: i32, y: i32, color: [u8; 4]) {
        if let Some(i) = self.index(x, y) {
            self.data[i..i + 4].copy_from_slice(&color);
        }
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let s = self.size as i32;
        (x >= 0 && y >= 0 && x < s && y < s).then(|| ((y * s + x) * 4) as usize)
    }

    /// Place an image in the top-left of a square, keeping its pixels as they are.
    pub fn from_image(img: &RgbaImage) -> Result<Self> {
        let size = img.width().max(img.height());
        if size == 0 || size > MAX_SIZE {
            return Err(invalid("cursor", format!("unsupported image size {size}")));
        }
        let mut out = Self::new(size);
        for (x, y, p) in img.enumerate_pixels() {
            out.set(x as i32, y as i32, p.0);
        }
        Ok(out)
    }

    /// Like [`from_image`](Self::from_image), shrinking larger images to fit.
    pub fn from_image_fitted(img: &RgbaImage) -> Result<Self> {
        let longest = img.width().max(img.height());
        if longest <= MAX_SIZE {
            return Self::from_image(img);
        }
        let fit = |v: u32| ((v as u64 * MAX_SIZE as u64 / longest as u64) as u32).max(1);
        Self::from_image(&resize_rgba(img, fit(img.width()), fit(img.height())))
    }

    pub fn from_png(bytes: &[u8]) -> Result<Self> {
        Self::from_image(&decode_limited(bytes, ImageFormat::Png, MAX_SIZE)?)
    }

    pub fn to_png(&self) -> Result<Vec<u8>> {
        let mut out = IoCursor::new(Vec::new());
        self.to_image().write_to(&mut out, ImageFormat::Png)?;
        Ok(out.into_inner())
    }

    pub fn to_image(&self) -> RgbaImage {
        RgbaImage::from_raw(self.size, self.size, self.data.clone()).expect("size matches data")
    }

    /// Whole-number enlargements keep hard pixel edges; everything else is smoothed.
    pub fn resized(&self, size: u32) -> Self {
        let size = size.clamp(1, MAX_SIZE);
        if size == self.size {
            return self.clone();
        }
        let img = self.to_image();
        let img = if size.is_multiple_of(self.size) {
            imageops::resize(&img, size, size, imageops::FilterType::Nearest)
        } else {
            resize_rgba(&img, size, size)
        };
        Self {
            size,
            data: img.into_raw(),
        }
    }

    /// This drawing with the change from `old` to `new`, the same picture at another size.
    /// Only what the change covers is redrawn, so other details stay.
    pub fn with_change(&self, old: &Self, new: &Self) -> Self {
        if old.size != new.size || old == new {
            return self.clone();
        }
        let (from, to) = (new.size, self.size);
        let changed: Vec<bool> = (old.data.chunks_exact(4))
            .zip(new.data.chunks_exact(4))
            .map(|(a, b)| a != b)
            .collect();
        // Smoothing also draws on the pixels around.
        let around = if to.is_multiple_of(from) {
            0
        } else {
            from.div_ceil(2 * to)
        };
        let span = |v: u32| {
            let start = (v * from / to).saturating_sub(around);
            start..(((v + 1) * from).div_ceil(to) + around).min(from)
        };
        let scaled = new.resized(to);
        let mut out = self.clone();
        for y in 0..to {
            for x in 0..to {
                let mut rows = span(y);
                if rows.any(|sy| span(x).any(|sx| changed[(sy * from + sx) as usize])) {
                    let i = ((y * to + x) * 4) as usize;
                    out.data[i..i + 4].copy_from_slice(&scaled.data[i..i + 4]);
                }
            }
        }
        out
    }

    pub fn shifted(&self, dx: i32, dy: i32) -> Self {
        self.mapped(|x, y| (x - dx, y - dy))
    }
    pub fn flipped_horizontal(&self) -> Self {
        let last = self.size as i32 - 1;
        self.mapped(|x, y| (last - x, y))
    }
    pub fn flipped_vertical(&self) -> Self {
        let last = self.size as i32 - 1;
        self.mapped(|x, y| (x, last - y))
    }

    fn mapped(&self, source: impl Fn(i32, i32) -> (i32, i32)) -> Self {
        let mut out = Self::new(self.size);
        for y in 0..self.size as i32 {
            for x in 0..self.size as i32 {
                let (sx, sy) = source(x, y);
                if let Some(c) = self.get(sx, sy) {
                    out.set(x, y, c);
                }
            }
        }
        out
    }

    /// Copy a rectangle. Anything outside the image is transparent.
    pub fn copy_rect(&self, x: i32, y: i32, width: i32, height: i32) -> Patch {
        let (width, height) = (width.max(1), height.max(1));
        let rows = (y..y + height).flat_map(|py| (x..x + width).map(move |px| (px, py)));
        let pixels = rows.map(|(px, py)| self.get(px, py).unwrap_or_default());
        Patch {
            width,
            pixels: pixels.collect(),
        }
    }

    pub fn clear_rect(&mut self, x: i32, y: i32, width: i32, height: i32) {
        for py in y..y + height {
            for px in x..x + width {
                self.set(px, py, [0; 4]);
            }
        }
    }

    /// Put a patch on top. Its transparent pixels leave the image as it is.
    pub fn stamp(&mut self, patch: &Patch, x: i32, y: i32) {
        for (i, color) in patch.pixels.iter().enumerate() {
            let i = i as i32;
            if color[3] > 0 {
                self.set(x + i % patch.width, y + i / patch.width, *color);
            }
        }
    }

    /// Fill the connected area of the same colour.
    pub fn flood_fill(&mut self, x: i32, y: i32, color: [u8; 4]) {
        let Some(target) = self.get(x, y) else { return };
        if target == color {
            return;
        }
        let mut stack = vec![(x, y)];
        while let Some((x, y)) = stack.pop() {
            if self.get(x, y) == Some(target) {
                self.set(x, y, color);
                stack.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
            }
        }
    }

    /// Draw a line with a square brush `brush` pixels wide.
    pub fn line(&mut self, from: (i32, i32), to: (i32, i32), brush: i32, color: [u8; 4]) {
        let (mut x, mut y) = from;
        let (dx, dy) = ((to.0 - x).abs(), -(to.1 - y).abs());
        let (sx, sy) = ((to.0 - x).signum(), (to.1 - y).signum());
        let mut err = dx + dy;
        loop {
            self.dab((x, y), brush, color);
            if (x, y) == to {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    fn dab(&mut self, (x, y): (i32, i32), brush: i32, color: [u8; 4]) {
        let start = -(brush - 1) / 2;
        for by in start..start + brush {
            for bx in start..start + brush {
                self.set(x + bx, y + by, color);
            }
        }
    }

    pub fn rect(&mut self, a: (i32, i32), b: (i32, i32), brush: i32, color: [u8; 4]) {
        for (from, to) in [
            (a, (b.0, a.1)),
            ((b.0, a.1), b),
            (b, (a.0, b.1)),
            ((a.0, b.1), a),
        ] {
            self.line(from, to, brush, color);
        }
    }
}

/// Smooth resize in premultiplied space, so transparent pixels don't leave dark halos.
fn resize_rgba(img: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let premultiplied = Rgba32FImage::from_fn(img.width(), img.height(), |x, y| {
        let [r, g, b, a] = img.get_pixel(x, y).0.map(|v| v as f32 / 255.0);
        Rgba([r * a, g * a, b * a, a])
    });
    let out = imageops::resize(&premultiplied, w, h, imageops::FilterType::Triangle);
    RgbaImage::from_fn(w, h, |x, y| {
        let [r, g, b, a] = out.get_pixel(x, y).0;
        if a <= 0.0 {
            return Rgba([0; 4]);
        }
        Rgba([r / a, g / a, b / a, a].map(|v| (v * 255.0).round().clamp(0.0, 255.0) as u8))
    })
}

pub(crate) fn decode_limited(bytes: &[u8], format: ImageFormat, max: u32) -> Result<RgbaImage> {
    let mut reader = ImageReader::with_format(IoCursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(max);
    limits.max_image_height = Some(max);
    reader.limits(limits);
    Ok(reader.decode()?.into_rgba8())
}
