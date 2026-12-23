#!/usr/bin/env bash
set -uo pipefail
daemon=$(realpath "$1"); out=$2; mkdir -p "$out"
if [ -z "${IN:-}" ]; then
  XDG_RUNTIME_DIR=$(mktemp -d); chmod 700 "$XDG_RUNTIME_DIR"; export XDG_RUNTIME_DIR IN=1
  exec dbus-run-session -- "$0" "$daemon" "$out"
fi
export WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 XDG_CURRENT_DESKTOP=sway XDG_SESSION_TYPE=wayland
unset DISPLAY WAYLAND_DISPLAY
cat > "$XDG_RUNTIME_DIR/sway.conf" <<'CONF'
output HEADLESS-1 resolution 1920x1080 position 0 0 scale 1
output * bg #000000 solid_color
default_border none
exec sh -c 'echo "$SWAYSOCK $WAYLAND_DISPLAY" > "$XDG_RUNTIME_DIR/ready"'
CONF
sway -c "$XDG_RUNTIME_DIR/sway.conf" > "$out/sway.log" 2>&1 &
while ! [ -s "$XDG_RUNTIME_DIR/ready" ]; do sleep 0.1; done
read -r SWAYSOCK WAYLAND_DISPLAY < "$XDG_RUNTIME_DIR/ready"; export SWAYSOCK WAYLAND_DISPLAY
light() { grim -o HEADLESS-1 "$out/try-$1.png"; convert "$out/try-$1.png" -crop x40+0+0 +repage -colorspace Gray -threshold 60% -format '%[fx:int(mean*w*h)]' info:; }
n=0
try() { # try <name> <change> <VAR=value>...
  n=$((n+1)); local name=$1 change=$2; shift 2
  swaymsg -q 'output HEADLESS-1 mode 1920x1080 scale 1'
  mkfifo "$XDG_RUNTIME_DIR/in$n"; exec 9<> "$XDG_RUNTIME_DIR/in$n"
  env GLINT_HOME="$XDG_RUNTIME_DIR/home$n" "$@" "$daemon" < "$XDG_RUNTIME_DIR/in$n" > "$out/try-$name.log" 2>&1 9>&- &
  local core=$!
  sleep 4; local a b c; a=$(light "$name-start")
  eval "$change"; sleep 4; b=$(light "$name-after"); sleep 5; c=$(light "$name-later")
  echo "RESULT $name: start $a, after $b, later $c, pages $(pgrep -c WebKitWebProces)"
  kill -TERM $core; wait $core
}
scale="swaymsg -q 'output HEADLESS-1 scale 1.25'"
try baseline "$scale"
try nothing true
try mode "swaymsg -q 'output HEADLESS-1 mode 1600x900'"
try fullscreen "foot --fullscreen sleep 2 & sleep 1"
try scale2 "swaymsg -q 'output HEADLESS-1 scale 2'"
try settle "$scale" GLINT_TRY_SETTLE=1500
try nodmabuf "$scale" WEBKIT_DISABLE_DMABUF_RENDERER=1
try nocompositing "$scale" WEBKIT_DISABLE_COMPOSITING_MODE=1
try cairo "$scale" GSK_RENDERER=cairo
try cpuskia "$scale" WEBKIT_SKIA_ENABLE_CPU_RENDERING=1
try crash 'kill -9 $(pgrep WebKitWebProces)'
kill %1
