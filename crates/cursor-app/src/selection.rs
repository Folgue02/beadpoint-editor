//! The selected area, and pixels being moved or pasted.

use crate::document::Document;
use cursor_core::{Bitmap, bitmap::Patch};
use std::sync::Arc;

/// Pixel rectangle: left, top, width, height.
pub type Area = (i32, i32, i32, i32);

/// A handle on the edge of the selection: which way it is from the middle.
pub type Handle = (i32, i32);

/// Pixels lifted off the image. They stay whole while dragged over other pixels or
/// past the edge, until something else changes the image.
#[derive(Clone)]
struct Floating {
    /// As they were before any resizing, which always starts from these.
    source: Arc<Patch>,
    patch: Arc<Patch>,
    under: Arc<Bitmap>,
    /// The image as we last left it. Any other image means the user moved on.
    result: Arc<Bitmap>,
}

/// The selection as it was with a certain image, to go back to with undo and redo.
struct Moment {
    image: Arc<Bitmap>,
    area: Option<Area>,
    floating: Option<Floating>,
}
const MOMENTS: usize = 50;

#[derive(Default)]
pub struct Selection {
    area: Option<Area>,
    floating: Option<Floating>,
    copied: Option<(Patch, (i32, i32))>,
    moments: Vec<Moment>,
}

/// The area after dragging a handle this far. `keep` holds a corner to the proportions.
pub fn resized(area: Area, handle: Handle, by: (i32, i32), keep: bool, max: i32) -> Area {
    let (x, y, w, h) = area;
    let mut new_w = (w + handle.0 * by.0).clamp(1, max);
    let mut new_h = (h + handle.1 * by.1).clamp(1, max);
    if keep && handle.0 != 0 && handle.1 != 0 {
        let (across, down) = (new_w as f32 / w as f32, new_h as f32 / h as f32);
        // Whichever way it was dragged furthest leads.
        let scale = match (across - 1.0).abs() > (down - 1.0).abs() {
            true => across,
            false => down,
        };
        let scale = scale.min(max as f32 / w.max(h) as f32);
        let side = |v: i32| ((v as f32 * scale).round() as i32).max(1);
        (new_w, new_h) = (side(w), side(h));
    }
    // The opposite side stays where it is.
    let start = |at: i32, old: i32, new: i32, way: i32| if way < 0 { at + old - new } else { at };
    (
        start(x, w, new_w, handle.0),
        start(y, h, new_h, handle.1),
        new_w,
        new_h,
    )
}

impl Selection {
    /// The selection, unless it is entirely off the current image.
    pub fn area(&self, doc: &Document) -> Option<Area> {
        let size = doc.bitmap()?.size() as i32;
        self.area
            .filter(|(x, y, w, h)| *x < size && *y < size && x + w > 0 && y + h > 0)
    }

    pub fn clear(&mut self) {
        self.area = None;
        self.floating = None;
        self.moments.clear();
    }

    /// Note how things are, so that undo can bring them back.
    fn remember(&mut self, image: &Arc<Bitmap>) {
        self.moments.retain(|m| !Arc::ptr_eq(&m.image, image));
        if self.moments.len() == MOMENTS {
            self.moments.remove(0);
        }
        self.moments.push(Moment {
            image: image.clone(),
            area: self.area,
            floating: self.floating.clone(),
        });
    }

    /// Follow the image after an undo, a redo or any other change from elsewhere.
    pub fn follow(&mut self, doc: &Document) {
        if self.moments.is_empty() || self.live(doc).is_some() {
            return;
        }
        if let Some(f) = self.floating.clone() {
            self.remember(&f.result);
            self.floating = None;
        }
        let Some(image) = doc.bitmap() else { return };
        if let Some(m) = self.moments.iter().find(|m| Arc::ptr_eq(&m.image, image)) {
            (self.area, self.floating) = (m.area, m.floating.clone());
        }
    }

    /// Select everything between two corners, kept inside the image.
    pub fn drag_out(&mut self, doc: &Document, a: (i32, i32), b: (i32, i32)) {
        self.clear();
        let Some(bitmap) = doc.bitmap() else { return };
        let last = bitmap.size() as i32 - 1;
        let (x0, y0) = (a.0.min(b.0).max(0), a.1.min(b.1).max(0));
        let (x1, y1) = (a.0.max(b.0).min(last), a.1.max(b.1).min(last));
        if x0 <= x1 && y0 <= y1 {
            self.area = Some((x0, y0, x1 - x0 + 1, y1 - y0 + 1));
        }
    }

    pub fn select_all(&mut self, doc: &Document) {
        self.drag_out(doc, (0, 0), (i32::MAX, i32::MAX));
    }

    pub fn contains(&self, doc: &Document, (px, py): (i32, i32)) -> bool {
        self.area(doc)
            .is_some_and(|(x, y, w, h)| px >= x && py >= y && px < x + w && py < y + h)
    }

    /// Copy the selection, or the whole image if nothing is selected.
    pub fn copy(&mut self, doc: &Document) -> bool {
        let Some(bitmap) = doc.bitmap() else {
            return false;
        };
        let size = bitmap.size() as i32;
        let (x, y, w, h) = self.area(doc).unwrap_or((0, 0, size, size));
        let patch = match self.live(doc) {
            // Includes any part currently hanging over the edge.
            Some(f) => (*f.patch).clone(),
            None => bitmap.copy_rect(x, y, w, h),
        };
        self.copied = Some((patch, (x, y)));
        true
    }

    /// Make the selection transparent.
    pub fn delete(&mut self, doc: &mut Document) {
        let Some((x, y, w, h)) = self.area(doc) else {
            return;
        };
        let under = self.live(doc).map(|f| (*f.under).clone());
        doc.change_bitmap(|b| match under {
            Some(under) => *b = under,
            None => b.clear_rect(x, y, w, h),
        });
        self.floating = None;
    }

    pub fn cut(&mut self, doc: &mut Document) -> bool {
        let copied = self.copy(doc);
        if copied {
            if self.area(doc).is_none() {
                self.select_all(doc);
            }
            self.delete(doc);
        }
        copied
    }

    /// Paste where it was copied from, as a selection ready to be moved.
    pub fn paste(&mut self, doc: &mut Document) -> bool {
        let (Some((patch, at)), Some(under)) = (self.copied.clone(), doc.bitmap()) else {
            return false;
        };
        let (w, h) = (patch.width(), patch.height());
        // Bring it into view if this image is smaller than the one it came from.
        let size = under.size() as i32;
        let fit = |at: i32, len: i32| at.min(size - len).max(0);
        self.float(doc, patch, (fit(at.0, w), fit(at.1, h), w, h));
        true
    }

    /// Put an image from elsewhere in the middle, shrunk to fit if it is too large.
    pub fn insert(&mut self, doc: &mut Document, image: Patch) -> bool {
        let Some(size) = doc.bitmap().map(|b| b.size() as i32) else {
            return false;
        };
        let (w, h) = (image.width(), image.height());
        let edge = w.max(h).max(size);
        let side = |v: i32| (v * size / edge).max(1);
        let (w, h) = (side(w), side(h));
        self.float(doc, image, ((size - w) / 2, (size - h) / 2, w, h));
        true
    }

    /// Lay pixels over the image, filling an area. Records one undo step.
    fn float(&mut self, doc: &mut Document, source: Patch, area: Area) {
        let Some(under) = doc.bitmap().cloned() else {
            return;
        };
        self.remember(&under);
        doc.checkpoint();
        let source = Arc::new(source);
        self.area = Some(area);
        self.floating = Some(Floating {
            patch: fitted(&source, area),
            source,
            result: under.clone(),
            under,
        });
        self.stamp(doc);
    }

    /// Lift the selected pixels so they can move. Records one undo step.
    pub fn lift(&mut self, doc: &mut Document) {
        let Some((x, y, w, h)) = self.area(doc) else {
            return;
        };
        let live = self.live(doc).is_some();
        let Some(bitmap) = doc.bitmap().cloned() else {
            return;
        };
        self.remember(&bitmap);
        doc.checkpoint();
        if !live {
            let patch = Arc::new(bitmap.copy_rect(x, y, w, h));
            let mut under = (*bitmap).clone();
            under.clear_rect(x, y, w, h);
            self.floating = Some(Floating {
                source: patch.clone(),
                patch,
                under: Arc::new(under),
                result: bitmap,
            });
        }
    }

    /// Put lifted pixels with their top-left corner here.
    pub fn move_to(&mut self, doc: &mut Document, x: i32, y: i32) {
        if let Some(area) = &mut self.area
            && self.floating.is_some()
        {
            (area.0, area.1) = (x, y);
            self.stamp(doc);
        }
    }

    /// Stretch lifted pixels over this area.
    pub fn resize_to(&mut self, doc: &mut Document, area: Area) {
        if let Some(f) = &mut self.floating
            && self.area != Some(area)
        {
            f.patch = fitted(&f.source, area);
            self.area = Some(area);
            self.stamp(doc);
        }
    }

    pub fn nudge(&mut self, doc: &mut Document, dx: i32, dy: i32) {
        if let Some((x, y, ..)) = self.area(doc) {
            self.lift(doc);
            self.move_to(doc, x + dx, y + dy);
        }
    }

    /// Mirror the selected pixels in place.
    pub fn flip(&mut self, doc: &mut Document, horizontal: bool) {
        self.lift(doc);
        if let Some(f) = &mut self.floating {
            f.source = Arc::new(f.source.flipped(horizontal));
            f.patch = Arc::new(f.patch.flipped(horizontal));
            self.stamp(doc);
        }
    }

    fn live(&self, doc: &Document) -> Option<&Floating> {
        let bitmap = doc.bitmap()?;
        self.floating
            .as_ref()
            .filter(|f| Arc::ptr_eq(&f.result, bitmap))
    }

    fn stamp(&mut self, doc: &mut Document) {
        let (Some(f), Some((x, y, ..))) = (&mut self.floating, self.area) else {
            return;
        };
        let mut next = (*f.under).clone();
        next.stamp(&f.patch, x, y);
        doc.amend_bitmap(|b| *b = next);
        if let Some(bitmap) = doc.bitmap() {
            f.result = bitmap.clone();
        }
    }
}

fn fitted(source: &Arc<Patch>, (_, _, w, h): Area) -> Arc<Patch> {
    match (source.width(), source.height()) == (w, h) {
        true => source.clone(),
        false => Arc::new(source.resized(w, h)),
    }
}

#[cfg(test)]
mod tests {
    use super::resized;

    #[test]
    fn handles_resize_from_the_other_side() {
        let area = (10, 10, 20, 10);
        assert_eq!(resized(area, (1, 0), (5, 9), true, 99), (10, 10, 25, 10));
        assert_eq!(resized(area, (-1, 0), (5, 9), true, 99), (15, 10, 15, 10));
        // Corners keep the proportions, unless told not to.
        assert_eq!(resized(area, (1, 1), (20, 2), true, 99), (10, 10, 40, 20));
        assert_eq!(resized(area, (-1, -1), (10, 0), true, 99), (20, 15, 10, 5));
        assert_eq!(resized(area, (1, 1), (20, 2), false, 99), (10, 10, 40, 12));
        // It never turns inside out or grows without end.
        assert_eq!(resized(area, (1, 0), (-90, 0), true, 99), (10, 10, 1, 10));
        assert_eq!(resized(area, (1, 1), (900, 0), true, 60), (10, 10, 60, 30));
    }
}
