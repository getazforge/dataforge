#!/usr/bin/env bash
# Checks that a packaged app opens its window: scripts/smoke-linux.sh <command> [args]
# Runs it on a virtual display, away from the source tree and with an empty home folder.
# Needs xvfb-run, xwininfo and xprop.
set -euo pipefail
if [ -z "${SMOKE_DISPLAY_READY:-}" ]; then
    SMOKE_DISPLAY_READY=1 exec xvfb-run --auto-servernum \
        --server-args="-screen 0 1920x1080x24 -nolisten tcp" "$0" "$@"
fi

home=$(mktemp -d)
log="$home/output"
cd /
env -u WAYLAND_DISPLAY -u XDG_CONFIG_HOME -u XDG_DATA_HOME -u XDG_CACHE_HOME \
    XDG_SESSION_TYPE=x11 HOME="$home" "$@" > "$log" 2>&1 &
app=$!
trap 'kill "$app" 2> /dev/null || true; wait "$app" 2> /dev/null || true; rm -rf "$home"' EXIT

for _ in $(seq 60); do
    window=$(xwininfo -root -tree | awk '/"dataforge" "dataforge"/ { print $1; exit }')
    [ -n "$window" ] && break
    kill -0 "$app" 2> /dev/null || break
    sleep 0.5
done
# A crash while drawing the first frames comes after the window exists.
sleep 3
if [ -z "$window" ] || ! kill -0 "$app" 2> /dev/null; then
    echo "the app opened no window or stopped; its output:" >&2
    cat "$log" >&2
    exit 1
fi
if ! xprop -id "$window" _NET_WM_ICON | grep -q 'Icon ('; then
    echo "the window has no icon" >&2
    exit 1
fi
echo "started: $*"
