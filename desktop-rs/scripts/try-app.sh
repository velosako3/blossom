#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Uses the app the way a person does, on a virtual screen: searches, clicks the first song and records what the sound
# card is given. Needs the network (YouTube Music and *.googlevideo.com), Xvfb, openbox, xdotool, ImageMagick, and
# PulseAudio with its ALSA plugin.
#   scripts/try-app.sh PROGRAM [FOLDER FOR SCREENSHOTS AND LOGS]
# With TRACK=file.webm and SERVER=path/to/m0-server every song is that file, which a debug build of the app accepts:
# all but YouTube's audio servers is then real.
set -euo pipefail
program=$(realpath "$1") server=$(realpath "${SERVER:-/}") track=$(realpath "${TRACK:-/}")
out=$(realpath -m "${2:-out/try-app}")
mkdir -p "$out"
out=$(mktemp -d "$out/run-XXXXXX")
export HOME=$out BLOSSOM_DATA_DIR=$out/data BLOSSOM_LOG=1 DISPLAY=:93
export XDG_RUNTIME_DIR=$out/runtime
mkdir -m 700 "$XDG_RUNTIME_DIR"
# The welcome of the first start would lie over everything.
mkdir "$BLOSSOM_DATA_DIR" && echo 'ui.onboarded=true' >"$BLOSSOM_DATA_DIR/preferences.properties"
started=() tries=0
stop() { kill "${started[@]}" 2>/dev/null || true; }
trap stop EXIT
run() { "$@" >"$out/$(basename "$1").log" 2>&1 & started+=($!); }

run Xvfb :93 -screen 0 1440x900x24 +extension GLX
run pulseaudio --daemonize=no --exit-idle-time=-1 -n --load='module-native-protocol-unix' --load='module-null-sink sink_name=speaker'
printf 'pcm.!default { type pulse }\nctl.!default { type pulse }\n' >"$out/.asoundrc"
sleep 2
run openbox
run parec --device=speaker.monitor --format=s16le --rate=48000 --channels=2
if [ -n "${TRACK:-}" ]; then
  mkdir "$out/none"
  run "$server" "$out/none" "$track" 8793
  export BLOSSOM_TEST_STREAM=http://127.0.0.1:8793/audio
fi
"$program" >"$out/app.log" 2>"$out/app.err" & started+=($!) app=$!

fail() { echo "FAILED: $1"; tail -3 "$out/app.log"; cat "$out/app.err"; exit 1; }
until window=$(xdotool search --name '^blossom$' 2>/dev/null | tail -1) && [ -n "$window" ]; do sleep 0.5; [ $((++tries)) -lt 40 ] || fail 'no window'; done
sleep 5
shot() { import -window root "$out/$1.png" || true; }
shot home
xdotool windowactivate --sync "$window" key ctrl+f
xdotool type --delay 40 "daft punk get lucky"
sleep 5
shot search
xdotool mousemove --window "$window" 600 250 click 1
# A runner's address is sometimes refused a song; the app then goes on to the next one by itself.
for _ in $(seq 60); do
  sleep 1
  kill -0 "$app" 2>/dev/null || fail 'the app quit'
  ms=$(tail -1 "$out/app.log" | sed -n 's/.*position=\([0-9]*\)ms.*/\1/p')
  [ "${ms:-0}" -gt 8000 ] && break
done
shot playing
[ "${ms:-0}" -gt 8000 ] || fail 'nothing played'
# The last five seconds that went to the sound card.
tail -c 960000 "$out/parec.log" | python3 -c '
import array, sys
samples = array.array("h", sys.stdin.buffer.read())
loudness = (sum(s * s for s in samples) / max(len(samples), 1)) ** 0.5
print(f"played, loudness {loudness:.0f} of 32767")
sys.exit(loudness < 50)' || fail 'it played silence'
# Not with the space bar: the song just clicked has the keyboard, and would start over.
xdotool mousemove --window "$window" 640 730 click 1; sleep 3; a=$(tail -1 "$out/app.log"); sleep 2; b=$(tail -1 "$out/app.log")
grep -q playing=false <<<"$b" || fail 'the button did not pause it'
[ "${a#*position=}" = "${b#*position=}" ] || fail 'it moved on while paused'
xdotool mousemove --window "$window" 1254 20 click 1
for _ in $(seq 20); do kill -0 "$app" 2>/dev/null || { echo 'ok: found, played, paused and closed'; exit 0; }; sleep 0.5; done
fail 'it did not close'
