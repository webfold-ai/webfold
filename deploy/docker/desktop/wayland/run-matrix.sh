#!/bin/sh
# Runs the live checks on both desktops inside the cua-xfce container and exits non-zero on the
# first failure. Expects the static musl test and adapter binaries in /home/cua/atspi (see README).
#
#   sh deploy/docker/desktop/wayland/run-matrix.sh            # X11 matrix, then Wayland matrix
#   sh deploy/docker/desktop/wayland/run-matrix.sh x11        # X11 only
#   sh deploy/docker/desktop/wayland/run-matrix.sh wayland    # Wayland only
#
# Each matrix replaces the running fixture window with its own, because the AT-SPI suite needs
# exactly one in-scope window. Run as root.
set -eu
WHICH=${1:-all}
DESK_USER=${DESK_USER:-cua}
HOME_DIR=/home/$DESK_USER
DIR=$HOME_DIR/atspi
HERE=$(cd "$(dirname "$0")" && pwd)

[ -f "$HOME_DIR/wayland-session.env" ] || { echo "run setup.sh first"; exit 1; }
. "$HOME_DIR/wayland-session.env"
cp "$HERE/adapter_check.py" "$DIR/adapter_check.py"
chown "$DESK_USER:$DESK_USER" "$DIR/adapter_check.py"

stop_fixtures() {
    for p in $(pgrep -f "python3 -u .*fixture_window.py" || true); do kill "$p"; done
    sleep 2
}

run_as_desk() { # run_as_desk <env...> -- <command...>
    runuser -u "$DESK_USER" -- env HOME="$HOME_DIR" "$@"
}

x11_matrix() {
    echo "== X11"
    cd "$DIR"
    stop_fixtures
    run_as_desk DISPLAY=:1 XAUTHORITY="$HOME_DIR/.Xauthority" GDK_BACKEND=x11 GTK_MODULES=atk-bridge \
        GNOME_ACCESSIBILITY=1 AT_SPI_BUS_ADDRESS="$AT_SPI_BUS_ADDRESS" \
        DBUS_SESSION_BUS_ADDRESS="$DBUS_SESSION_BUS_ADDRESS" XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" \
        setsid nohup /opt/venv/bin/python3 -u fixture/fixture_window.py \
        </dev/null >"$DIR/fixture-x11.log" 2>&1 &
    for i in $(seq 1 15); do grep -q READY "$DIR/fixture-x11.log" 2>/dev/null && break; sleep 1; done
    grep -q READY "$DIR/fixture-x11.log" || { echo "X11 fixture did not start:"; tail -5 "$DIR/fixture-x11.log"; exit 1; }
    X="env DISPLAY=:1 XAUTHORITY=$HOME_DIR/.Xauthority AT_SPI_BUS_ADDRESS=$AT_SPI_BUS_ADDRESS DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR"
    cd "$DIR"
    run_as_desk $X ATSPI_LIVE_FIXTURE=1 ./live_desktop --test-threads=1
    run_as_desk $X ATSPI_LIVE_FIXTURE=1 ./live_x11
    run_as_desk $X python3 adapter_check.py ./cua-adapter --xtest
}

wayland_matrix() {
    echo "== Wayland"
    stop_fixtures
    FIXTURE=1 sh "$HERE/setup.sh" >/dev/null || { echo "setup.sh failed"; exit 1; }
    cd "$DIR"
    W="env XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR WAYLAND_DISPLAY=$WAYLAND_DISPLAY AT_SPI_BUS_ADDRESS=$AT_SPI_BUS_ADDRESS DBUS_SESSION_BUS_ADDRESS=$DBUS_SESSION_BUS_ADDRESS"
    run_as_desk $W ATSPI_LIVE_FIXTURE=1 ./live_desktop --test-threads=1
    run_as_desk $W ATSPI_LIVE_FIXTURE=1 ./live_wayland
    run_as_desk $W python3 adapter_check.py ./cua-adapter --wayland
}

case "$WHICH" in
    all) x11_matrix; wayland_matrix ;;
    x11) x11_matrix ;;
    wayland) wayland_matrix ;;
    *) echo "usage: run-matrix.sh [all|x11|wayland]"; exit 2 ;;
esac
echo "matrix: all checks passed ($WHICH)"
