#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Captures the M0 scene from a real Compose window drawn by OpenGL into desktop-rs/reference/compose-gl.
# Starts its own virtual display, so it works on a server. skiko turns away software OpenGL by its name, hence the
# made-up renderer name; on a machine with a GPU, run the test with its own DISPLAY instead.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
display=":${BLOSSOM_RS_DISPLAY:-93}"
cd "$here"
cargo run --quiet -p blossom-m0 --bin m0-fixtures -- out/covers
Xvfb "$display" -screen 0 1920x1080x24 +extension GLX >/dev/null 2>&1 &
trap 'kill $!' EXIT
sleep 1
cd ..
DISPLAY="$display" SKIKO_RENDER_API=OPENGL force_gl_renderer="Reference" \
  BLOSSOM_RS_WINDOW_REFERENCE="$here/reference/compose-gl" BLOSSOM_RS_COVERS="$here/out/covers" \
  ./gradlew :composeApp:desktopTest --tests '*DesktopRsReferenceTest.m0Window' --rerun \
  -x addVlcPlugins -x downloadVlcNatives --max-workers=3
