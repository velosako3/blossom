#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Measures the M0 app on this machine: RAM in every state M0 has, start-up time and frame times.
#
#   scripts/measure.sh [--long] [--4k] [--bin DIR]
#
# --long  also measures after 30 minutes of playback      --4k  repeats the states at 3840x2160
# --bin   folder with the binaries (default: target/release, built when missing; a downloaded build has them next door)
#
# RAM is PSS summed over every process the app starts, the limit is 80 MB; RSS is shown for reference. The test server
# is not part of the app and not counted. Leave the window alone, on screen and uncovered, while this runs.
set -euo pipefail
cd "$(dirname "$0")/.."
long=0 four_k=0 bin=""
while [ $# -gt 0 ]; do
  case "$1" in
    --long) long=1 ;; --4k) four_k=1 ;; --bin) bin="$2"; shift ;;
    *) sed -n '3,12p' "$0"; exit 2 ;;
  esac
  shift
done
if [ -z "$bin" ]; then
  if [ -x bin/blossom-m0 ]; then bin=bin; else bin=target/release; cargo build --release -p blossom-m0 --bins; fi
fi
audio=crates/m0/data/loop.webm; [ -f "$audio" ] || audio=loop.webm
port=8795 work="$(mktemp -d)" app="" server=""
trap 'kill $app $server 2>/dev/null || true; rm -rf "$work"' EXIT
"$bin/m0-fixtures" "$work/covers" >/dev/null
"$bin/m0-server" "$work/covers" "$audio" $port & server=$!
sleep 0.5

tree() { echo "$1"; local c; for c in $(cat /proc/"$1"/task/*/children 2>/dev/null); do tree "$c"; done; }
# sum PID FIELD: MB of a smaps_rollup field over the process and everything it started
sum() { local p; for p in $(tree "$1"); do cat "/proc/$p/smaps_rollup" 2>/dev/null || true; done | awk -v f="$2:" '$1==f{s+=$2} END{printf "%.1f", s/1024}'; }

report="measure-$(date +%Y%m%d-%H%M%S).md"
say() { echo "$*" | tee -a "$report"; }
failed=0
# state LABEL SECONDS LIMIT args...
state() {
  local label="$1" wait="$2" limit="$3"; shift 3
  "$bin/blossom-m0" --base "http://127.0.0.1:$port" --scale 1 --log-every "$((wait - 4))" "$@" >"$work/log" 2>&1 & app=$!
  sleep "$wait"
  if ! kill -0 "$app" 2>/dev/null; then say "| $label | the app quit: $(tail -1 "$work/log") | | | | |"; failed=1; return; fi
  local pss rss verdict=""
  pss=$(sum "$app" Pss); rss=$(sum "$app" Rss)
  if [ "$limit" = yes ]; then
    if awk "BEGIN{exit !($pss < 80)}"; then verdict=pass; else verdict="**over 80 MB**"; failed=1; fi
  fi
  if [[ " $* " == *" --play "* ]] && ! grep -q 'audio=Some' "$work/log"; then verdict="no sound, doesn't count"; failed=1; fi
  say "| $label | $pss | $rss | $verdict | $(grep -o 'loaded=[0-9]* failed=[0-9]*' "$work/log" | tail -1) | $(grep -o 'drawing: [^;]*; between: [^;]*' "$work/log" | tail -1) |"
  grep '^window=' "$work/log" >"$work/window" || true
  grep -o 'audio=.*' "$work/log" | tail -1 >>"$work/audio" || true
  kill "$app"; wait "$app" 2>/dev/null || true; app=""
}

say "# blossom M0 on $(uname -sr), $(date '+%Y-%m-%d %H:%M')"
say ""
say "CPU: $(sed -n 's/^model name.*: //p' /proc/cpuinfo | head -1). Session: ${XDG_SESSION_TYPE:-unknown}."
say ""
say "| state | PSS MB | RSS MB | limit | covers | frame times |"
say "|---|---|---|---|---|---|"
state "(a) idle on Home, FULL glass, 1080p" 15 yes
state "(b) playing" 15 yes --play
state "(d) after scrolling 1,000 covers, playing" 25 yes --play --covers 1000 --sweep
[ $long = 1 ] && state "(e) after 30 minutes of playback" 1800 yes --play
if [ $four_k = 1 ]; then
  state "4K: idle" 15 no --size 3840x2160 --scale 2
  state "4K: playing" 15 no --size 3840x2160 --scale 2 --play
  state "4K: after 1,000 covers" 25 no --size 3840x2160 --scale 2 --play --covers 1000 --sweep
fi
say ""
say "State (c), the full player with word-by-word lyrics, does not exist before M5."
[ $long = 1 ] || say "State (e) was skipped; run with --long."
say ""
say "Renderer: $(cat "$work/window")"
say ""
say "Sound: $(tail -1 "$work/audio")"
say ""

first_frame() { "$bin/blossom-m0" --base "http://127.0.0.1:$port" --scale 1 --exit-after 1 2>/dev/null | sed -n 's/^first_frame_ms=//p'; }
if [ "$(id -u)" = 0 ]; then
  cold=()
  for _ in 1 2 3; do sync; echo 3 >/proc/sys/vm/drop_caches; cold+=("$(first_frame)"); done
  say "First frame, cold disk cache: ${cold[*]} ms (limit 500)"
else
  say "First frame, cold: not measured, that needs root. Restart the computer and run this script first thing: the next line's first value is then a cold start."
fi
warm=(); for _ in 1 2 3 4 5; do warm+=("$(first_frame)"); done
say "First frame, warm: ${warm[*]} ms (limit 500)"
echo; echo "Saved to $(pwd)/$report"
exit $failed
