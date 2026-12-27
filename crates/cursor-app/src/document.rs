//! The package being edited, with undo.

use cursor_core::{Bitmap, Cursor, CursorSet, Package, Role};
use std::path::PathBuf;
use std::sync::Arc;

const MAX_UNDO: usize = 200;

/// Cursors as they were.
struct Step {
    style: usize,
    /// The one that was being edited.
    role: Role,
    cursors: Vec<(Role, Option<Cursor>)>,
}

pub struct Document {
    pub package: Package,
    /// Its file in the library, once saved.
    pub path: Option<PathBuf>,
    pub dirty: bool,
    /// Which of the package's styles is being edited.
    style: usize,
    pub role: Role,
    pub size: u32,
    pub frame: usize,
    /// Whether drawing at one size also changes the others.
    pub all_sizes: bool,
    undo: Vec<Step>,
    redo: Vec<Step>,
}

impl Document {
    pub fn new(package: Package, path: Option<PathBuf>) -> Self {
        let role = Role::BY_USE
            .into_iter()
            .find(|r| package.cursors.contains_key(r))
            .unwrap_or(Role::Arrow);
        let mut doc = Self {
            package,
            path,
            dirty: false,
            style: 0,
            role,
            size: 32,
            frame: 0,
            all_sizes: true,
            undo: Vec::new(),
            redo: Vec::new(),
        };
        doc.select(role);
        doc
    }

    /// Show a newer edition of the same package, staying at the same place in it.
    pub fn replace(&mut self, package: Package) {
        let mut new = Self::new(package, self.path.take());
        new.select_style(self.style);
        new.role = self.role;
        (new.size, new.frame) = (self.size, self.frame);
        new.all_sizes = self.all_sizes;
        new.fix_selection();
        *self = new;
    }

    pub fn blank() -> Self {
        let mut package = Package::named("Untitled");
        package.cursors.insert(Role::Arrow, Cursor::blank(32));
        Self::new(package, None)
    }

    pub fn style(&self) -> usize {
        self.style
    }
    pub fn select_style(&mut self, style: usize) {
        self.style = style.min(self.package.style_count() - 1);
        self.frame = 0;
        self.fix_selection();
    }
    /// Add a style and start editing it.
    pub fn add_style(&mut self, name: String, cursors: CursorSet) {
        let added = self.package.add_style(name, cursors);
        self.dirty = true;
        self.select_style(added);
    }
    pub fn remove_style(&mut self) {
        let gone = self.style;
        self.package.remove_style(gone);
        // Its steps can't be undone any more, and later styles have moved up.
        for steps in [&mut self.undo, &mut self.redo] {
            steps.retain(|s| s.style != gone);
            for s in steps.iter_mut().filter(|s| s.style > gone) {
                s.style -= 1;
            }
        }
        self.dirty = true;
        self.select_style(gone);
    }

    /// The cursors of the style being edited.
    pub fn cursors(&self) -> &CursorSet {
        self.package.style(self.style)
    }
    pub fn cursor(&self) -> Option<&Cursor> {
        self.cursors().get(&self.role)
    }
    pub fn bitmap(&self) -> Option<&Arc<Bitmap>> {
        self.cursor()?.frame(self.size, self.frame)
    }

    pub fn select(&mut self, role: Role) {
        self.role = role;
        self.frame = 0;
        self.fix_selection();
    }

    /// Show the drawing that is used at this size.
    pub fn open_size(&mut self, size: u32) {
        self.size = size;
        self.fix_selection();
    }

    /// Make sure the selected size and frame exist.
    fn fix_selection(&mut self) {
        let Some(c) = self.package.style(self.style).get(&self.role) else {
            return;
        };
        self.size = c.best_size(self.size);
        self.frame = self.frame.min(c.frame_count() - 1);
    }

    /// Record the selected cursor so the change about to be made can be undone.
    pub fn checkpoint(&mut self) {
        self.remember(vec![(self.role, self.cursor().cloned())]);
    }
    fn remember(&mut self, cursors: Vec<(Role, Option<Cursor>)>) {
        let (style, role) = (self.style, self.role);
        self.undo.push(Step {
            style,
            role,
            cursors,
        });
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.dirty = true;
    }

    /// An undoable change to the selected cursor.
    pub fn change(&mut self, f: impl FnOnce(&mut Cursor)) {
        if self.cursor().is_some() {
            self.checkpoint();
            self.amend(f);
        }
    }
    /// Change the cursor as part of the last checkpoint, such as mid-stroke.
    pub fn amend(&mut self, f: impl FnOnce(&mut Cursor)) {
        if let Some(c) = self.package.style_mut(self.style).get_mut(&self.role) {
            f(c);
        }
        self.fix_selection();
    }
    pub fn amend_bitmap(&mut self, f: impl FnOnce(&mut Bitmap)) {
        let (size, frame) = (self.size, self.frame);
        self.amend(|c| {
            if let Some(b) = c.frame_mut(size, frame) {
                f(b);
            }
        });
        if !self.all_sizes {
            return;
        }
        // Compared with the checkpoint, not the last step, so that a line or selection
        // dragged about leaves no trace where it only passed.
        let (role, style) = (self.role, self.style);
        let Some(step) = self.undo.last().filter(|s| s.style == style) else {
            return;
        };
        let before = step.cursors.iter().find(|(r, _)| *r == role);
        if let Some((_, Some(before))) = before
            && let Some(c) = self.package.style_mut(style).get_mut(&role)
        {
            c.carry_over(before, size, frame);
        }
    }
    /// Move the hotspot as part of the last checkpoint.
    pub fn amend_hotspot(&mut self, x: u32, y: u32) {
        let (size, all) = (self.size, self.all_sizes);
        self.amend(|c| match all {
            true => c.set_hotspots(size, x, y),
            false => c.set_hotspot(size, x, y),
        });
    }
    pub fn change_bitmap(&mut self, f: impl FnOnce(&mut Bitmap)) {
        self.checkpoint();
        self.amend_bitmap(f);
    }

    /// Replace every cursor of this style, as one undoable change.
    pub fn set_cursors(&mut self, new: CursorSet) {
        let old = self.cursors();
        let before = Role::ALL.map(|r| (r, old.get(&r).cloned()));
        self.remember(before.into());
        *self.package.style_mut(self.style) = new;
        self.fix_selection();
    }

    pub fn set_cursor(&mut self, cursor: Option<Cursor>) {
        self.checkpoint();
        self.put(self.role, cursor);
    }
    fn put(&mut self, role: Role, cursor: Option<Cursor>) -> Option<Cursor> {
        let cursors = self.package.style_mut(self.style);
        let old = match cursor {
            Some(c) => cursors.insert(role, c),
            None => cursors.remove(&role),
        };
        self.fix_selection();
        old
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn undo(&mut self) {
        if let Some(step) = self.undo.pop() {
            let back = self.swap_in(step);
            self.redo.push(back);
        }
    }
    pub fn redo(&mut self) {
        if let Some(step) = self.redo.pop() {
            let back = self.swap_in(step);
            self.undo.push(back);
        }
    }
    /// Put a step's cursors back, returning the step that reverses that.
    fn swap_in(&mut self, mut step: Step) -> Step {
        self.dirty = true;
        self.style = step.style;
        self.role = step.role;
        for (role, cursor) in &mut step.cursors {
            *cursor = self.put(*role, cursor.take());
        }
        step
    }
}
