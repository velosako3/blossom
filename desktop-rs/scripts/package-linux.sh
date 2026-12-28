#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Packs target/release/blossom as a .deb and an AppImage:
#   scripts/package-linux.sh FOLDER
# Both use the system's libraries, among them the graphics driver, and run on what has at least the glibc of the computer
# that built them. APPIMAGETOOL names appimagetool; without it there is only the .deb.
set -euo pipefail
out="$(realpath -m "$1")"
cd "$(dirname "$0")/.."
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir -p "$out"

# lay DIR: the app as it lies in /usr
lay() {
  install -Dm755 target/release/blossom "$1/bin/blossom-preview"
  install -Dm644 ../composeApp/icons/blossom.png "$1/share/icons/hicolor/512x512/apps/blossom-preview.png"
  install -Dm644 ../composeApp/icons/blossom.svg "$1/share/icons/hicolor/scalable/apps/blossom-preview.svg"
  install -Dm644 LICENSES.md "$1/share/doc/blossom-preview/copyright"
  mkdir -p "$1/share/applications"
  cat >"$1/share/applications/blossom-preview.desktop" <<'DESKTOP'
[Desktop Entry]
Type=Application
Name=blossom preview
Comment=Music player
Exec=blossom-preview
Icon=blossom-preview
Categories=AudioVideo;Audio;Player;
StartupWMClass=blossom
DESKTOP
}

deb="$work/deb"
lay "$deb/usr"
mkdir -p "$deb/DEBIAN" "$work/debian"
# What the program is linked against, with the versions it needs. The rest it opens by name once it runs.
printf 'Source: blossom-preview\n\nPackage: blossom-preview\nArchitecture: amd64\nDescription: music player\n' >"$work/debian/control"
linked="$(cd "$work" && dpkg-shlibdeps -O "$deb/usr/bin/blossom-preview" | sed -n 's/^shlibs:Depends=//p')"
cat >"$deb/DEBIAN/control" <<CONTROL
Package: blossom-preview
Version: $version
Architecture: amd64
Maintainer: blossom
Section: sound
Priority: optional
Installed-Size: $(du -sk "$deb/usr" | cut -f1)
Depends: $linked, libgl1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0
Recommends: libasound2-plugins, libegl1, libwayland-client0, libwayland-egl1, gnome-keyring | kwalletmanager
Homepage: https://github.com/velosako3/blossom
Description: Liquid-glass music player
 Plays YouTube Music, SoundCloud, untitled.stream and your own files. This is the preview of the version in Rust; it
 lies beside the other blossom and has its own data folder.
CONTROL
dpkg-deb --root-owner-group --build "$deb" "$out/blossom-preview_${version}_amd64.deb"

if [ -n "${APPIMAGETOOL:-}" ]; then
  app="$work/blossom.AppDir"
  lay "$app/usr"
  ln -s usr/bin/blossom-preview "$app/AppRun"
  cp "$app/usr/share/applications/blossom-preview.desktop" "$app"
  cp ../composeApp/icons/blossom.png "$app/blossom-preview.png"
  ARCH=x86_64 "$APPIMAGETOOL" --appimage-extract-and-run "$app" "$out/blossom-preview-$version-linux-x86_64.AppImage"
fi
