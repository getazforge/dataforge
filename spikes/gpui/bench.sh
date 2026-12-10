#!/usr/bin/env bash
# Runs every benchmark scenario on a private Xvfb display, so no window appears
# on the desktop. Usage: ./bench.sh [rounds]
set -euo pipefail

rounds=${1:-3}
binary=${CARGO_TARGET_DIR:-$HOME/.cache/dataforge-target}/release/df-spike-gpui
display=:97

for round in $(seq "$rounds"); do
  for scenario in grid-scroll grid-jump tree typing; do
    Xvfb "$display" -screen 0 1920x1080x24 -nolisten tcp >/dev/null 2>&1 &
    xvfb=$!
    sleep 1
    load=$(cut -d' ' -f1 /proc/loadavg)
    # GPUI picks Wayland whenever WAYLAND_DISPLAY is set; drop it so the window
    # opens on the private X display and never on the desktop.
    result=$(env -u WAYLAND_DISPLAY XDG_SESSION_TYPE=x11 DISPLAY=$display \
      timeout 90 "$binary" --bench "$scenario" 2>/dev/null || true)
    echo "round=$round load=$load $result"
    kill "$xvfb" 2>/dev/null || true
    wait "$xvfb" 2>/dev/null || true
  done
done
