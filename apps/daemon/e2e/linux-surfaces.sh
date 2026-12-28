#!/usr/bin/env bash
# Uses the real glint-daemon in a Linux session that this script starts for
# itself (LNX-003, LNX-009, LNX-010, COR-010): the core shows the default theme's
# panel, and the script looks at it from the compositor's or window manager's
# side. The session has no screen, no graphics card and no person, so it is no
# evidence for a real desktop (ADR 0002).
#
#   cargo build -p glint-daemon-app -p glint-cli --features glint-daemon-app/linux-host
#   apps/daemon/e2e/linux-surfaces.sh target/debug/glint-daemon /tmp/out sway
#
# usage: linux-surfaces.sh <glint-daemon> <output directory> <session>
# session: sway (layer-shell), weston or gnome (Wayland without it), or an X11
# window manager such as openbox
set -euo pipefail
daemon=$(realpath "$1")
mkdir -p "$2"
out=$(realpath "$2")
session=$3

if [ -z "${GLINT_E2E_SESSION:-}" ]; then
  XDG_RUNTIME_DIR=$(mktemp -d)
  chmod 700 "$XDG_RUNTIME_DIR"
  export XDG_RUNTIME_DIR GLINT_E2E_SESSION=1
  exec dbus-run-session -- "$0" "$daemon" "$out" "$session"
fi

export GLINT_HOME=$XDG_RUNTIME_DIR/home
unset DISPLAY WAYLAND_DISPLAY GLINT_SURFACES XDG_CURRENT_DESKTOP XDG_SESSION_DESKTOP
glint=$(dirname "$daemon")/glint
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
wait_for() { # wait_for <what> <command...>: up to 40 s
  local what=$1 start=$SECONDS
  shift
  while [ $((SECONDS - start)) -lt 40 ]; do
    if "$@" > /dev/null 2>&1; then echo "  ok   $what"; return 0; fi
    sleep 0.1
  done
  echo "  FAIL not within 40 s: $what"
  failures=$((failures + 1))
  tail -12 "$log" 2>/dev/null | cut -c1-200 || true
}
is() { [ "$("${@:2}")" = "$1" ]; } # is <expected> <command...>
said() { grep -q -- "$1" "$log"; }

# ---- the core -------------------------------------------------------------

start_core() {
  runs=$((runs + 1))
  log=$out/$session-core-$runs.log
  # Its stdin stays open: closing it would stop the core.
  mkfifo "$XDG_RUNTIME_DIR/stdin-$runs"
  exec 9<> "$XDG_RUNTIME_DIR/stdin-$runs"
  "$daemon" < "$XDG_RUNTIME_DIR/stdin-$runs" > "$log" 2>&1 9>&- &
  core=$!
  wait_for "the core runs" said 'ipc listening'
}
core_ended() { ! kill -0 "$core" 2>/dev/null; }
pages_left() { pgrep -c WebKitWebProces || true; }
new_page() { pgrep WebKitWebProces | grep -vxqFf "$1"; } # new_page <file of old ones>
stopped() { # stopped <reason>
  wait_for "the core has ended" core_ended
  local status=0
  wait "$core" || status=$?
  check "its exit code" "$status" 0
  wait_for "it stopped cleanly, $1" said "shutdown $1"
  wait_for "no page is left" is 0 pages_left
}
has_page() { pgrep WebKitWebProces; }

# ---- the sessions ---------------------------------------------------------

light_pixels() { # light_pixels <picture>: how many of the panel's are text
  convert "$1" -crop "x${panel}+0+${2:-0}" +repage -colorspace Gray -threshold 60% -format '%[fx:int(mean*w*h)]' info:
}
drawn() { # drawn <name> [first row]
  picture "$out/$session-$1.png"
  [ "$(light_pixels "$out/$session-$1.png" "${2:-0}")" -gt 60 ]
}

start_sway() {
  export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1
  export XDG_CURRENT_DESKTOP=sway XDG_SESSION_TYPE=wayland
  cat > "$XDG_RUNTIME_DIR/sway.conf" <<'CONF'
output HEADLESS-1 resolution 1920x1080 position 0 0 scale 1
default_border none
exec sh -c 'echo "$SWAYSOCK $WAYLAND_DISPLAY" > "$XDG_RUNTIME_DIR/ready"'
CONF
  sway -c "$XDG_RUNTIME_DIR/sway.conf" > "$out/sway.log" 2>&1 &
  wait_for "sway runs" test -s "$XDG_RUNTIME_DIR/ready"
  read -r SWAYSOCK WAYLAND_DISPLAY < "$XDG_RUNTIME_DIR/ready"
  export SWAYSOCK WAYLAND_DISPLAY
  picture() { grim -o HEADLESS-1 "$1"; }
}
work_area() { swaymsg -r -t get_workspaces | jq -r --arg o "${1:-HEADLESS-1}" '.[] | select(.output == $o and .visible) | .rect | "\(.x),\(.y) \(.width)x\(.height)"'; }
panel_on() { [[ $(work_area "$1") == *",$panel "* ]]; }
focused() { swaymsg -r -t get_tree | jq -r '[.. | objects | select(.focused? == true) | .app_id // .type] | first'; }

start_x11() {
  Xvfb -displayfd 3 -screen 0 1280x800x24 -nolisten tcp 3> "$XDG_RUNTIME_DIR/display" 2> /dev/null &
  wait_for "Xvfb runs" test -s "$XDG_RUNTIME_DIR/display"
  DISPLAY=:$(cat "$XDG_RUNTIME_DIR/display")
  export DISPLAY XDG_SESSION_TYPE=x11 HOME=$XDG_RUNTIME_DIR
  "$session" > "$out/$session.log" 2>&1 &
  wait_for "$session runs" xprop -root _NET_CLIENT_LIST
  sleep 1
  picture() { import -window root "$1"; }
}
x11_work_area() { xprop -root _NET_WORKAREA | sed 's/.*= //' | cut -d, -f1-4 | tr -d ' '; }
x11_windows() { # x11_windows <type> [surface]: Glint's shown windows of that type
  for id in $(xprop -root _NET_CLIENT_LIST | sed 's/.*#//' | tr -d ','); do
    if [[ $(xprop -id "$id" WM_NAME _NET_WM_WINDOW_TYPE 2> /dev/null) == *"Glint: ${2:-}"*"TYPE_$1"* ]]; then echo "$id"; fi
  done
}
geometry() { xwininfo -id "$1" | awk '/Absolute upper-left X/{x=$NF} /Absolute upper-left Y/{y=$NF} /Width/{w=$NF} /Height/{h=$NF} END{print w "x" h "+" x "+" y}'; }
count() { "$@" | wc -l; }

finish() {
  section "result"
  echo "failures = $failures"
  [ "$failures" -eq 0 ]
}
trap 'kill $(jobs -p) 2>/dev/null || true' EXIT

case $session in
  sway)
    start_sway
    sway --version
    swaymsg -q 'exec foot --app-id=window-one sleep 600'
    wait_for "a window has the keyboard" is window-one focused
    whole=$(work_area)

    section "the default panel as a layer surface"
    start_core
    wait_for "the core uses layer-shell" said 'backend linux-layer-shell'
    wait_for "its page is drawn" drawn panel
    check "windows start below it" "$(work_area)" "0,$panel 1920x$((1080 - panel))"
    check "the window kept the keyboard" "$(focused)" window-one
    grep -E 'warning|error|surface' "$log" | sed 's/^/       /' || true

    section "a full-screen window"
    swaymsg -q 'fullscreen enable'; sleep 1
    picture "$out/sway-fullscreen.png"
    check "covers the panel" "$(cmp -s "$out/sway-panel.png" "$out/sway-fullscreen.png" && echo no || echo yes)" yes
    swaymsg -q 'fullscreen disable'

    section "the scale changes"
    for scale in 1.25 2 1; do
      swaymsg -q "output HEADLESS-1 scale $scale"
      wait_for "the core noticed scale $scale" said "at $(jq -n "$scale * 100") %"
      sleep 2
      wait_for "the page is drawn at $scale" drawn "scale-$scale"
    done
    check "windows start below it again" "$(work_area)" "0,$panel 1920x$((1080 - panel))"

    section "a second display comes and the first one goes"
    swaymsg -q create_output
    wait_for "the core noticed it" said ' 2 display(s)'
    sleep 2
    check "the panel stayed on the first" "$(work_area HEADLESS-1)" "0,$panel 1920x$((1080 - panel))"
    swaymsg -q 'output HEADLESS-1 disable'
    wait_for "the panel moved to the other" panel_on HEADLESS-2
    swaymsg -q 'output HEADLESS-1 enable'
    sleep 2
    # Wayland knows no primary display. It is the one that was there first.
    check "and stays there" "$(panel_on HEADLESS-1 || echo no)" no
    # Its new window has a new page, which starts a moment after it.
    pgrep WebKitWebProces > "$XDG_RUNTIME_DIR/old-pages"
    swaymsg -q 'output HEADLESS-2 unplug'
    wait_for "it is back when the other goes" panel_on HEADLESS-1
    wait_for "with a new page" new_page "$XDG_RUNTIME_DIR/old-pages"
    sleep 1
    wait_for "its page is drawn there" drawn back

    section "the pages' processes die"
    pkill -9 WebKitWebProces
    wait_for "the core noticed" said 'its page stopped'
    sleep 1
    wait_for "the page is drawn again" drawn after-crash

    section "SIGTERM"
    kill -TERM "$core"
    stopped session-ending
    check "the work area is back" "$(work_area)" "$whole"

    section "killed"
    start_core
    wait_for "the panel is there" is "0,$panel 1920x$((1080 - panel))" work_area
    kill -9 "$core"
    wait "$core" 2> /dev/null || true
    wait_for "the work area is back" is "$whole" work_area
    wait_for "no page is left" is 0 pages_left
    ;;

  weston | gnome)
    export XDG_SESSION_TYPE=wayland WAYLAND_DISPLAY=wayland-glint
    if [ "$session" = gnome ]; then
      export XDG_CURRENT_DESKTOP=GNOME HOME=$XDG_RUNTIME_DIR
      gnome-shell --version
      gnome-shell --headless --no-x11 --virtual-monitor 1280x800 \
        --wayland-display "$WAYLAND_DISPLAY" > "$out/gnome.log" 2>&1 &
      picture() {
        gdbus call --session --dest org.gnome.Shell.Screenshot \
          --object-path /org/gnome/Shell/Screenshot \
          --method org.gnome.Shell.Screenshot.Screenshot false false "$1"
      }
    else
      export XDG_CURRENT_DESKTOP=weston
      weston --backend=headless --renderer=pixman --debug --socket="$WAYLAND_DISPLAY" \
        --idle-time=0 --width=1280 --height=800 > "$out/weston.log" 2>&1 &
      picture() {
        (cd "$XDG_RUNTIME_DIR" && rm -f wayland-screenshot-*.png &&
          XDG_PICTURES_DIR=$XDG_RUNTIME_DIR weston-screenshooter &&
          mv wayland-screenshot-*.png "$1")
      }
    fi
    wait_for "$session runs" test -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"
    sleep 3

    section "an ordinary window, because the compositor has no layer-shell"
    start_core
    wait_for "the core uses windows" said 'backend linux-window'
    wait_for "the panel's page runs" has_page
    check "nothing is reserved" "$(grep -c ' 0 reservation' "$log")" 1
    sleep 3
    picture "$out/$session-window.png" || echo "       no picture here"
    grep -E 'warning|error|surface' "$log" | sed 's/^/       /' || true
    kill -INT "$core"
    stopped session-ending
    ;;

  *)
    start_x11
    whole=$(x11_work_area)
    echo "work area before: $whole"
    IFS=, read -r left _ width height <<< "$whole"

    section "the default panel as a dock"
    start_core
    wait_for "the core uses X11" said 'backend linux-x11'
    wait_for "the panel is a dock" is 1 count x11_windows DOCK
    dock=$(x11_windows DOCK)
    wait_for "it is at the top" is "1280x$panel+0+0" geometry "$dock"
    wait_for "its page is drawn" drawn panel
    wait_for "windows start below it" is "$left,$panel,$width,$((height - panel))" x11_work_area
    xprop -id "$dock" _NET_WM_STRUT_PARTIAL _NET_WM_STATE | sed 's/^/       /'
    grep -E 'warning|error|surface' "$log" | sed 's/^/       /' || true

    section "a click on the page switches the workspace"
    workspace() { xprop -root _NET_CURRENT_DESKTOP | sed 's/.*= //'; }
    xdotool mousemove 147 $((panel / 2)) click 1
    wait_for "the second one is active" is 1 workspace
    wait_for "the page shows it" drawn workspace
    xdotool mousemove 115 $((panel / 2)) click 1
    wait_for "the first one is active again" is 0 workspace

    section "a click opens the launcher, Escape closes it"
    xdotool mousemove 40 $((panel / 2)) click 1
    wait_for "the launcher is there" is 1 count x11_windows UTILITY launcher
    sleep 2
    picture "$out/$session-launcher.png"
    launcher=$(x11_windows UTILITY launcher)
    echo "       launcher $(geometry "$launcher")"
    wait_for "it has the keyboard" is "$((launcher))" xdotool getactivewindow
    xdotool key Escape
    wait_for "it is closed" is 0 count x11_windows UTILITY launcher

    section "the profile changes"
    for _ in 1 2 3 4 5; do
      for change in safe-mode "theme use default"; do
        # shellcheck disable=SC2086 # two or three words
        "$glint" $change > "$out/$session-change.log" 2>&1 || {
          echo "  FAIL glint $change"
          failures=$((failures + 1))
          sed 's/^/       /' "$out/$session-change.log"
        }
        sleep 1
        check "one panel after $change" "$(count x11_windows DOCK)" 1
        check "windows start below it" "$(x11_work_area)" "$left,$panel,$width,$((height - panel))"
      done
    done

    section "a full-screen window"
    xterm -fullscreen -e sleep 60 & fullscreen=$!
    wait_for "the panel hides" is 0 count x11_windows DOCK
    kill "$fullscreen"
    wait_for "the panel comes back" is 1 count x11_windows DOCK

    section "SIGTERM"
    kill -TERM "$core"
    stopped session-ending
    wait_for "the work area is back" is "$whole" x11_work_area
    ;;
esac
finish
