#!/bin/sh
# Checks what cua-driver can do on the sway Wayland session inside the cua-xfce container.
# Run as root after setup.sh has brought the session up (see README.md).
#
#   sh /root/wayland/driver-check.sh
#
# Verified result, cua-driver 0.12.3 on sway (no cua-compositor, no portal backend):
#   PASS  foreground pointer click by pixel (wlr virtual-pointer + foreign-toplevel activation)
#   FAIL  foreground keyboard (libei over the desktop portal; no RemoteDesktop backend is installed)
#   FAIL  background input (needs cua-compositor, which this image does not ship)
# The script exits 0 only when the pointer check passes. The two FAIL lines are expected
# until their dependencies exist, and the script prints the driver's own reason for each.
set -eu
DRIVER=/opt/venv/lib/python3.13/site-packages/cua_driver/bin/cua-driver
DESK_USER=${DESK_USER:-cua}
# AT-SPI frames are measured inside the window, but pixel input uses screenshot coordinates, which
# include the 27 px title bar of the fixture window. Measured by comparing "Press Me" (AT-SPI
# frame y=8, h=34; screenshot centre y=52) with the screenshot.
TITLEBAR_PX=${TITLEBAR_PX:-27}
HOME_DIR=/home/$DESK_USER
DIR=$HOME_DIR/atspi
. "$HOME_DIR/wayland-session.env"

drv() { # drv <tool> <json-args>
    runuser -u "$DESK_USER" -- env HOME="$HOME_DIR" XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
        WAYLAND_DISPLAY="$WAYLAND_DISPLAY" DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" \
        AT_SPI_BUS_ADDRESS="$AT_SPI_BUS_ADDRESS" CUA_DRIVER_RS_ENABLE_WAYLAND=1 \
        timeout 90 "$DRIVER" call "$1" "$2"
}

field() { # field <json-file> <python expression over d>
    python3 -c "import json,sys; d=json.load(open('$1')); print($2)"
}

for p in $(pgrep -f "python3 -u .*fixture_window.py" || true); do kill "$p"; done
sleep 2
cd "$DIR"
runuser -u "$DESK_USER" -- env HOME="$HOME_DIR" XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
    WAYLAND_DISPLAY="$WAYLAND_DISPLAY" DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" \
    AT_SPI_BUS_ADDRESS="$AT_SPI_BUS_ADDRESS" DISPLAY=:1 XAUTHORITY="$HOME_DIR/.Xauthority" \
    GDK_BACKEND=wayland GTK_MODULES=atk-bridge GNOME_ACCESSIBILITY=1 \
    setsid nohup /opt/venv/bin/python3 -u fixture/fixture_window.py </dev/null >"$DIR/fixture-wl.log" 2>&1 &
for i in $(seq 1 15); do grep -q READY "$DIR/fixture-wl.log" 2>/dev/null && break; sleep 1; done
grep -q READY "$DIR/fixture-wl.log" || { echo "fixture did not start"; exit 1; }
sleep 2

SOCK=$HOME_DIR/.cache/cua-driver/cua-driver.sock
pkill -u "$DESK_USER" -f "cua-driver serve" 2>/dev/null || true
runuser -u "$DESK_USER" -- env HOME="$HOME_DIR" XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
    WAYLAND_DISPLAY="$WAYLAND_DISPLAY" DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" \
    AT_SPI_BUS_ADDRESS="$AT_SPI_BUS_ADDRESS" CUA_DRIVER_RS_ENABLE_WAYLAND=1 \
    setsid nohup "$DRIVER" serve --socket "$SOCK" </dev/null >"$DIR/cua-driver-serve.log" 2>&1 &
trap 'pkill -u "$DESK_USER" -f "cua-driver serve" 2>/dev/null || true' EXIT
sleep 5

drv list_windows '{}' > /tmp/cuad-windows.json
read -r PID WID <<EOF2
$(field /tmp/cuad-windows.json "[(w['pid'], w['window_id']) for w in d['windows'] if 'fixture' in w['title']][0][0], [(w['pid'], w['window_id']) for w in d['windows'] if 'fixture' in w['title']][0][1]")
EOF2
W="\"pid\":$PID,\"window_id\":$WID"

drv get_window_state "{$W}" > /tmp/cuad-state.json
read -r X Y <<EOF2
$(field /tmp/cuad-state.json "(lambda e: '%d %d' % (e['frame']['x']+e['frame']['w']//2, e['frame']['y']+e['frame']['h']//2+$TITLEBAR_PX))([e for e in d['elements'] if e.get('role')=='check box' and e.get('label')=='Toggle Me'][0])")
EOF2

drv click "{$W,\"x\":$X,\"y\":$Y,\"delivery_mode\":\"foreground\"}" > /tmp/cuad-click.json
drv get_window_state "{$W}" > /tmp/cuad-after.json
STATUS=$(field /tmp/cuad-after.json "[l for l in d['tree_markdown'].splitlines() if 'status:' in l][0].strip()")
case "$STATUS" in
    *"check on"*) echo "PASS foreground pointer click toggled the check box ($STATUS)" ;;
    *) echo "FAIL foreground pointer click did not toggle the check box ($STATUS)"; exit 1 ;;
esac

if drv type_text "{$W,\"text\":\"x\",\"delivery_mode\":\"foreground\"}" > /tmp/cuad-type.json 2>&1 \
    && ! grep -q '"code"' /tmp/cuad-type.json && ! grep -q "did not become ready" /tmp/cuad-type.json; then
    echo "PASS foreground keyboard"
else
    echo "FAIL foreground keyboard: $(head -c 200 /tmp/cuad-type.json | tr '\n' ' ')"
fi
if drv type_text "{$W,\"text\":\"x\"}" > /tmp/cuad-bg.json 2>&1 && ! grep -q '"code"' /tmp/cuad-bg.json; then
    echo "PASS background keyboard"
else
    echo "FAIL background keyboard: $(grep -o '"detail": "[^"]*"' /tmp/cuad-bg.json | head -1)"
fi
