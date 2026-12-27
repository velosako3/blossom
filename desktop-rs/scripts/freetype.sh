#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Builds FreeType 2.14.1 into out/freetype and prints its lib folder. Linux only. The Skia in Compose carries this
# generation of FreeType; older ones, still what many distributions have, place the dot of an "i" differently. Colour
# emoji are PNGs, so it needs libpng.
set -euo pipefail
cd "$(dirname "$0")/.."
version=2.14.1
sum=32427e8c471ac095853212a37aef816c60b42052d4d9e48230bab3bdf2936ccc
prefix="$PWD/out/freetype"
if [ ! -e "$prefix/lib/libfreetype.so.6" ]; then
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' EXIT
  curl -fsSL --retry 3 -o "$work/freetype.tar.xz" "https://sourceforge.net/projects/freetype/files/freetype2/$version/freetype-$version.tar.xz/download"
  echo "$sum  $work/freetype.tar.xz" | sha256sum --check --quiet >&2
  tar xJf "$work/freetype.tar.xz" -C "$work"
  cd "$work/freetype-$version"
  { ./configure --quiet --disable-static --with-harfbuzz=no --with-png=yes --with-brotli=no --with-bzip2=no --with-zlib=no --prefix="$prefix" \
    && make -j"$(nproc)" && make install; } >"$work/log" 2>&1 || { tail -30 "$work/log" >&2; exit 1; }
fi
echo "$prefix/lib"
