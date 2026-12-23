#!/usr/bin/env bash
# Runs the SPK-003 spike inside a headless Sway session and records what the
# compositor sees. A headless compositor on a virtual machine is no evidence
# for real hardware (ADR 0002); it shows that the code path works at all.
# usage: smoke.sh <spike binary> <output directory>
set -euo pipefail
spike=$(realpath "$1")
out=$2
mkdir -p "$out"

if [ -z "${GLINT_SPIKE_SESSION:-}" ]; then
  XDG_RUNTIME_DIR=$(mktemp -d)
  chmod 700 "$XDG_RUNTIME_DIR"
  export XDG_RUNTIME_DIR GLINT_SPIKE_SESSION=1
  exec dbus-run-session -- "$0" "$spike" "$out"
fi

section() { printf '\n== %s ==\n' "$1"; }
failures=0
check() { # check <name> <actual> <expected>
  if [ "$2" = "$3" ]; then echo "check.$1 = pass ($2)"; else echo "check.$1 = FAIL ($2, expected $3)"; failures=$((failures + 1)); fi
}
usable() { swaymsg -r -t get_workspaces | jq -r --arg o "$1" '.[] | select(.output == $o and .visible) | .rect | "\(.x),\(.y) \(.width)x\(.height)"'; }
# How much of the panel is drawn: near-white pixels are text, the background is dark.
text_pixels() { # text_pixels <output> <file>
  grim -o "$1" "$out/$2.png"
  grim -o "$1" -t ppm - | python3 -I -c '
import sys
data = sys.stdin.buffer.read()
_, size, _, pixels = data.split(b"\n", 3)
width, height = map(int, size.split())
rows = pixels[: width * 3 * (height * 44 // 1080)]
print(sum(1 for i in range(0, len(rows), 3) if min(rows[i : i + 3]) > 180))'
}
focused() { swaymsg -r -t get_tree | jq -r '[.. | objects | select(.focused? == true) | .app_id // .type] | first'; }
wait_for() { # wait_for <command...>: up to 30 s
  for _ in $(seq 150); do if "$@" >/dev/null 2>&1; then return 0; fi; sleep 0.2; done
  echo "timed out: $*" >&2; return 1
}
panel_shown() { [ "$(usable HEADLESS-1)" = "0,44 1920x1036" ]; }
panel_gone_scaled() { [ "$(usable HEADLESS-1)" = "0,0 1536x864" ]; }
panel_gone() { [ "$(usable HEADLESS-1)" = "0,0 1920x1080" ]; }

export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
export XDG_CURRENT_DESKTOP=sway XDG_SESSION_TYPE=wayland
unset DISPLAY WAYLAND_DISPLAY
cat > "$out/sway.conf" <<'CONF'
output HEADLESS-1 resolution 1920x1080 position 0 0 scale 1
default_border none
exec sh -c 'echo "$SWAYSOCK $WAYLAND_DISPLAY" > "$XDG_RUNTIME_DIR/ready"'
CONF
sway -c "$out/sway.conf" > "$out/sway.log" 2>&1 &
sway_pid=$!
trap 'kill "$sway_pid" 2>/dev/null || true' EXIT
wait_for test -s "$XDG_RUNTIME_DIR/ready" || { cat "$out/sway.log"; exit 1; }
read -r SWAYSOCK WAYLAND_DISPLAY < "$XDG_RUNTIME_DIR/ready"
export SWAYSOCK WAYLAND_DISPLAY
section "environment"
sway --version
grep PRETTY_NAME /etc/os-release
uname -r

section "a window on workspaces 1 and 2, focus on 2"
swaymsg -q 'workspace 1; exec foot --app-id=window-one sleep 600'
sleep 1
swaymsg -q 'workspace 2; exec foot --app-id=window-two sleep 600'
sleep 1
swaymsg -r -t get_workspaces | jq -c '[.[] | {name, focused}]'
check usable_before "$(usable HEADLESS-1)" "0,0 1920x1080"
focus_before=$(focused)

section "self-check"
status=0
timeout 300 "$spike" --smoke 2> "$out/spike.err" || status=$?
grep -v '^script result' "$out/spike.err" | sort | uniq -c | head -40 || true
check smoke_exit_code "$status" 0
check usable_after_exit "$(usable HEADLESS-1)" "0,0 1920x1080"

section "the default theme through the glint:// origin"
theme=$(dirname "$0")/../../themes/default
status=0
timeout 300 "$spike" --smoke --theme "$theme" 2> "$out/theme.err" || status=$?
check theme_exit_code "$status" 0
"$spike" --theme "$theme" 2>/dev/null & panel=$!
wait_for panel_shown || true
sleep 3
grim -g "0,0 1920x60" "$out/theme.png"
kill "$panel"; wait "$panel" 2>/dev/null || true
wait_for panel_gone || true

section "the compositor's view while the panel runs"
"$spike" 2>/dev/null & panel=$!
wait_for panel_shown || true
sleep 3
check work_area_reserved "$(usable HEADLESS-1)" "0,44 1920x1036"
check focus_not_taken "$(focused)" "$focus_before"
echo "text pixels: $(text_pixels HEADLESS-1 scale-1)"
grim -g "0,0 1920x60" "$out/panel.png"

section "event loop at rest, 10 s"
ticks() { cat /proc/"$1"/stat | awk '{print $14 + $15}'; }
before=$(ticks "$panel"); sleep 10; after=$(ticks "$panel")
echo "host process CPU ticks: $((after - before)) of $((10 * $(getconf CLK_TCK)))"

section "fullscreen window"
swaymsg -q 'fullscreen enable'; sleep 1
grim -g "0,0 1920x60" "$out/fullscreen.png"
check panel_hidden_by_fullscreen "$(cmp -s "$out/panel.png" "$out/fullscreen.png" && echo no || echo yes)" yes
swaymsg -q 'fullscreen disable'

section "scale 1.25"
swaymsg -q 'output HEADLESS-1 scale 1.25'; sleep 5
check work_area_scale_1.25 "$(usable HEADLESS-1)" "0,44 1536x820"
echo "text pixels 5 s after the change: $(text_pixels HEADLESS-1 scale-1.25-changed)"
sleep 20 # the clock repaints every 15 s
echo "text pixels 25 s after the change: $(text_pixels HEADLESS-1 scale-1.25-later)"
kill "$panel"; wait "$panel" 2>/dev/null || true
wait_for panel_gone_scaled || true
"$spike" 2>/dev/null & panel=$!
sleep 6
echo "text pixels of a panel started at 1.25: $(text_pixels HEADLESS-1 scale-1.25-started)"
swaymsg -q 'output HEADLESS-1 scale 1'; sleep 5
echo "text pixels after going back to 1: $(text_pixels HEADLESS-1 scale-1-again)"
kill "$panel"; wait "$panel" 2>/dev/null || true
wait_for panel_gone || true
# The same change with other renderers, and with cures inside the process.
for variant in "GSK_RENDERER=cairo WEBKIT_DISABLE_DMABUF_RENDERER=1" GLINT_SPIKE_ON_SCALE=reload \
  GLINT_SPIKE_ON_SCALE=reattach GLINT_SPIKE_ON_SCALE=remap GLINT_SPIKE_ON_SCALE=new-process; do
  # shellcheck disable=SC2086 # the variants are lists of assignments
  env $variant "$spike" 2>/dev/null & panel=$!
  sleep 6
  before=$(text_pixels HEADLESS-1 variant)
  swaymsg -q 'output HEADLESS-1 scale 1.25'; sleep 5
  echo "text pixels with $variant: $before, after the change: $(text_pixels HEADLESS-1 variant)"
  swaymsg -q 'output HEADLESS-1 scale 1'
  kill "$panel"; wait "$panel" 2>/dev/null || true
  wait_for panel_gone || true
done
"$spike" 2>/dev/null & panel=$!
wait_for panel_shown || true
sleep 2

section "killed without cleanup"
kill -9 "$panel"; wait "$panel" 2>/dev/null || true
wait_for panel_gone || true
check work_area_after_kill "$(usable HEADLESS-1)" "0,0 1920x1080"
sleep 2
check web_processes_left "$(pgrep -c WebKitWebProces || true)" 0

section "second output"
swaymsg -q create_output; sleep 1
swaymsg -q 'output HEADLESS-2 resolution 1280x720 position 1920 0'
sleep 1
"$spike" --output HEADLESS-2 2>/dev/null & panel=$!
sleep 6
check first_output_untouched "$(usable HEADLESS-1)" "0,0 1920x1080"
check second_output_reserved "$(usable HEADLESS-2)" "1920,44 1280x676"
swaymsg -q 'output HEADLESS-2 unplug' || true
sleep 2
if kill -0 "$panel" 2>/dev/null; then echo "after unplug: the panel process still runs"; else echo "after unplug: the panel process ended"; fi
kill "$panel" 2>/dev/null || true

section "result"
kill -0 "$sway_pid" && echo "sway survived"
echo "failures = $failures"
[ "$failures" -eq 0 ]
