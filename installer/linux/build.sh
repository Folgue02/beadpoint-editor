#!/usr/bin/env bash
# Builds what is given out for Linux, into dist/linux: a .tar.gz with an install script, and
# packages for Arch, Debian and Fedora if nfpm is there (https://nfpm.goreleaser.com).
#
#   installer/linux/build.sh            builds the programs first
#   installer/linux/build.sh <folder>   packs the programs in that folder as they are
#
# Programs only run on systems as new as the one they were built on, so what is released
# comes from GitHub, which uses an old Ubuntu: see .github/workflows/packages.yml.
set -euo pipefail
cd "$(dirname "$0")/../.."

programs=${1:-}
if [ -z "$programs" ]; then
    # Kindly: the computer stays usable meanwhile.
    nice -n 19 cargo build --release --locked -p cursor-app -p cursor-mcp
    programs=${CARGO_TARGET_DIR:-target}/release
fi

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
export VERSION
rm -rf ./dist/linux
root=dist/linux/root
mkdir -p "$root"

# As it goes in /usr, or in ~/.local.
for program in beadpoint beadpoint-mcp; do
    install -Dm755 "$programs/$program" "$root/bin/$program"
    strip "$root/bin/$program"
done
install -Dm644 installer/linux/beadpoint.desktop "$root/share/applications/beadpoint.desktop"
for icon in assets/icons/*.png; do
    size=$(basename "$icon" .png)
    install -Dm644 "$icon" "$root/share/icons/hicolor/${size}x$size/apps/beadpoint.png"
done
install -Dm644 assets/icon.svg "$root/share/icons/hicolor/scalable/apps/beadpoint.svg"
install -Dm644 -t "$root/share/doc/beadpoint" LICENSE THIRD_PARTY_LICENSES.md

name=beadpoint-$VERSION-linux-x86_64
install -m755 installer/linux/install.sh "$root/install.sh"
tar -C dist/linux --owner=0 --group=0 --transform "s|^root|$name|" \
    -czf "dist/linux/$name.tar.gz" root
rm ./dist/linux/root/install.sh

if command -v nfpm >/dev/null; then
    for kind in archlinux deb rpm; do
        nfpm package --config installer/linux/nfpm.yaml --packager "$kind" --target dist/linux/
    done
else
    echo "nfpm isn't installed, so only the .tar.gz was made."
fi
rm -r ./dist/linux/root
ls -lh dist/linux
