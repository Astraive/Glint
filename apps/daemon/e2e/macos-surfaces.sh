#!/usr/bin/env bash
# Uses the real glint-daemon in the login session of this Mac (MAC-002, COR-010):
# the core shows the default theme's panel, and the script looks at it from the
# window server's side. A hosted virtual Mac has no real display and no person,
# so it is no evidence for a real one (ADR 0002).
#
#   cargo build -p glint-daemon-app
#   apps/daemon/e2e/macos-surfaces.sh target/debug/glint-daemon /tmp/out
#
# usage: macos-surfaces.sh <glint-daemon> <output directory>
set -euo pipefail
daemon=$1
mkdir -p "$2"
out=$(cd "$2" && pwd)
work=$(mktemp -d)
export GLINT_HOME=$work/home
unset GLINT_SURFACES
swiftc -O -o "$work/session" "$(dirname "$0")/macos-session.swift"
session=$work/session
panel=40 # height of the default panel
core=
runs=0
failures=0

section() { printf '\n== %s ==\n' "$1"; }
check() { # check <what> <actual> <expected>
  if [ "$2" = "$3" ]; then echo "  ok   $1 ($2)"; else
    echo "  FAIL $1: $2, expected $3"
    failures=$((failures + 1))
  fi
}
wait_for() { # wait_for <what> <command...>: up to 30 s
  local what=$1 start=$SECONDS
  shift
  while [ $((SECONDS - start)) -lt 30 ]; do
    if "$@" > /dev/null 2>&1; then echo "  ok   $what"; return 0; fi
    sleep 0.2
  done
  echo "  FAIL not within 30 s: $what"
  failures=$((failures + 1))
  tail -8 "$log" 2> /dev/null || true
}
is() { [ "$("${@:2}")" = "$1" ]; } # is <expected> <command...>
said() { grep -q -- "$1" "$log"; }

start_core() {
  runs=$((runs + 1))
  log=$out/macos-core-$runs.log
  # Its stdin stays open: closing it would stop the core.
  mkfifo "$work/stdin-$runs"
  exec 9<> "$work/stdin-$runs"
  "$daemon" < "$work/stdin-$runs" > "$log" 2>&1 9>&- &
  core=$!
  wait_for "the core runs" said 'ipc listening'
  wait_for "it uses AppKit" said 'backend macos'
}
core_ended() { ! kill -0 "$core" 2> /dev/null; }
# WebKit's processes belong to launchd, so other applications' ones count too.
page_ids() { pgrep -f com.apple.WebKit.WebContent | sort; }
pages() { { pgrep -f com.apple.WebKit.WebContent || true; } | wc -l | tr -d ' '; }
more_pages() { [ "$(pages)" -gt "$before" ]; }
stopped() { # stopped <reason>
  wait_for "the core has ended" core_ended
  local status=0
  wait "$core" || status=$?
  check "its exit code" "$status" 0
  wait_for "it stopped cleanly, $1" said "shutdown $1"
  wait_for "no page is left" is "$before" pages
}
# Without the default theme's clock, whose level is negative, and its dock.
windows() { "$session" windows "$core" | sed '/^-/d; / 420x/d'; }
all_windows() { "$session" windows "$core" | wc -l | tr -d ' '; }
count_windows() { windows | wc -l | tr -d ' '; }
drawn() { # drawn <name>: there is something on the panel
  screencapture -x "$out/macos-$1.png"
  [ "$("$session" drawing "$out/macos-$1.png" 0 "$bar" "$width" "$panel")" -gt 60 ]
}
clock_drawn() { # on the desktop, at the right and beside the Dock
  [ "$("$session" drawing "$out/macos-panel.png" $((width - 280)) 500 240 480)" -gt 500 ]
}
trap 'kill "$core" 2> /dev/null || true; rm -rf "$work"' EXIT

sw_vers
read -r width bar < <("$session" screen)
before=$(pages)
others=$(page_ids || true)
front=$("$session" front)
echo "display $width points wide, menu bar $bar, active $front, $before other pages"

section "the default panel below the menu bar"
start_core
wait_for "the panel is there" is "3 ${width}x$panel+0+$bar" windows
wait_for "its page is drawn" drawn panel
wait_for "the clock lies on the desktop" clock_drawn
wait_for "with the dock and the clock that is all" is 3 all_windows
check "another application is still active" "$("$session" front)" "$front"
grep -E 'warning|error|surface' "$log" | sed 's/^/       /' || true

section "a click opens the launcher, Escape closes it"
"$session" click 40 $((bar + panel / 2))
wait_for "the launcher is there" is 2 count_windows
sleep 2
screencapture -x "$out/macos-launcher.png"
windows | sed 's/^/       /'
"$session" escape
wait_for "it is closed" is 1 count_windows

section "the page's process dies"
wait_for "it has one" more_pages
# Not the pages of somebody else's browser.
comm -13 <(echo "$others") <(page_ids) | xargs kill -9
wait_for "the core noticed" said 'its page stopped'
sleep 1
wait_for "the page is drawn again" drawn after-crash

section "SIGTERM"
kill -TERM "$core"
stopped session-ending

section "asked to quit, as at log-out"
start_core
wait_for "the panel is there again" is 1 count_windows
check "the request" "$("$session" quit "$core")" asked
stopped session-ending

section "killed"
start_core
wait_for "the panel is there again" is 1 count_windows
kill -9 "$core"
wait "$core" 2> /dev/null || true
check "no window is left" "$(all_windows)" 0
wait_for "no page is left" is "$before" pages

section "result"
echo "failures = $failures"
[ "$failures" -eq 0 ]
