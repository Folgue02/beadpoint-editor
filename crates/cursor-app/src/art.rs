//! Drawing cursors: texture cache and animation clock.

use cursor_core::{Bitmap, Cursor};
use eframe::egui::*;
use std::collections::HashMap;
use std::sync::Arc;

struct Cached {
    // Holding the bitmap keeps its address unique, and makes any edit copy it to a
    // new address. So the address alone identifies the pixels.
    _bitmap: Arc<Bitmap>,
    texture: TextureHandle,
    last_used: u64,
}

struct Picture {
    // Held to keep its address unique, as in `Cached`.
    _original: Arc<Bitmap>,
    resized: Arc<Bitmap>,
    last_used: u64,
}

#[derive(Default)]
pub struct Art {
    textures: HashMap<usize, Cached>,
    /// By the original's address and the size shown.
    pictures: HashMap<(usize, u32), Picture>,
    /// One for each theme.
    checker: HashMap<bool, TextureHandle>,
    pass: u64,
    now_ms: u64,
    animated: bool,
}

const UV: Rect = Rect {
    min: Pos2::ZERO,
    max: Pos2::new(1.0, 1.0),
};

/// Ask for the next frame of an animation, at about 60 a second.
pub fn next_frame(ctx: &Context) {
    // egui takes the time it expects a frame to last off the delay, which would leave none.
    let expected = ctx.input(|i| i.predicted_dt);
    ctx.request_repaint_after_secs(expected + 0.016);
}

impl Art {
    pub fn begin(&mut self, ctx: &Context) {
        self.pass += 1;
        self.now_ms = (ctx.input(|i| i.time) * 1000.0) as u64;
        self.animated = false;
        let pass = self.pass;
        self.textures.retain(|_, c| c.last_used + 60 > pass);
        self.pictures.retain(|_, c| c.last_used + 60 > pass);
    }
    pub fn end(&self, ctx: &Context) {
        if self.animated {
            next_frame(ctx);
        }
    }

    pub fn bitmap(&mut self, p: &Painter, bitmap: &Arc<Bitmap>, rect: Rect, tint: Color32) {
        let entry = self
            .textures
            .entry(Arc::as_ptr(bitmap) as usize)
            .or_insert_with(|| {
                let s = bitmap.size() as usize;
                // Crisp pixels when enlarged, but smooth when shrunk to a thumbnail.
                let options = TextureOptions {
                    minification: TextureFilter::Linear,
                    ..TextureOptions::NEAREST
                };
                let image = ColorImage::from_rgba_unmultiplied([s, s], bitmap.data());
                Cached {
                    _bitmap: bitmap.clone(),
                    texture: p.ctx().load_texture("cursor", image, options),
                    last_used: 0,
                }
            });
        entry.last_used = self.pass;
        p.image(entry.texture.id(), rect, UV, tint);
    }

    /// The current animation frame, filling `rect`.
    pub fn cursor(&mut self, p: &Painter, cursor: &Cursor, rect: Rect) {
        let size = cursor.best_size((rect.width() * p.ctx().pixels_per_point()).round() as u32);
        self.animated |= cursor.is_animated();
        if let Some(b) = cursor.frame(size, cursor.frame_at(self.now_ms)) {
            self.bitmap(p, b, rect, Color32::WHITE);
        }
    }

    /// Centred at its own size, so its pixels stay even. At most `max` points.
    pub fn cursor_in(&mut self, p: &Painter, cursor: &Cursor, tile: Rect, max: u32) {
        let size = cursor.sizes().filter(|s| *s <= max).max().unwrap_or(max);
        let at = Rect::from_center_size(tile.center().round(), Vec2::splat(size as f32));
        self.cursor(p, cursor, at);
    }

    /// Stand in for the mouse pointer, hotspot under `at`, at real desktop size.
    pub fn as_pointer(&mut self, ctx: &Context, cursor: &Cursor, at: Pos2, pixels: u32) {
        ctx.set_cursor_icon(CursorIcon::None);
        let ppp = ctx.pixels_per_point();
        let size = cursor.best_size(pixels);
        let hotspot = cursor.variants()[&size].hotspot.scaled(size, pixels);
        let min = at - vec2(hotspot.x as f32, hotspot.y as f32) / ppp;
        let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::new("fake_pointer")));
        self.cursor(
            &painter,
            cursor,
            Rect::from_min_size(min, Vec2::splat(pixels as f32 / ppp)),
        );
    }

    /// A picture of any size, resampled well for the space it gets.
    pub fn picture(&mut self, p: &Painter, picture: &Arc<Bitmap>, rect: Rect) {
        let pixels = (rect.width() * p.ctx().pixels_per_point()).round() as u32;
        let key = (Arc::as_ptr(picture) as usize, pixels);
        let entry = self.pictures.entry(key).or_insert_with(|| Picture {
            _original: picture.clone(),
            resized: Arc::new(picture.resized(pixels)),
            last_used: 0,
        });
        entry.last_used = self.pass;
        let resized = entry.resized.clone();
        self.bitmap(p, &resized, rect, Color32::WHITE);
    }

    pub fn checker(&mut self, p: &Painter, rect: Rect) {
        self.checker_sized(p, rect, 8.0);
    }

    /// Squares `cell` points wide, starting at the top left of `rect`.
    pub fn checker_sized(&mut self, p: &Painter, rect: Rect, cell: f32) {
        let texture = self
            .checker
            .entry(p.ctx().theme() == Theme::Dark)
            .or_insert_with(|| {
                let [a, b] = crate::style::colors(p.ctx()).checker;
                let options = TextureOptions {
                    wrap_mode: TextureWrapMode::Repeat,
                    ..TextureOptions::NEAREST
                };
                p.ctx().load_texture(
                    "checker",
                    ColorImage::new([2, 2], vec![a, b, b, a]),
                    options,
                )
            });
        let uv = Rect::from_min_size(Pos2::ZERO, rect.size() / (2.0 * cell));
        p.image(texture.id(), rect, uv, Color32::WHITE);
    }
}
