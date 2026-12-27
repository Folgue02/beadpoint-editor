//! Pictures of cursors for Claude to look at.

use crate::AnyError;
use cursor_core::{Bitmap, Cursor, Role};
use image::{ImageFormat, Rgba, RgbaImage, imageops};
use std::io::Cursor as Buffer;

const BIG: u32 = 128;
const SMALL: u32 = 32;
const GAP: u32 = 8;
const COLUMNS: u32 = 4;
const GREY: Rgba<u8> = Rgba([133, 140, 148, 255]);
const HOTSPOT: Rgba<u8> = Rgba([255, 0, 80, 255]);
/// Most frames shown of an animation.
pub const SHOWN_FRAMES: usize = 16;

/// Each cursor enlarged with its hotspot marked, and at normal size on white and black.
pub fn overview(cursors: &[(Role, &Cursor)]) -> Result<Vec<u8>, AnyError> {
    let cell = (BIG + SMALL, BIG);
    grid(cursors.len(), cell, |img, i, x, y| {
        let (_, cursor) = cursors[i];
        let size = cursor.best_size(BIG);
        let v = &cursor.variants()[&size];
        fill(img, x, y, BIG, BIG, GREY);
        put(img, &v.frames[0], x, y, BIG);
        let spot = v.hotspot.scaled(size, BIG);
        mark(img, x, y, spot.x, spot.y);
        let v = &cursor.variants()[&cursor.best_size(SMALL)];
        for (n, shade) in [255, 0].into_iter().enumerate() {
            let y = y + n as u32 * (BIG / 2);
            let shade = Rgba([shade, shade, shade, 255]);
            fill(img, x + BIG, y, SMALL, BIG / 2, shade);
            put(img, &v.frames[0], x + BIG, y + (BIG / 2 - SMALL) / 2, SMALL);
        }
    })
}

/// The frames of one animation in order. Returns which were picked, too.
pub fn frames(cursor: &Cursor) -> Result<(Vec<u8>, Vec<usize>), AnyError> {
    let v = &cursor.variants()[&cursor.best_size(BIG)];
    let count = v.frames.len();
    let shown = count.min(SHOWN_FRAMES);
    let picked: Vec<usize> = (0..shown).map(|i| i * count / shown).collect();
    let png = grid(shown, (BIG, BIG), |img, i, x, y| {
        fill(img, x, y, BIG, BIG, GREY);
        put(img, &v.frames[picked[i]], x, y, BIG);
    })?;
    Ok((png, picked))
}

fn grid(
    count: usize,
    (width, height): (u32, u32),
    mut draw: impl FnMut(&mut RgbaImage, usize, u32, u32),
) -> Result<Vec<u8>, AnyError> {
    let count = count as u32;
    let (columns, rows) = (count.clamp(1, COLUMNS), count.div_ceil(COLUMNS).max(1));
    let mut img = RgbaImage::from_pixel(
        columns * (width + GAP) + GAP,
        rows * (height + GAP) + GAP,
        Rgba([60, 60, 64, 255]),
    );
    for i in 0..count {
        let x = GAP + i % COLUMNS * (width + GAP);
        let y = GAP + i / COLUMNS * (height + GAP);
        draw(&mut img, i as usize, x, y);
    }
    let mut png = Buffer::new(Vec::new());
    img.write_to(&mut png, ImageFormat::Png)?;
    Ok(png.into_inner())
}

fn fill(img: &mut RgbaImage, x: u32, y: u32, width: u32, height: u32, color: Rgba<u8>) {
    let block = RgbaImage::from_pixel(width, height, color);
    imageops::replace(img, &block, x.into(), y.into());
}
fn put(img: &mut RgbaImage, bitmap: &Bitmap, x: u32, y: u32, size: u32) {
    imageops::overlay(img, &bitmap.resized(size).to_image(), x.into(), y.into());
}
/// A small cross, open in the middle so the pixel itself shows.
fn mark(img: &mut RgbaImage, left: u32, top: u32, x: u32, y: u32) {
    for d in (-6..=6_i32).filter(|d| d.abs() > 2) {
        for (dx, dy) in [(d, 0), (0, d)] {
            let (x, y) = (x as i32 + dx, y as i32 + dy);
            if (0..BIG as i32).contains(&x) && (0..BIG as i32).contains(&y) {
                img.put_pixel(left + x as u32, top + y as u32, HOTSPOT);
            }
        }
    }
}
