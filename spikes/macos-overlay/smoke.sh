#!/usr/bin/env bash
# Runs the SPK-005 spike in the logged-in session of this Mac and records what
# the window server shows. A hosted virtual machine is no evidence for real
# hardware (ADR 0002). The wallpaper is changed for a second and restored.
# usage: smoke.sh <spike binary> <output directory>
set -euo pipefail
spike=$1
out=$2
mkdir -p "$out"
image=$(cd "$(dirname "$0")/../webview2-baseline/assets/img" && pwd)/probe.png

echo "== self-check =="
sw_vers
"$spike" --smoke --wallpaper "$image" > "$out/smoke.txt" 2> "$out/smoke.err" &
smoke=$!
# Kill the renderer when the spike asks for it, as a crash would.
for _ in $(seq 600); do
  renderer=$(sed -n 's/^smoke.kill_content_process = //p' "$out/smoke.txt")
  if [ -n "$renderer" ]; then
    # Process ID, resident size in KiB, command. WebKit's processes belong to
    # launchd, so other applications' ones are listed as well.
    pgrep -f 'com.apple.WebKit|spike-macos-overlay' | xargs ps -o pid,rss,comm -p
    kill -9 "$renderer"
    break
  fi
  kill -0 "$smoke" 2>/dev/null || break
  sleep 0.2
done
status=0
wait "$smoke" || status=$?
cat "$out/smoke.txt" "$out/smoke.err"
echo "smoke exit code = $status"

echo "== the default theme through the glint:// origin =="
theme=$(cd "$(dirname "$0")/../../themes/default" && pwd)
"$spike" --smoke --theme "$theme" || status=1
"$spike" --theme "$theme" 2>/dev/null &
panel=$!
sleep 6
screencapture -x "$out/theme.png" || echo "screencapture is not permitted here"
kill -9 "$panel"

echo "== screen while the panel runs =="
"$spike" 2>/dev/null &
panel=$!
sleep 6
screencapture -x "$out/screen.png" || echo "screencapture is not permitted here"
before=$(pgrep -f com.apple.WebKit.WebContent | wc -l | tr -d ' ')
kill -9 "$panel"
sleep 2
echo "content processes before and after kill -9: $before, $(pgrep -f com.apple.WebKit.WebContent | wc -l | tr -d ' ')"
exit "$status"
