#!/usr/bin/env bash
# Runs tests/x11.rs in a virtual X server, once with each window manager given
# (LNX-010). It shows what a window manager does with Glint's hints, not how it
# looks on a screen (ADR 0002).
# usage: x11-window-managers.sh <window manager>...
set -euo pipefail

server() { # server <file for the display number>
  # -noreset: without it a server starts anew when its last program leaves, and
  # turns away one that comes meanwhile.
  Xvfb -noreset -displayfd 3 -screen 0 1280x800x24 -nolisten tcp 3> "$1" 2>/dev/null &
  for _ in $(seq 100); do [ -s "$1" ] && return; sleep 0.1; done
  echo "Xvfb did not start" >&2
  return 1
}

work=$(mktemp -d)
export HOME=$work XDG_RUNTIME_DIR=$work
trap 'kill $(jobs -p) 2>/dev/null || true' EXIT
server "$work/bare"
GLINT_TEST_BARE_DISPLAY=:$(cat "$work/bare")
export GLINT_TEST_BARE_DISPLAY
failures=0
for manager in "$@"; do
  printf '\n== %s ==\n' "$manager"
  server "$work/$manager"
  DISPLAY=:$(cat "$work/$manager")
  export DISPLAY
  # Without a bus of its own, xfwm4 waits for one.
  dbus-run-session -- "$manager" > "$work/$manager.log" 2>&1 &
  for _ in $(seq 100); do
    [[ $(xprop -root _NET_SUPPORTING_WM_CHECK 2>/dev/null) == *'#'* ]] && break
    sleep 0.1
  done
  sleep 1 # Openbox says that it runs before it takes windows
  "${X11_TESTS:?the built test program}" --ignored --nocapture --test-threads=1 || {
    failures=$((failures + 1))
    tail -20 "$work/$manager.log"
  }
done
exit "$failures"
