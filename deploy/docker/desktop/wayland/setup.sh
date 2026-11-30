#!/bin/sh
# Brings up the desktop stack the AT-SPI2-cua live tests need on a Wayland session, inside the
# cua-xfce container. Run as root. Everything except the root-owned steps runs as $DESK_USER.
#
#   sh deploy/docker/desktop/wayland/setup.sh            # session bus, AT-SPI, sway, virtual input
#   FIXTURE=1 sh deploy/docker/desktop/wayland/setup.sh  # also starts the GTK fixture window the live tests drive
#
# Order matters and each step is checked before the next:
#   1. packages (skipped when already installed)
#   2. a session D-Bus daemon that stays up after this script exits
#   3. at-spi-bus-launcher and the registry on that bus, then org.a11y.Bus answering
#   4. sway on the headless wlroots backend with pixman rendering
#   5. vinput: a virtual keyboard and pointer kept on the seat, so GTK gets focus
#
# The environment the tests need is written to /home/$DESK_USER/wayland-session.env. Source it,
# or pass the same variables, before running a live test.
set -eu

DESK_USER=${DESK_USER:-cua}
FIXTURE=${FIXTURE:-0}
HERE=$(cd "$(dirname "$0")" && pwd)
HOME_DIR=/home/$DESK_USER
BUILD=$HOME_DIR/wayland-input
UID_NUM=$(id -u "$DESK_USER")
RUN=/run/user/$UID_NUM
ENV_FILE=$HOME_DIR/wayland-session.env

as_desk() { runuser -u "$DESK_USER" -- env "$@"; }

wait_for() { # wait_for <seconds> <command...>: poll once a second until the command succeeds
    n=$1; shift
    while [ "$n" -gt 0 ]; do
        if "$@" >/dev/null 2>&1; then return 0; fi
        n=$((n - 1)); sleep 1
    done
    return 1
}

# 1. packages ---------------------------------------------------------------------------------
if ! command -v sway >/dev/null 2>&1 || ! command -v gcc >/dev/null 2>&1 \
   || [ ! -x /usr/libexec/at-spi-bus-launcher ] || [ ! -x /usr/libexec/at-spi2-registryd ] \
   || ! command -v dbus-daemon >/dev/null 2>&1; then
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        sway gcc libc6-dev libwayland-dev libwayland-bin wayland-protocols libxkbcommon-dev \
        at-spi2-core dbus-daemon
fi

mkdir -p "$BUILD" "$RUN"
chown "$DESK_USER:$DESK_USER" "$BUILD" "$RUN"
chmod 700 "$RUN"

# 5a. build the virtual input clients from the vendored protocol XML (no network needed) ----------
cd "$BUILD"
cp "$HERE/protocols/virtual-keyboard-unstable-v1.xml" "$HERE/protocols/wlr-virtual-pointer-unstable-v1.xml" .
for x in virtual-keyboard-unstable-v1 wlr-virtual-pointer-unstable-v1; do
    wayland-scanner client-header "$x.xml" "$x-client-protocol.h"
    wayland-scanner private-code "$x.xml" "$x-protocol.c"
done
cp "$HERE/vinput.c" "$HERE/vtype.c" .
gcc -O2 -Wall -o vinput vinput.c virtual-keyboard-unstable-v1-protocol.c \
    wlr-virtual-pointer-unstable-v1-protocol.c -lwayland-client -lxkbcommon
gcc -O2 -Wall -o vtype vtype.c virtual-keyboard-unstable-v1-protocol.c -lwayland-client -lxkbcommon
chown -R "$DESK_USER:$DESK_USER" "$BUILD"

# 2. session bus -----------------------------------------------------------------------------
SESSION_BUS="unix:path=$RUN/bus"
if ! as_desk XDG_RUNTIME_DIR="$RUN" DBUS_SESSION_BUS_ADDRESS="$SESSION_BUS" \
     gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
     --method org.freedesktop.DBus.ListNames >/dev/null 2>&1; then
    rm -f "$RUN/bus"
    as_desk XDG_RUNTIME_DIR="$RUN" setsid nohup dbus-daemon --session \
        --address="$SESSION_BUS" --nofork --nopidfile \
        </dev/null >"$HOME_DIR/session-bus.log" 2>&1 &
    wait_for 10 test -S "$RUN/bus" || { echo "session bus did not start"; exit 1; }
fi

# 3. AT-SPI launcher and registry on that bus --------------------------------------------------
A11Y_ENV="XDG_RUNTIME_DIR=$RUN DBUS_SESSION_BUS_ADDRESS=$SESSION_BUS"
if ! as_desk $A11Y_ENV gdbus call --session --dest org.a11y.Bus --object-path /org/a11y/bus \
     --method org.a11y.Bus.GetAddress >/dev/null 2>&1; then
    as_desk $A11Y_ENV setsid nohup /usr/libexec/at-spi-bus-launcher --launch-immediately \
        </dev/null >"$HOME_DIR/atspi-launcher.log" 2>&1 &
    wait_for 15 as_desk $A11Y_ENV gdbus call --session --dest org.a11y.Bus \
        --object-path /org/a11y/bus --method org.a11y.Bus.GetAddress || {
        echo "org.a11y.Bus did not answer on the session bus"; exit 1; }
fi
A11Y_BUS=$(as_desk $A11Y_ENV gdbus call --session --dest org.a11y.Bus \
    --object-path /org/a11y/bus --method org.a11y.Bus.GetAddress | sed "s/^('//;s/',)$//")
A11Y_PATH=${A11Y_BUS%%,*}
# The registry is per accessibility bus, so check it on the bus this session uses, not by name.
if ! as_desk $A11Y_ENV gdbus call --address "$A11Y_PATH" --dest org.a11y.atspi.Registry \
     --object-path /org/a11y/atspi/accessible/root \
     --method org.freedesktop.DBus.Properties.Get org.a11y.atspi.Accessible ChildCount >/dev/null 2>&1; then
    as_desk $A11Y_ENV setsid nohup /usr/libexec/at-spi2-registryd --use-gnome-session \
        </dev/null >"$HOME_DIR/registryd.log" 2>&1 &
    wait_for 10 as_desk $A11Y_ENV gdbus call --address "$A11Y_PATH" --dest org.a11y.atspi.Registry \
        --object-path /org/a11y/atspi/accessible/root \
        --method org.freedesktop.DBus.Properties.Get org.a11y.atspi.Accessible ChildCount || {
        echo "the AT-SPI registry did not answer on $A11Y_PATH"; exit 1; }
fi

# 4. sway --------------------------------------------------------------------------------------
mkdir -p "$HOME_DIR/.config/sway"
printf 'output HEADLESS-1 resolution 1024x768\n' > "$HOME_DIR/.config/sway/config"
chown -R "$DESK_USER:$DESK_USER" "$HOME_DIR/.config"
# A socket left behind by a dead compositor is not a running compositor: check the process.
if ! pgrep -x sway >/dev/null 2>&1; then
    rm -f "$RUN/wayland-1" "$RUN/wayland-1.lock"
    as_desk XDG_RUNTIME_DIR="$RUN" HOME="$HOME_DIR" WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 \
        WLR_RENDERER=pixman WLR_RENDERER_ALLOW_SOFTWARE=1 setsid nohup sway \
        -c "$HOME_DIR/.config/sway/config" </dev/null >"$HOME_DIR/sway.log" 2>&1 &
    wait_for 20 test -S "$RUN/wayland-1" || { echo "sway did not create wayland-1"; exit 1; }
fi

# 5b. virtual keyboard and pointer on the seat --------------------------------------------------
if ! pgrep -x vinput >/dev/null 2>&1; then
    as_desk XDG_RUNTIME_DIR="$RUN" WAYLAND_DISPLAY=wayland-1 HOME="$HOME_DIR" setsid nohup \
        "$BUILD/vinput" </dev/null >"$BUILD/vinput.log" 2>&1 &
    wait_for 10 grep -q "attached" "$BUILD/vinput.log" || { echo "vinput did not attach"; exit 1; }
fi

# 6. optional fixture window ----------------------------------------------------------------------
if [ "$FIXTURE" = "1" ] && ! pgrep -f "python3 -u .*fixture_window.py" >/dev/null 2>&1; then
    mkdir -p "$HOME_DIR/atspi/fixture"
    if [ -f "$HERE/fixture_window.py" ]; then
        cp "$HERE/fixture_window.py" "$HOME_DIR/atspi/fixture/"
    else
        cp "$HERE/../../../../src/crates/atspi-perception/tests/fixture/fixture_window.py" "$HOME_DIR/atspi/fixture/"
    fi
    chown -R "$DESK_USER:$DESK_USER" "$HOME_DIR/atspi"
    as_desk XDG_RUNTIME_DIR="$RUN" HOME="$HOME_DIR" WAYLAND_DISPLAY=wayland-1 GDK_BACKEND=wayland \
        GTK_MODULES=atk-bridge GNOME_ACCESSIBILITY=1 AT_SPI_BUS_ADDRESS="$A11Y_PATH" \
        DBUS_SESSION_BUS_ADDRESS="$SESSION_BUS" setsid nohup /opt/venv/bin/python3 -u \
        "$HOME_DIR/atspi/fixture/fixture_window.py" </dev/null >"$HOME_DIR/atspi/fixture.log" 2>&1 &
    wait_for 20 grep -q READY "$HOME_DIR/atspi/fixture.log" || { echo "fixture did not start"; exit 1; }
fi

# environment for the tests -----------------------------------------------------------------------
cat > "$ENV_FILE" <<ENV
export XDG_RUNTIME_DIR=$RUN
export WAYLAND_DISPLAY=wayland-1
export DBUS_SESSION_BUS_ADDRESS=$SESSION_BUS
export AT_SPI_BUS_ADDRESS=$A11Y_PATH
ENV
chown "$DESK_USER:$DESK_USER" "$ENV_FILE"

echo "session bus:   $SESSION_BUS"
echo "a11y bus:      $A11Y_PATH"
echo "wayland:       $(ls "$RUN" | grep '^wayland-[0-9]*$' | head -1)"
SWAY_SOCK=$(ls -t "$RUN"/sway-ipc*.sock | head -1)
echo "seat:          $(as_desk XDG_RUNTIME_DIR="$RUN" SWAYSOCK="$SWAY_SOCK" swaymsg -t get_seats | grep -o '"capabilities": [0-9]*')"
echo "environment:   $ENV_FILE"
