#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Measures blossom on this computer: start-up time, and RAM in the five states it has to stay under 80 MB in.
#
#   scripts/measure-app.sh [--long] [--4k] [--app PROGRAM] [--bin DIR]
#
# --long  also after 30 minutes of playback     --4k  once more in a window of 3840x2160, for information
# --app   the program (default: target/release/blossom, built when missing)
# --bin   folder with m0-server, m0-fixtures and m0-library (default: bin next to this folder, else target/release)
#
# The app runs with a data folder of its own, so your library is neither used nor changed, and plays a test sound that
# comes from this computer. RAM is PSS summed over every process the app starts; RSS is shown for reference. Leave the
# window alone, on screen and uncovered: it stops drawing when it is covered.
set -euo pipefail
cd "$(dirname "$0")/.."
long=0 four_k=0 app="" bin=""
while [ $# -gt 0 ]; do
  case "$1" in
    --long) long=1 ;; --4k) four_k=1 ;; --app) app="$(realpath "$2")"; shift ;; --bin) bin="$2"; shift ;;
    *) sed -n '3,14p' "$0"; exit 2 ;;
  esac
  shift
done
[ -n "$bin" ] || { [ -x bin/m0-library ] && bin=bin; } || { bin=target/release; cargo build --release -p blossom-m0 --bins; }
[ -n "$app" ] || { app=target/release/blossom; [ -x "$app" ] || cargo build --release -p blossom; }
sound=crates/m0/data/loop.webm; [ -f "$sound" ] || sound=loop.webm
port=8795 work="$(mktemp -d)" running="" server="" failed=0
trap 'kill $running $server 2>/dev/null || true; rm -rf "$work"' EXIT
"$bin/m0-fixtures" "$work/covers" >/dev/null
"$bin/m0-server" "$work/covers" "$sound" $port & server=$!

report="$PWD/measure-app-$(date +%Y%m%d-%H%M%S).md"
say() { echo "$*" | tee -a "$report"; }
tree() { echo "$1"; local c; for c in $(cat /proc/"$1"/task/*/children 2>/dev/null); do tree "$c"; done; }
# sum FIELD: MB of a smaps_rollup field over the app and everything it started
sum() { local p; for p in $(tree "$running"); do cat "/proc/$p/smaps_rollup" 2>/dev/null || true; done | awk -v f="$1:" '$1==f{s+=$2} END{printf "%.1f", s/1024}'; }
# start SCRIPT: runs the app in a fresh data folder
start() {
  rm -rf "$work/data"
  "$bin/m0-library" "$work/data" $port >/dev/null
  BLOSSOM_DATA_DIR="$work/data" BLOSSOM_SCRIPT="$1" BLOSSOM_TEST_STREAM="http://127.0.0.1:$port/audio" BLOSSOM_LOG=1 "$app" >"$work/log" 2>"$work/err" &
  running=$!
}

# run WIDTH HEIGHT LIMITED LAST-STATE
run() {
  sed "s/@SIZE/$1 $2/" scripts/measure-app.txt >"$work/script"
  [ "$4" = e ] || sed -i '/^# 30 minutes/,/^# end/d' "$work/script"
  sed -i '/^#/d' "$work/script"
  start "$work/script"
  local label state seen=0 pss rss verdict cpu before now
  while kill -0 "$running" 2>/dev/null; do
    sleep 0.2
    [ "$(grep -c '^STATE' "$work/log" || true)" -gt "$seen" ] || continue
    seen=$((seen + 1))
    label="$(grep '^STATE' "$work/log" | sed -n "${seen}s/^STATE //p")"
    before=$(awk '{print $14+$15}' "/proc/$running/stat")
    sleep 3
    now=$(awk '{print $14+$15}' "/proc/$running/stat")
    cpu=$(awk "BEGIN{printf \"%.1f\", ($now-$before)*100/3/$(getconf CLK_TCK)}")
    state="$(grep '^frames=' "$work/log" | tail -1)"
    pss=$(sum Pss) rss=$(sum Rss) verdict=""
    if [ "$3" = yes ]; then
      if awk "BEGIN{exit !($pss < 80)}"; then verdict=pass; else verdict="**over 80 MB**"; failed=1; fi
      [[ $label != *playing* || $state == *playing=true* ]] || { verdict="nothing plays, doesn't count"; failed=1; }
    fi
    say "| $label | $pss | $rss | $verdict | $cpu | $(sed -E 's/^frames=([0-9]*) .*/\1/' <<<"$state") |"
  done
  wait "$running" 2>/dev/null || true
  running=""
  say ""; say "Covers loaded: $(curl -s --noproxy '*' "http://127.0.0.1:$port/count") of 1000."
  grep '^script:' "$work/err" && failed=1
  grep -o 'renderer=.*' "$work/err" | head -1 >"$work/window"
}

say "# blossom on $(uname -sr), $(date '+%Y-%m-%d %H:%M')"
say ""
say "CPU: $(sed -n 's/^model name.*: //p' /proc/cpuinfo | head -1). Session: ${XDG_SESSION_TYPE:-unknown}."
say ""
printf 'wait 1\nquit\n' >"$work/quit"
first_frame() { start "$work/quit"; wait "$running" || true; running=""; grep -o 'first_frame_ms=[0-9]*' "$work/err" | cut -d= -f2; }
if [ "$(id -u)" = 0 ]; then
  cold=(); for _ in 1 2 3; do sync; echo 3 >/proc/sys/vm/drop_caches; cold+=("$(first_frame)"); done
  say "First frame, cold disk cache: ${cold[*]} ms (limit 500)"
else
  say "First frame, cold: only root can empty the disk cache. Run this right after a restart: the next line then starts with a cold one."
fi
warm=(); for _ in 1 2 3 4 5; do warm+=("$(first_frame)"); done
say "First frame, warm: ${warm[*]} ms (limit 500)"
say ""
header() { say "| state | PSS MB | RSS MB | limit | CPU, % of one core | frames per second |"; say "|---|---|---|---|---|---|"; }
header
run 1920 1080 yes "$([ $long = 1 ] && echo e || echo d)"
say ""
[ $long = 1 ] || say "State (e) was skipped; run with --long."
say "Graphics: $(cat "$work/window")"
if [ $four_k = 1 ]; then
  say ""; say "At 3840x2160, for information:"; say ""; header
  run 3840 2160 no d
fi
echo; echo "Saved to $report"
exit $failed
