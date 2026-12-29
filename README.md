# Beadpoint

Draw, preview, import, export and apply cursors on Windows, Linux and macOS.

```
cargo run --release      # start the app
cargo test --workspace   # headless: opens no window, never touches your live cursors
```

On Windows, building needs the Visual Studio C++ tools and a Windows SDK. On Linux it
needs nothing beyond Rust: the app runs natively on Wayland (Hyprland included) and on
X11, and applying writes an Xcursor theme to `~/.local/share/icons`, then points the
`default` theme, GTK's settings and GSettings, `~/.Xresources` and KDE's `kcminputrc` at
it. Under Hyprland it also runs `hyprctl setcursor`. Restoring puts every one of those settings
back as it was.

Some desktops, such as Hyprland, go back to their own cursors at login. **Keep my cursors after
login**, in the settings, has the app start without a window (`beadpoint --keep-cursors`) to set
yours again. It uses a systemd user service, `beadpoint-cursors.service`, or a file in
`~/.config/autostart` where the session doesn't use systemd. It ends after 30 seconds.

On macOS (13 or later) building needs Rust and Apple's command line tools
(`xcode-select --install`). `installer/macos.sh` makes `dist/Beadpoint.app`. macOS has no
public way to change its cursors, so this uses private functions, found when the app
runs. To see whether a version of macOS still has them, without changing anything visible:

```
cargo run -p cursor-platform --example mac_check
```

macOS forgets the cursors at logout. Applying adds a login helper, the app itself with
`--keep-cursors`, as `~/Library/LaunchAgents/beadpoint.keep-cursors.plist`. Restoring
removes it. Handwriting, Alternate, Location and Person have no counterpart on macOS.

## Linux packages

GitHub runs all tests and builds them after a change to the code, or when asked to on the Actions page. The run's page then has a `.tar.gz` and packages for Arch, Debian and Fedora. To release a version, raise
`version` in `Cargo.toml` and push a tag such as `v0.9.0`: that makes a draft on the Releases page to publish.

```
sudo pacman -U beadpoint-*.pkg.tar.zst    # Arch
sudo apt install ./beadpoint_*.deb        # Debian, Ubuntu
sudo dnf install ./beadpoint-*.rpm        # Fedora
./install.sh                              # from the unpacked .tar.gz, for you alone
```

`installer/linux/build.sh` makes the same here, but what it builds only runs on systems as new as yours.
Uninstall with `sudo pacman -R beadpoint`, `sudo apt remove beadpoint`, `sudo dnf remove beadpoint` or `./install.sh --remove`.
Your packages stay in `~/.local/share/Beadpoint`. If **Keep my cursors after login** was on, a package leaves its
small file in your home folder, but it does nothing once the app is gone.

## Windows installer

GitHub builds this together with the Linux packages, and a tag puts both in the same draft release. To build it
on Windows yourself:

1. Raise `version` in `Cargo.toml`.
2. Run `powershell -ExecutionPolicy Bypass -File installer/build.ps1`. It needs [Inno Setup 6](https://jrsoftware.org/isinfo.php).
3. Share `dist/Beadpoint-<version>-setup.exe`.

Running a newer installer updates the app in place. Packages and settings are kept, also
after uninstalling. Never change `AppId` in `installer/beadpoint.iss`: it is how
Windows recognises an update.

## New versions

The app asks GitHub once a day for the newest published release and says so if there is one. It installs nothing,
and can be told not to look in the settings. So a version only reaches people once its draft is published.

After an update, both the app and Claude say so if Claude still uses the helper from before, and what to do.
Packages that such a helper saved in the folder from before the app was renamed can be brought over.

## Claude

`cargo run` builds only the app. After changing `cursor-core`, `cursor-platform` or `cursor-mcp`, run
`cargo build -p cursor-mcp` too and restart Claude, or it goes on with the old helper.

`beadpoint-mcp` is a Model Context Protocol server over standard input and output. It
works on the same library as the app, which notices its changes within a second. **Make
with Claude** in the app connects it, by adding an entry to the settings of Claude for
desktop (`crates/cursor-app/src/claude.rs`). The advice Claude reads about drawing
is in `crates/cursor-mcp/src/guide.md`. To try it on a separate folder:

```
claude mcp add cursor-test -- target/release/beadpoint-mcp --data-dir some/folder
```

Its tools can't delete packages or apply them to the desktop. Drawings are kept in
`drawings/` by a fingerprint of the cursor's pixels, so Claude can get back the SVG of
anything it drew, in any iteration.

## Code

| Crate | What it does |
|---|---|
| `cursor-core` | `.cursorpack` format, `.cur`/`.ani` and Xcursor conversion, image operations |
| `cursor-platform` | Applies cursors to the desktop (Windows registry, Linux Xcursor themes, the macOS window server) and restores the originals |
| `cursor-app` | The egui editor |
| `cursor-mcp` | `beadpoint-mcp`, which lets Claude make packages (see below) |

The packages in `assets/packages` are built into the app, which adds each to the library
once, and updates those that the user hasn't changed. After changing their drawings, run
`cargo run --release --example packages -- assets/packages`. A new package also
needs a line in `crates/cursor-app/src/bundled.rs`.

UI test screenshots are written to `target/tmp/shots`.

Packages, Claude's iterations of them (the last 30 of each, in `history/`) and the backup of your
original cursors are in `%LOCALAPPDATA%\Beadpoint` on Windows (`CursorEditor` if it was installed
before the app was renamed), `~/.local/share/Beadpoint` on Linux and
`~/Library/Application Support/Beadpoint` on macOS. Every save in the library must go
through `Library::save`, or `Library::work` for Claude's, so that neither overwrites the
other's work without keeping it as an iteration.

A `.cursorpack` is a zip with a `manifest.json`, an optional `icon.png`, and
`cursors/<state>/<size>/<frame>.png`. Further variants of the package are in
`variants/<number>/cursors/...`; the code calls these styles.

## Working on it

How the interface should behave is in [docs/USABILITY.md](docs/USABILITY.md), the reasons behind
unusual choices in [docs/DECISIONS.md](docs/DECISIONS.md), and instructions for coding agents in
[AGENTS.md](AGENTS.md).

## License

Copyright (c) 2026 Folgue02. All rights reserved. This is not open source: you may read the
source and use released builds, but not copy, change or share it. See [LICENSE](LICENSE). The
components by others that it contains are in [THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md).
Pull requests are not accepted. Problems can be reported as issues.
