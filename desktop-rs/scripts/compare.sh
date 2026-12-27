#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Compares the Rust renders with the committed Compose references: every scene on Skia's CPU renderer, then, where
# Xvfb exists, the M0 scene from the real OpenGL window. Writes results/. Exits with 1 if any scene fails.
set -uo pipefail
cd "$(dirname "$0")/.."
export CARGO_TERM_QUIET=true
cargo build --profile fast -p blossom-m0 --bins || exit 2
bin=target/fast
freetype="$(scripts/freetype.sh)" || exit 2
export LD_LIBRARY_PATH="$freetype${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
"$bin/m0-fixtures" out/covers >/dev/null
status=0
rm -rf results/cpu && mkdir -p results/cpu
"$bin/m0-compare" reference/compose out/covers results/cpu || status=1

command -v Xvfb >/dev/null || { echo "no Xvfb: the OpenGL window was not compared"; exit $status; }
display=":${BLOSSOM_RS_DISPLAY:-94}"
Xvfb "$display" -screen 0 1920x1080x24 +extension GLX >/dev/null 2>&1 & xvfb=$!
"$bin/m0-server" out/covers crates/m0/data/loop.webm 8794 & server=$!
trap 'kill $xvfb $server' EXIT
sleep 1
rm -rf results/gl && mkdir -p results/gl/rust
for reference in reference/compose-gl/*.png; do
  name="$(basename "$reference" .png)"
  IFS=_ read -r _ quality theme scroll <<<"$name"
  args=(--quality "$quality" --scroll "${scroll#scroll}")
  [ "$theme" = light ] && args+=(--light)
  DISPLAY="$display" timeout 60 "$bin/blossom-m0" --base http://127.0.0.1:8794 --scale 1 --still "${args[@]}" \
    --screenshot "results/gl/rust/$name.png" >/dev/null || { echo "$name: no screenshot"; status=1; }
done
"$bin/m0-diff" reference/compose-gl results/gl/rust results/gl/diff | tee results/gl/results.txt
[ "${PIPESTATUS[0]}" = 0 ] || status=1
exit $status
