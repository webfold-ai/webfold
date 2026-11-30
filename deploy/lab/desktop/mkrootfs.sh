#!/usr/bin/env bash
# Builds the micro-VM guest root file system of the lab: $LAB_WORK/guest/rootfs.ext4
#
# It follows src/crates/computer-microvm/image/README.md: `/sbin/computer-guest-agent` is the init, Xvfb and
# xkbcomp are on the PATH, a busybox `/bin/sh` for workloads, a `computer` user (uid 1000), and the
# mount points the agent mounts onto. Differences from the production recipe (guest.nix, not buildable
# without Nix) are in docs/computers/lab.md: Xvfb and its libraries are the host's, not nixpkgs'.
#
# The image is created with `mke2fs -d`, which records the owner of each source file: run this as root
# (or under fakeroot) so everything in the image is owned by root.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=lib.sh
. "$here/lib.sh"
need mke2fs e2fsprogs
BB=$LAB_WORK/bin/busybox
AGENT=$LAB_WORK/musl/computer-guest-agent
[ -x "$BB" ] && [ -x "$AGENT" ] || die "run fetch.sh and build.sh first"
XVFB=$(command -v Xvfb || true); XKBCOMP=$(command -v xkbcomp || true)
[ -n "$XVFB" ] && [ -n "$XKBCOMP" ] || die "Xvfb and xkbcomp are needed (apt install xvfb x11-xkb-utils)"
[ "$(id -u)" = 0 ] || say "warning: not root: files in the image will be owned by uid $(id -u)"

st=$LAB_WORK/guest/rootfs-tree
rm -rf "$st"; mkdir -p "$st"
mkdir -p "$st"/{bin,sbin,usr/bin,usr/share/X11,etc,lib,lib64,proc,sys,dev/pts,dev/shm,run,tmp,home/computer,root}
chmod 1777 "$st/tmp"
cp "$BB" "$st/bin/busybox"
for a in $("$BB" --list); do [ "$a" = busybox ] || ln -sf busybox "$st/bin/$a"; done
install -m 0755 "$AGENT" "$st/sbin/computer-guest-agent"
[ -x "$LAB_WORK/musl/guest-probe" ] && install -m 0755 "$LAB_WORK/musl/guest-probe" "$st/usr/bin/guest-probe"
install -m 0755 "$LAB_WORK/musl/true" "$st/usr/bin/true"; ln -sf ../usr/bin/true "$st/bin/true"
printf 'root:x:0:0:root:/root:/bin/sh\ncomputer:x:1000:1000:computer:/home/computer:/bin/sh\n' >"$st/etc/passwd"
printf 'root:x:0:\ncomputer:x:1000:\n' >"$st/etc/group"
copy_with_libs() {
  local bin=$1
  install -D -m 0755 "$bin" "$st$bin"
  ldd "$bin" | awk '/=>/ {print $3} /^[[:space:]]*\/.*ld-linux/ {print $1}' | while read -r lib; do
    [ -n "$lib" ] && [ -e "$lib" ] && install -D -m 0755 "$(readlink -f "$lib")" "$st$lib"
  done
}
copy_with_libs "$XVFB"; copy_with_libs "$XKBCOMP"
cp -a /usr/share/X11/xkb "$st/usr/share/X11/xkb"

mkdir -p "$LAB_WORK/guest"
img=$LAB_WORK/guest/rootfs.ext4
kib=$(du -sk "$st" | cut -f1)
rm -f "$img"
mke2fs -q -t ext4 -O ^has_journal -b 4096 -m 0 -L computer-lab -E root_owner=0:0 -d "$st" "$img" "$((kib * 13 / 10 / 1024 + 8))M"
chmod 0444 "$img"
{ dpkg-query -W -f='${Package} ${Version}\n' xvfb x11-xkb-utils xkb-data libc6 2>/dev/null || true; } >"$LAB_WORK/guest/rootfs.host-packages"
ls -l "$img" >&2
