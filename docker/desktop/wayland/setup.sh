#!/bin/sh
# Brings up a headless wlroots (sway) session for the Wayland live tests and cua-driver.
#
# Run as root inside the desktop container. The compositor and the test clients run as
# $DESK_USER (default: cua), because the AT-SPI bus and the X cookie belong to that user.
#
#   1. installs sway, a C toolchain and the Wayland headers (skipped when already present)
#   2. fetches the two wlroots protocol definitions and generates their bindings
#   3. builds vinput (keeps a virtual keyboard and pointer on the seat) and vtype (types text)
#   4. starts sway on the headless backend with pixman rendering, then vinput
#
# Without step 4's virtual keyboard the seat advertises no keyboard, GTK never sets the focused
# state, and focus-dependent live tests fail. That is an environment gap, not an adapter bug.
set -eu

DESK_USER=${DESK_USER:-cua}
HERE=$(cd "$(dirname "$0")" && pwd)
BUILD=/home/$DESK_USER/wayland-input
UID_NUM=$(id -u "$DESK_USER")
RUN=/run/user/$UID_NUM
PROTO_BASE=https://raw.githubusercontent.com/swaywm/wlroots/master/protocol

if ! command -v sway >/dev/null 2>&1 || ! command -v gcc >/dev/null 2>&1; then
    DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
        sway gcc libc6-dev libwayland-dev libwayland-bin wayland-protocols libxkbcommon-dev
fi

mkdir -p "$BUILD" "$RUN"
chown "$DESK_USER:$DESK_USER" "$BUILD" "$RUN"
chmod 700 "$RUN"

cd "$BUILD"
curl -sSfL -o virtual-keyboard-unstable-v1.xml "$PROTO_BASE/virtual-keyboard-unstable-v1.xml"
curl -sSfL -o wlr-virtual-pointer-unstable-v1.xml "$PROTO_BASE/wlr-virtual-pointer-unstable-v1.xml"
for x in virtual-keyboard-unstable-v1 wlr-virtual-pointer-unstable-v1; do
    wayland-scanner client-header "$x.xml" "$x-client-protocol.h"
    wayland-scanner private-code "$x.xml" "$x-protocol.c"
done
cp "$HERE/vinput.c" "$HERE/vtype.c" .
gcc -O2 -Wall -o vinput vinput.c virtual-keyboard-unstable-v1-protocol.c \
    wlr-virtual-pointer-unstable-v1-protocol.c -lwayland-client -lxkbcommon
gcc -O2 -Wall -o vtype vtype.c virtual-keyboard-unstable-v1-protocol.c \
    -lwayland-client -lxkbcommon
chown -R "$DESK_USER:$DESK_USER" "$BUILD"

# sway needs a config file; a single headless output is enough for the tests.
mkdir -p "/home/$DESK_USER/.config/sway"
printf 'output HEADLESS-1 resolution 1024x768\n' > "/home/$DESK_USER/.config/sway/config"
chown -R "$DESK_USER:$DESK_USER" "/home/$DESK_USER/.config"

cat > /usr/local/bin/wayland-session-cua <<INNER
#!/bin/sh
export XDG_RUNTIME_DIR=$RUN HOME=/home/$DESK_USER WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman WLR_RENDERER_ALLOW_SOFTWARE=1
cd /home/$DESK_USER
exec sway -c /home/$DESK_USER/.config/sway/config >/home/$DESK_USER/sway.log 2>&1
INNER
cat > /usr/local/bin/vinput-cua <<INNER
#!/bin/sh
export HOME=/home/$DESK_USER XDG_RUNTIME_DIR=$RUN WAYLAND_DISPLAY=wayland-1
exec $BUILD/vinput
INNER
chmod 755 /usr/local/bin/wayland-session-cua /usr/local/bin/vinput-cua

setsid nohup runuser -u "$DESK_USER" -- /usr/local/bin/wayland-session-cua </dev/null >/dev/null 2>&1 &
sleep 5
setsid nohup runuser -u "$DESK_USER" -- /usr/local/bin/vinput-cua </dev/null >"$BUILD/vinput.log" 2>&1 &
sleep 2
cat "$BUILD/vinput.log"
echo "wayland socket: $(ls "$RUN" | grep '^wayland-[0-9]*$' || echo none)"
