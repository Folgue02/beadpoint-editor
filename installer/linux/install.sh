#!/usr/bin/env bash
# Installs Beadpoint for you alone, without administrator rights.
#
#   ./install.sh            install, or update
#   ./install.sh --remove   take it out again, leaving your cursors and packages
#
# PREFIX sets another place than ~/.local.
set -euo pipefail
cd "$(dirname "$0")"
prefix=${PREFIX:-${HOME:?}/.local}
entry=share/applications/beadpoint.desktop

if [ ! -f bin/beadpoint ]; then
    echo "Run this from the unpacked beadpoint-<version>-linux-x86_64 folder." >&2
    exit 1
fi

case ${1:-} in
--remove)
    # Only the files that came with it.
    find bin share -type f | while IFS= read -r file; do
        rm -f "${prefix:?}/${file:?}"
    done
    rmdir "${prefix:?}/share/doc/beadpoint" 2>/dev/null || true
    echo "Beadpoint is removed. Your packages are still in ~/.local/share/Beadpoint."
    ;;
"")
    find bin share -type f | while IFS= read -r file; do
        mode=644
        if [ "${file%%/*}" = bin ]; then mode=755; fi
        # Put in place whole, as the old one may be running.
        install -D -m "$mode" "$file" "$prefix/$file.new"
        mv -f "$prefix/$file.new" "$prefix/$file"
    done
    # Menus don't always look in ~/.local/bin, so give them the whole path.
    sed -i "s|^Exec=.*|Exec=\"$prefix/bin/beadpoint\"|" "$prefix/$entry"
    echo "Beadpoint is installed. Look for it in your app menu, or run $prefix/bin/beadpoint."
    ;;
*)
    echo "Usage: ./install.sh [--remove]" >&2
    exit 1
    ;;
esac
# Most desktops notice by themselves.
if command -v update-desktop-database >/dev/null; then
    update-desktop-database -q "$prefix/share/applications" 2>/dev/null || true
fi
if command -v gtk-update-icon-cache >/dev/null; then
    gtk-update-icon-cache -qtf "$prefix/share/icons/hicolor" 2>/dev/null || true
fi
