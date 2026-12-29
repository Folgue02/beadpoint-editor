# Decisions, and why

Things that look odd or were chosen between alternatives. Check here before "fixing" one.
Add an entry when you make such a choice.

## Structure

**Four crates.** `cursor-core` has formats and image operations and touches no system or
interface, so all of it is tested without a desktop. `cursor-platform` has one `Desktop` type per
system with the same methods. `cursor-app` is the interface and `cursor-mcp` is Claude's helper.

**Files are untrusted.** Packages and cursors are downloads. Every parser checks bounds and has size
limits.

**The library is written in one place.** Saves go through `Library::save`, and Claude's through
`Library::work`. The app and the helper run at the same time, and this keeps either from
overwriting the other's work without keeping it as an iteration.

**Bundled packages update themselves** unless the user changed them, by comparing fingerprints
(`bundled.rs`). One that was deleted stays gone.

**The app was called Cursor Editor up to 0.8.2.** Everything says Beadpoint now, and what people had is
carried over: `data_dir` moves the folder `CursorEditor` the first time, `Link::carry_over` moves the
connection to Claude, themes named `CursorEditor-<number>` count as ours until the next apply, and
`cursor-editor.lua` and `.conf` are kept up if the user's Hyprland configuration loads them. The Windows
installer removes the old program and shortcuts. On Windows an existing data folder keeps its old name,
because the registry points at the applied cursors in it. "Cursor" alone is avoided as a name because of
the code editor called that.

**The app and Claude's helper tell each other their versions.** They are two programs, and Claude may go on
with a helper from before an update. One that was left behind once saved packages to a folder that the app no
longer read.
- The app runs `beadpoint-mcp --about` when it starts. The version and data folder have to match.
- The app writes its version to `app-version`. The helper compares it on every call, and asks Claude to tell
  the user once per update. This reaches people who connected without the app's button.
- The helper writes its version when Claude starts it: `claude-seen` for the button, `claude-seen-extension`,
  `-code` and `-other` for the rest. Each needs different steps, which `Via::fix` has for both programs.
- Every step in `claude-activity.json` has the helper's version, so one that writes none of the above, from
  0.8.2 or before, is noticed when it does something.

Two builds of the same version look alike. Helpers from before 0.9.0 can't tell Claude anything.

**Packages in the old folder are offered, not moved.** They are copied beside the user's own and never replace
one. What was brought or left is remembered by fingerprint.

**The Windows installer keeps the helper's old name for those who had it**, as a command given to Claude Code
starts it by path.

**The app looks for new versions but installs none.** It asks GitHub for the newest published release once a
day, with the system's `curl`, which saves a network library and its certificates. It can be turned off.

**Names in code**: *role* is a cursor state, and *style* is a variant of a package.

## Interface

**egui with our own controls.** `widgets.rs` and `style.rs` hold the look. Use them instead of plain egui
buttons. egui's own keyboard zoom is off, because Ctrl and + zoom the canvas.

**No vsync.** On Wayland, a window on a hidden workspace gets no frames, and with vsync the app
would hang in the swap. Hyprland then shows "not responding". This was reproduced: a popup
after 5 seconds with vsync, none without. `App::update` limits the frame rate instead, and
`art::next_frame` makes up for egui subtracting its predicted frame time from delays. Without
that it used a whole processor core.

**File dialogs run on a thread**, for the same reason. On macOS they run on the main thread, which is
the only place it allows them.

**Right-drag measures.** It used to erase, and that moved to Shift + right-drag at the owner's
wish for a ruler.

**Ctrl+V with only an image** isn't reported by egui at all. The app sees the V key come up without
having gone down, and takes that as pasting (`PasteKeys` in `editor.rs`). It also looks at the
modifiers of the event itself, as Ctrl may be up by the end of the same frame.

**The clipboard needs `wayland-data-control`** in `arboard`. Without it images are looked for through X11.

## Sizes

**Changes are compared with the checkpoint, not the last step.** A line or selection being dragged would
otherwise leave marks in the other sizes along the way (`Document::amend_bitmap`).

**Enlarging keeps hard edges for pasted pixels, shrinking smooths.** `Bitmap::resized` smooths unless
it enlarges by a whole number.

**The editor opens at the pointer's size, not the largest.** Apply also sets the pointer's size, so
opening at the largest would give everyone a 128 px pointer.

## Linux

**Many places are written**, as there is no single setting: the `default` theme, GTK's files and
GSettings, `~/.Xresources`, KDE, and Hyprland. All are saved first and put back by Restore.

**A new theme name for every apply** (`Beadpoint-<number>`), or programs don't notice the change.

**The user's Hyprland configuration is never edited.** It sets `XCURSOR_THEME` in many setups, and Hyprland
then starts with that instead of ours. `hypr/beadpoint.lua` and `.conf` are written for people who
want to load them from their configuration by hand. Hyprland 0.57 only reads Lua.

**A helper sets the cursors again at login**, if the user turns it on. It doesn't matter what set others:
it comes after the desktop, watches GSettings for 30 seconds, puts ours back at most three times, and
ends. Nothing can stop other programs from changing cursors, and a program that stayed would argue
with what the user picks later.

**systemd first, then the autostart folder.** Several desktops run neither, so the app looks at what the
session has before it promises anything. The helper leaves a note in `XDG_RUNTIME_DIR`, which is
emptied at logout: no note after a login means that the desktop never started it, and the settings say so.

**Reloading Hyprland's configuration** keeps the pointer but gives new programs the configured
`XCURSOR_THEME` again (seen on 0.57.2). Few programs still draw the pointer themselves, so the helper
doesn't stay for that. `hyprctl eval` changes the variable without touching a file.

**Packages are built on GitHub, on its oldest Ubuntu.** A program needs a system at least as new as the one it
was built on, and one built on Arch would only run on Arch. nfpm makes all three kinds from one file.
There is no Flatpak: its sandbox keeps the app from changing the desktop's cursors.

## macOS

> Written on Linux. It compiles for macOS, but as of 27 December 2026 it has **never been run on a Mac**.
> Start with `cargo run -p cursor-platform --example mac_check`.

**Private functions.** Apple has no public way to change the system's cursors. They are looked up at
run time, so that a macOS without them gives a message instead of an app that won't start.

**The order of the arguments** of `CGSRegisterCursorWithImages` differs between published headers. We use
the order that a working program calls it with: size, hotspot, frame count, duration, images, seed.

**The pointer's scale** is 32 bits in one header and 64 in another. `Api::scale` works out which.

**The user's own cursors are kept in the window server** under names of ours. They last exactly as long as
ours do, which also tells whether ours are on in this login.

**A login helper** is the app itself with `--keep-cursors`, because macOS forgets cursors at logout.

**No code from other cursor apps.** Mousecape doesn't allow commercial use and MaCursor is under the GPL.
Only facts were taken from them: names of functions and cursors. Keep it that way.

## License

**All rights reserved, with the source to read.** That is the owner's wish: no copying and no
changes. Dependencies must therefore not be under the GPL or alike. `cargo deny check licenses` checks
it with `deny.toml`. `option-ext` is under MPL-2.0, which only covers its own files.

**Bundled packages are "Personal use only".** They were marked CC0, which allows everything and
contradicts the license.
