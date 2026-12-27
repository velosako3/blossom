#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Renders the reference images from the Compose app into desktop-rs/reference/compose.
# Needs JDK 21 and an Android SDK in local.properties (see CLAUDE.md). VLC is not needed: these scenes play nothing.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
cd "$here"
cargo run --quiet -p blossom-m0 --bin m0-fixtures -- out/covers
cd ..
BLOSSOM_RS_REFERENCE="$here/reference/compose" BLOSSOM_RS_COVERS="$here/out/covers" BLOSSOM_RS_LYRICS="$here/reference/lyrics" \
  ./gradlew :composeApp:desktopTest --tests '*DesktopRsReferenceTest*' --rerun \
  -x addVlcPlugins -x downloadVlcNatives --max-workers=3
