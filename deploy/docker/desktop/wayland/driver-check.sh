#!/bin/sh
# Checks what cua-driver can do on the sway Wayland session inside the cua-xfce container.
# Run as root. It brings the session up itself (setup.sh with FIXTURE=1), so the script and the
# fixture must be in /root/wayland (see README.md).
#
#   sh /root/wayland/driver-check.sh
#
# Verified result, cua-driver 0.12.3 on sway (no cua-compositor, no portal backend):
#   PASS  foreground pointer click by pixel (wlr virtual-pointer + foreign-toplevel activation)
#   FAIL  foreground keyboard (libei over the desktop portal; no RemoteDesktop backend is installed)
#   FAIL  background keyboard (needs cua-compositor, which this image does not ship)
# A keyboard check passes only when the typed text is read back from the window's accessibility
# tree. A command that returns success without that read-back does not count.
# The script exits 0 only when the pointer check passes.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
DRIVER=/opt/venv/lib/python3.13/site-packages/cua_driver/bin/cua-driver
DESK_USER=${DESK_USER:-cua}
HOME_DIR=/home/$DESK_USER
DIR=$HOME_DIR/atspi
SOCK=$HOME_DIR/.cache/cua-driver/cua-driver.sock
# AT-SPI frames are measured inside the window, but pixel input uses screenshot coordinates, which
# include the 27 px title bar of the fixture window. Measured by comparing "Press Me" (AT-SPI
# frame y=8, h=34; screenshot centre y=52) with the screenshot.
TITLEBAR_PX=${TITLEBAR_PX:-27}

# Root-owned private directory for every intermediate file. The desktop user cannot pre-create
# symlinks here, because it is not writable by that user.
WORK=$(mktemp -d)
trap 'pkill -u "$DESK_USER" -f "cua-driver serve" 2>/dev/null || true; rm -rf "$WORK"' EXIT

drv() { # drv <tool> <json-args>
    runuser -u "$DESK_USER" -- env HOME="$HOME_DIR" XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
        WAYLAND_DISPLAY="$WAYLAND_DISPLAY" DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" \
        AT_SPI_BUS_ADDRESS="$AT_SPI_BUS_ADDRESS" CUA_DRIVER_RS_ENABLE_WAYLAND=1 \
        timeout 90 "$DRIVER" call "$1" "$2"
}

field() { # field <json-file> <python expression over d>
    python3 -c "import json,sys; d=json.load(open('$1')); print($2)"
}

# Bring the session and the fixture up. setup.sh copies the fixture from its own directory and
# waits for READY, so an old fixture is stopped first to make sure this run gets a fresh one.
pkill -f "python3 -u .*fixture_window.py" 2>/dev/null || true
sleep 2
FIXTURE=1 sh "$HERE/setup.sh" >"$WORK/setup.log" 2>&1 || { cat "$WORK/setup.log"; echo "setup.sh failed"; exit 1; }

# The session file is owned by the desktop user, so it is read as data and never sourced. Only the
# four variables this script uses are taken, and each value is passed as an argument, not evaluated.
XDG_RUNTIME_DIR= WAYLAND_DISPLAY= DBUS_SESSION_BUS_ADDRESS= AT_SPI_BUS_ADDRESS=
while IFS= read -r line; do
    case "$line" in
        "export XDG_RUNTIME_DIR="*) XDG_RUNTIME_DIR=${line#export XDG_RUNTIME_DIR=} ;;
        "export WAYLAND_DISPLAY="*) WAYLAND_DISPLAY=${line#export WAYLAND_DISPLAY=} ;;
        "export DBUS_SESSION_BUS_ADDRESS="*) DBUS_SESSION_BUS_ADDRESS=${line#export DBUS_SESSION_BUS_ADDRESS=} ;;
        "export AT_SPI_BUS_ADDRESS="*) AT_SPI_BUS_ADDRESS=${line#export AT_SPI_BUS_ADDRESS=} ;;
    esac
done < "$HOME_DIR/wayland-session.env"
for v in XDG_RUNTIME_DIR WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS AT_SPI_BUS_ADDRESS; do
    eval "[ -n \"\${$v}\" ]" || { echo "wayland-session.env does not set $v"; exit 1; }
done

pkill -u "$DESK_USER" -f "cua-driver serve" 2>/dev/null || true
runuser -u "$DESK_USER" -- env HOME="$HOME_DIR" XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
    WAYLAND_DISPLAY="$WAYLAND_DISPLAY" DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" \
    AT_SPI_BUS_ADDRESS="$AT_SPI_BUS_ADDRESS" CUA_DRIVER_RS_ENABLE_WAYLAND=1 \
    setsid nohup "$DRIVER" serve --socket "$SOCK" </dev/null >"$DIR/cua-driver-serve.log" 2>&1 &
for i in $(seq 1 20); do
    drv list_windows '{}' > "$WORK/windows.json" 2>/dev/null && break
    sleep 1
done

read -r PID WID <<EOF2
$(field "$WORK/windows.json" "[(w['pid'], w['window_id']) for w in d['windows'] if 'fixture' in w['title']][0][0], [(w['pid'], w['window_id']) for w in d['windows'] if 'fixture' in w['title']][0][1]")
EOF2
W="\"pid\":$PID,\"window_id\":$WID"

drv get_window_state "{$W}" > "$WORK/state.json"
read -r X Y <<EOF2
$(field "$WORK/state.json" "(lambda e: '%d %d' % (e['frame']['x']+e['frame']['w']//2, e['frame']['y']+e['frame']['h']//2+$TITLEBAR_PX))([e for e in d['elements'] if e.get('role')=='check box' and e.get('label')=='Toggle Me'][0])")
EOF2

drv click "{$W,\"x\":$X,\"y\":$Y,\"delivery_mode\":\"foreground\"}" > "$WORK/click.json"
drv get_window_state "{$W}" > "$WORK/after.json"
STATUS=$(field "$WORK/after.json" "[l for l in d['tree_markdown'].splitlines() if 'status:' in l][0].strip()")
case "$STATUS" in
    *"check on"*) echo "PASS foreground pointer click toggled the check box ($STATUS)" ;;
    *) echo "FAIL foreground pointer click did not toggle the check box ($STATUS)"; exit 1 ;;
esac

# Keyboard: focus the entry with a pointer click, send a unique token, then read it back.
drv get_window_state "{$W}" > "$WORK/state.json"
read -r EX EY <<EOF2
$(field "$WORK/state.json" "(lambda e: '%d %d' % (e['frame']['x']+e['frame']['w']//2, e['frame']['y']+e['frame']['h']//2+$TITLEBAR_PX))([e for e in d['elements'] if e.get('role')=='text'][0])")
EOF2
drv click "{$W,\"x\":$EX,\"y\":$EY,\"delivery_mode\":\"foreground\"}" > "$WORK/focus.json"

keyboard_check() { # keyboard_check <label> <extra json fragment, e.g. ,"delivery_mode":"foreground">
    label=$1
    token="kbprobe$(date +%s%N)"
    if ! drv type_text "{$W,\"text\":\"$token\"$2}" > "$WORK/type.json" 2>&1 \
        || grep -q '"code"\|did not become ready' "$WORK/type.json"; then
        echo "FAIL $label: $(tr '\n' ' ' < "$WORK/type.json" | cut -c1-200)"
        return
    fi
    sleep 1
    drv get_window_state "{$W}" > "$WORK/typed.json"
    if grep -q "$token" "$WORK/typed.json"; then
        echo "PASS $label: typed text read back from the accessibility tree"
    else
        echo "FAIL $label: the command returned without error, but the typed text is not in the accessibility tree"
    fi
}

keyboard_check "foreground keyboard" ',"delivery_mode":"foreground"'
keyboard_check "background keyboard" ''
