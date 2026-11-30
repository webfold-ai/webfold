#!/usr/bin/env bash
set -euo pipefail

cleanup() {
    [[ -n "${FIXTURE_PID:-}" ]] && kill "$FIXTURE_PID" 2>/dev/null || true
    [[ -n "${DBUS_SESSION_BUS_PID:-}" ]] && kill "$DBUS_SESSION_BUS_PID" 2>/dev/null || true
    [[ -n "${XVFB_PID:-}" ]] && kill "$XVFB_PID" 2>/dev/null || true
}
trap cleanup EXIT

Xvfb "${DISPLAY:-:99}" -screen 0 1280x800x24 +extension RANDR -nolisten tcp >/tmp/xvfb.log 2>&1 &
XVFB_PID=$!

for _ in $(seq 1 50); do
    [[ -S "/tmp/.X11-unix/X${DISPLAY#:}" ]] && break
    sleep 0.1
done

eval "$(dbus-launch --sh-syntax)"
export DBUS_SESSION_BUS_ADDRESS DBUS_SESSION_BUS_PID

if [[ "${LAUNCH_FIXTURE:-1}" == "1" ]]; then
    "${FIXTURE:-gtk4-demo}" >/tmp/fixture.log 2>&1 &
    FIXTURE_PID=$!
    sleep 0.5
fi

exec "$@"
