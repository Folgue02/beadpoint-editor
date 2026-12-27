//! Turning SVG or typed-out pixels into cursors, and remembering what they came from.

use crate::{AnyError, Server};
use cursor_core::{Bitmap, Cursor, Hotspot, Role, STANDARD_SIZES, Variant};
use resvg::{tiny_skia, usvg};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

const MAX_FRAMES: usize = 60;
const MAX_SVG_BYTES: usize = 200_000;

/// One cursor as Claude describes it.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Drawing {
    pub state: Role,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub svg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixels: Option<Vec<String>>,
    /// Instead of the two above, for animated ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub frames: Vec<Frame>,
    /// In the drawing's own units.
    pub hotspot: [f32; 2],
    /// The drawing is a square this wide. Typed-out pixels set it themselves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas: Option<f32>,
    /// Gradients and shapes for every `svg` to use. Not drawn by themselves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defs: Option<String>,
    /// Colours for `pixels`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub palette: BTreeMap<char, String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub svg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixels: Option<Vec<String>>,
    #[serde(default = "default_ms")]
    pub ms: u32,
}
fn default_ms() -> u32 {
    100
}

impl Drawing {
    pub fn cursor(&self) -> Result<Cursor, AnyError> {
        self.try_cursor()
            .map_err(|e| format!("{}: {e}", self.state.key()).into())
    }

    fn try_cursor(&self) -> Result<Cursor, AnyError> {
        let single = [Frame {
            svg: self.svg.clone(),
            pixels: self.pixels.clone(),
            ms: default_ms(),
        }];
        let has_single = self.svg.is_some() || self.pixels.is_some();
        let frames = match (has_single, self.frames.is_empty()) {
            (true, true) => &single[..],
            (false, false) => &self.frames[..],
            _ => return Err("give one of svg, pixels or frames".into()),
        };
        if frames.len() > MAX_FRAMES {
            return Err(format!("at most {MAX_FRAMES} frames, please").into());
        }
        if self.hotspot.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err("the hotspot must be inside the drawing".into());
        }
        let durations = frames.iter().map(|f| f.ms).collect();
        if frames.iter().all(|f| f.pixels.is_some() && f.svg.is_none()) {
            let bitmaps: Vec<Bitmap> = frames
                .iter()
                .map(|f| self.typed(f.pixels.as_ref().expect("checked above")))
                .collect::<Result<_, _>>()?;
            let size = bitmaps[0].size();
            if bitmaps.iter().any(|b| b.size() != size) {
                return Err("every frame must have the same number of rows".into());
            }
            let v = Variant {
                hotspot: self.spot(size, size as f32)?,
                frames: bitmaps.into_iter().map(Arc::new).collect(),
            };
            let cursor = Cursor::new(durations, BTreeMap::from([(size, v)]))?;
            return Ok(cursor.with_standard_sizes());
        }
        let canvas = self.canvas.unwrap_or(32.0);
        if !(1.0..=4096.0).contains(&canvas) {
            return Err("canvas must be from 1 to 4096".into());
        }
        let trees: Vec<usvg::Tree> = frames
            .iter()
            .map(|f| match (&f.svg, &f.pixels) {
                (Some(svg), None) => self.parse(svg, canvas),
                _ => Err("every frame needs svg, or every frame needs pixels".into()),
            })
            .collect::<Result<_, _>>()?;
        let mut sizes = BTreeMap::new();
        for size in STANDARD_SIZES {
            let v = Variant {
                hotspot: self.spot(size, canvas)?,
                frames: trees.iter().map(|t| Arc::new(render(t, size))).collect(),
            };
            sizes.insert(size, v);
        }
        Ok(Cursor::new(durations, sizes)?)
    }

    fn spot(&self, size: u32, canvas: f32) -> Result<Hotspot, AnyError> {
        let [x, y] = self.hotspot;
        if x > canvas || y > canvas {
            return Err(format!("the hotspot must be inside the {canvas} wide drawing").into());
        }
        let scale = |v: f32| ((v * size as f32 / canvas) as u32).min(size - 1);
        Ok(Hotspot {
            x: scale(x),
            y: scale(y),
        })
    }

    fn parse(&self, svg: &str, canvas: f32) -> Result<usvg::Tree, AnyError> {
        let defs = self.defs.as_deref().unwrap_or_default();
        if svg.len() + defs.len() > MAX_SVG_BYTES {
            return Err("that drawing is too long".into());
        }
        if svg.contains("<svg") {
            return Err("leave out the <svg> tag: give only the shapes inside it".into());
        }
        if svg.contains("<text") || defs.contains("<text") {
            return Err("text isn't supported: draw letters as paths".into());
        }
        let whole = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" \
             xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
             viewBox=\"0 0 {canvas} {canvas}\"><defs>{defs}</defs>{svg}</svg>"
        );
        // Drawings may not read files.
        let none = usvg::Resolvers {
            image_href: usvg::ImageHrefResolver {
                resolve_data: Box::new(|_, _, _, _| None),
                resolve_string: Box::new(|_, _, _| None),
            },
        };
        Ok(usvg::Tree::from_str(
            &whole,
            &usvg::Options::default(),
            &none,
        )?)
    }

    fn typed(&self, rows: &[String]) -> Result<Bitmap, AnyError> {
        let size = rows.len();
        if !(8..=128).contains(&size) {
            return Err("pixels needs 8 to 128 rows".into());
        }
        let mut colors = BTreeMap::from([('.', [0; 4]), (' ', [0; 4])]);
        for (key, text) in &self.palette {
            colors.insert(*key, color(text)?);
        }
        let mut out = Bitmap::new(size as u32);
        for (y, row) in rows.iter().enumerate() {
            if row.chars().count() != size {
                let has = row.chars().count();
                return Err(format!("row {y} has {has} pixels, but there are {size} rows").into());
            }
            for (x, key) in row.chars().enumerate() {
                let c = colors
                    .get(&key)
                    .ok_or_else(|| format!("'{key}' in row {y} isn't in the palette"))?;
                out.set(x as i32, y as i32, *c);
            }
        }
        Ok(out)
    }
}

fn render(tree: &usvg::Tree, size: u32) -> Bitmap {
    let mut map = tiny_skia::Pixmap::new(size, size).expect("the size isn't zero");
    let scale = size as f32 / tree.size().width();
    let scale = tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(tree, scale, &mut map.as_mut());
    let mut out = Bitmap::new(size);
    for (i, p) in map.pixels().iter().enumerate() {
        let c = p.demultiply();
        let (x, y) = (i as u32 % size, i as u32 / size);
        let c = [c.red(), c.green(), c.blue(), c.alpha()];
        out.set(x as i32, y as i32, c);
    }
    out
}

/// `#rrggbb` or `#rrggbbaa`.
pub fn color(text: &str) -> Result<[u8; 4], AnyError> {
    let wrong = || format!("\"{text}\" isn't a colour like #ff8800 or #ff880080");
    let hex = text.strip_prefix('#').ok_or_else(wrong)?;
    if !matches!(hex.len(), 6 | 8) || !hex.is_ascii() {
        return Err(wrong().into());
    }
    let value = u32::from_str_radix(hex, 16).map_err(|_| wrong())?;
    let value = if hex.len() == 6 {
        value << 8 | 0xff
    } else {
        value
    };
    Ok(value.to_be_bytes())
}

// ---- remembering drawings ----

/// Identifies a cursor by its pixels, so its drawing is found again in any iteration,
/// variant or copy, and never once someone has changed it by hand (FNV-1a).
fn fingerprint(cursor: &Cursor) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for v in cursor.variants().values() {
        for byte in v.frames.iter().flat_map(|f| f.data()) {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{hash:016x}")
}

impl Server {
    pub(crate) fn remember(&self, cursor: &Cursor, drawing: &Drawing) -> Result<(), AnyError> {
        std::fs::create_dir_all(&self.drawings)?;
        let file = self.drawings.join(fingerprint(cursor) + ".json");
        Ok(std::fs::write(file, serde_json::to_vec(drawing)?)?)
    }
    pub(crate) fn drawing_of(&self, cursor: &Cursor) -> Option<Drawing> {
        let file = self.drawings.join(fingerprint(cursor) + ".json");
        serde_json::from_slice(&std::fs::read(file).ok()?).ok()
    }
}
