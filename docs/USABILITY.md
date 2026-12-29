# How the app should feel to use

What people can do in Beadpoint, and the rules its interface follows. When you change
the interface, keep to these or change this file with it.

## Principles

1. **What you see is what you get on the desktop.** The editor opens at the size the pointer
   has, previews show the real drawing, and "Apply at 48 px" says what it will do.
2. **Nothing is lost by accident.** Leaving unsaved work asks first. Each stroke is one undo
   step. Applying keeps a way back to the original cursors, and Restore uses it.
3. **Say it in plain words.** Labels name the result, not the mechanism. "Edit all sizes",
   not "Link variants". No internal terms: the code says *style* and *role*, the
   interface says *variant* and *state*.
4. **Guides never end up in the drawing.** Grid, centre marks, ruler, backdrop and previous
   frame are only shown on the canvas.
5. **Never look frozen.** Anything that may wait, such as file dialogs and the clipboard, runs
   beside the interface.
6. **Changes that reach further than the eye are visible and can be turned off**, as
   with **Edit all sizes**.

## The screens

- **Packages**: the list on the left, the selected package on the right. Right-click a package
  for its menu, with Duplicate among others. Apply here leaves the pointer size alone. The
  pointer size has its own control.
- **Editor**: states on the left, tools beside them, canvas in the middle, sizes and colours on
  the right, animation frames below.
- **Claude**: follows what Claude is doing and compares its iterations.

It has a dark and a light theme, and works from a 980 x 600 window up. A test checks that every
state is in view at that size.

## The canvas

| Action | Does |
|---|---|
| Drag | Uses the tool |
| Right-drag | Measures: distance, way, and pixels covered |
| Shift + right-drag | Erases |
| Middle-drag, scroll | Moves the view, zooms |
| `+` `-` `0`, also with Ctrl | Zoom in, out, fit |
| `1` to `9` | Tools from top to bottom. Each also has a letter |

Zooming only affects the canvas, never the whole interface. Ctrl is shown as Cmd on macOS.
F1 lists every shortcut. That list is `SHORTCUTS` in `editor.rs`: add new ones there.

**Centre marks** are arrowheads at the middle of each side. They stay in view when the sides
are not. The **ruler** measures from pixel centre to pixel centre, and "Covers" counts both ends.

## Sizes

A cursor holds a separate drawing for each size.

- **Edit all sizes** is on by default. A change at one size is carried to the others, only where
  something changed, so detail that a larger drawing has elsewhere stays. The hotspot moves too.
- The **+** menu adds a size from the closest one, from one you pick, or empty.
- An empty size turns **Edit all sizes** off, so that drawing it doesn't draw over finished sizes,
  and turns **Show a size behind** on, with the size that was open as a guide.
- A size that is still empty is left out when applying or exporting to a desktop, as it would be
  an invisible pointer. Saving keeps it.
- Right-click a size to redraw the others from it, or to remove it.

## Pasting

- Ctrl+V takes an image, an image file copied in a file manager, or pixels copied in the
  editor. If the last copy was made in the editor, that is what is pasted.
- An image lands in the middle, shrunk to fit if needed, as a selection.
- Any selection has squares around it to resize it. Corners keep the proportions, unless Shift is
  held. Sides stretch one way. Resizing always starts from the original pixels, so going smaller
  and larger again loses nothing.
- Undo and redo bring the selection back as well, so it can be adjusted further.

## Applying and restoring

- Apply in the editor also sets the pointer to the size that is open.
- On Linux, **Keep my cursors after login** in the settings sets them again at login. It is off until the
  user turns it on, and the message after applying mentions it where the desktop needs it.
- The settings say whether that worked at the last login, never just that it is on.
- States a package leaves empty use the system's own cursor.
- What a system can't do gets an explanation, never a silent failure.

## Drawing the packages

Bundled packages have a consistent look across all states. Two wishes of the owner to keep: the
Orchard hand has **no shadow**, and a cross pointer has **no dot in its centre**. What makes a good
cursor in general is in `crates/cursor-mcp/src/guide.md`, which is also what Claude reads.

## New versions and old helpers

- News appears as a line above the packages, with a button to act on it and one to put it aside. It never opens a
  dialog or interrupts drawing.
- What was put aside stays away until there is something newer.
- Say what the user has to do, such as restarting Claude. Version numbers alone don't help.
