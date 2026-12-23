#!/usr/bin/env bash
# Make the .deb and .tar.gz: packaging/linux/package.sh PROGRAM NOTICES.html OUTPUT_FOLDER
# The program runs on systems at least as new as the one it was built on.
set -euo pipefail
program=$(realpath "$1") notices=$(realpath "$2")
mkdir -p "$3"
out=$(realpath "$3")
cd "$(dirname "$0")/../.."
version=$("$program" --version | cut -d' ' -f2)
case $(uname -m) in
    x86_64) deb=amd64 arch=x64 ;;
    aarch64) deb=arm64 arch=arm64 ;;
    *) echo "unknown processor $(uname -m)" >&2; exit 1 ;;
esac
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Any Linux: a folder to run from anywhere.
name=RuScore-$version-linux-$arch
install -Dm755 -s "$program" "$work/$name/ruscore"
install -m644 packaging/README.txt "$work/$name/README.txt"
install -m644 LICENSE "$work/$name/LICENSE.txt"
install -m644 "$notices" "$work/$name/THIRD-PARTY-LICENSES.html"
install -m644 crates/ruscore/assets/icon.svg "$work/$name/ruscore.svg"
install -m644 packaging/linux/ruscore.desktop "$work/$name/ruscore.desktop"
tar -C "$work" --owner=0 --group=0 -czf "$out/$name.tar.gz" "$name"

# Ubuntu, Debian, Mint and relatives.
root=$work/root
install -Dm755 "$work/$name/ruscore" "$root/usr/bin/ruscore"
install -Dm644 packaging/linux/ruscore.desktop "$root/usr/share/applications/ruscore.desktop"
install -Dm644 packaging/linux/ruscore-mime.xml "$root/usr/share/mime/packages/ruscore.xml"
install -Dm644 crates/ruscore/assets/icon.svg "$root/usr/share/icons/hicolor/scalable/apps/ruscore.svg"
install -Dm644 crates/ruscore/assets/icon.png "$root/usr/share/icons/hicolor/256x256/apps/ruscore.png"
install -Dm644 packaging/linux/copyright "$root/usr/share/doc/ruscore/copyright"
install -Dm644 "$notices" "$root/usr/share/doc/ruscore/THIRD-PARTY-LICENSES.html"

mkdir -p "$work/debian" "$root/DEBIAN"
touch "$work/debian/control"
needs=$(cd "$work" && dpkg-shlibdeps -O --ignore-missing-info root/usr/bin/ruscore | sed 's/^shlibs:Depends=//')
# Opened while running, so the line above cannot see them.
opened="libegl1, libgl1, libwayland-client0, libwayland-egl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0"
cat >"$root/DEBIAN/control" <<CONTROL
Package: ruscore
Version: $version
Architecture: $deb
Maintainer: Sivaraj D <sivarajd@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $needs, $opened
Suggests: lilypond
Section: sound
Priority: optional
Homepage: https://github.com/sivarajd/ruscore
Description: light score editor that opens and saves MuseScore files
 Write, play and print sheet music. RuScore opens MuseScore, MusicXML and
 MIDI files and warns before saving would drop something from them.
CONTROL
dpkg-deb --root-owner-group --build "$root" "$out/$name.deb" >/dev/null
