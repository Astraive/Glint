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
  if grep -q waiting_for_content_process_kill "$out/smoke.txt"; then
    ps -axo pid,rss,comm | grep -E 'com.apple.WebKit|spike-macos-overlay' | grep -v grep || true
    # The newest one is this spike's; Safari must not lose its tabs.
    pkill -9 -n -f com.apple.WebKit.WebContent || true
    break
  fi
  kill -0 "$smoke" 2>/dev/null || break
  sleep 0.2
done
status=0
wait "$smoke" || status=$?
cat "$out/smoke.txt" "$out/smoke.err"
echo "smoke exit code = $status"

echo "== screen while the panel runs =="
"$spike" 2>/dev/null &
panel=$!
sleep 6
screencapture -x "$out/screen.png" || echo "screencapture is not permitted here"
kill -9 "$panel"
sleep 2
echo "content processes left after kill -9: $(pgrep -f com.apple.WebKit.WebContent | wc -l | tr -d ' ')"
exit "$status"
