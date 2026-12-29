# For agents working on Beadpoint

A desktop app in Rust to draw, preview, import, export and apply mouse cursors on Windows, Linux and
macOS. Read these before changing anything:

- [README.md](README.md): building, packaging, the crates and where data is kept
- [docs/USABILITY.md](docs/USABILITY.md): how the interface should behave
- [docs/DECISIONS.md](docs/DECISIONS.md): why things are the way they are

## Commands

```
cargo run                                   # the app
cargo test --workspace                      # opens no window, never touches the live cursors
cargo fmt
cargo check --target aarch64-apple-darwin --workspace       # after changing shared code
cargo check --target x86_64-pc-windows-msvc -p cursor-app
cargo deny check licenses                   # after adding a dependency
python3 scripts/third-party.py              # the same: updates THIRD_PARTY_LICENSES.md
```

The two `check` commands need `rustup target add` once. They only compile: they can't show that
something works on that system. Say which systems you really ran it on.

## Where things are

| To change | Look in |
|---|---|
| Canvas, tools, shortcuts, sizes | `cursor-app/src/editor.rs` |
| Selecting, pasting, resizing | `cursor-app/src/selection.rs`, `clipboard.rs` |
| Undo, and carrying edits to other sizes | `cursor-app/src/document.rs` |
| Actions, dialogs, windows | `cursor-app/src/app.rs` |
| The package list | `cursor-app/src/packages.rs` |
| Buttons and colours | `cursor-app/src/widgets.rs`, `style.rs` |
| Applying on a system | `cursor-platform/src/{windows,linux,macos}.rs` |
| Keeping the cursors after login on Linux | `cursor-platform/src/linux/login.rs` |
| The settings window | `cursor-app/src/settings.rs` |
| File formats | `cursor-core/src/{cur,ani,xcursor,package}.rs` |
| Bundled packages | `cursor-core/examples/packages/`, then regenerate as in the README |
| The app's icon | `scripts/icon.py`, which writes all its files in `assets/` |
| Linux packages and the menu entry | `installer/linux/` |
| What GitHub tests and builds | `.github/workflows/packages.yml` |
| Versions of the app and Claude's helper | `cursor-platform/src/versions.rs`, `cursor-app/src/claude.rs` |
| Packages in the old folder, looking for updates | `cursor-app/src/strays.rs`, `updates.rs` |
| What Claude can do and is told | `cursor-mcp/src/tools.rs`, `guide.md` |

## Rules

- **Never touch the user's real desktop or library in tests.** Use `Desktop::pretend` and a temporary
  folder. To try the app itself on Linux, set `XDG_DATA_HOME` to a scratch folder.
- `Desktop` has the same public methods on every system. Change all of them, `unsupported.rs` too.
- Edits to pixels go through `Document::change_bitmap` or `amend_bitmap`, and to the hotspot through
  `amend_hotspot`. Otherwise undo and **Edit all sizes** miss them.
- Never block the interface. Anything that waits goes on a thread.
- Add a test in `cursor-app/tests/ui.rs` for what the user can do. It drives the real interface.
  Look at a rendered picture as well when the layout changes: `start_rendered` and `shot` there.
  Check the smallest window, 980 x 600, too.
- Words in the interface are plain and in British spelling, such as "colour" and "centre".
- Comments say why, in full sentences, and are short.
- Don't copy code from other cursor programs. See the end of DECISIONS.md.
- Never change `AppId` in `installer/beadpoint.iss`.

## State of things

- Windows: released through the installer, up to 0.8.2. Later changes compile for it but haven't been
  run on it.
- Linux: run on Hyprland. Other desktops and X11 are untried. Packages are made on GitHub.
- macOS: never run. It compiled before the settings window and the new folder name were added, and
  hasn't been compiled since. Start with `mac_check`: see DECISIONS.md. States without a counterpart there are skipped, and
  the app doesn't say so in the interface yet.
