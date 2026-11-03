#!/usr/bin/env bash
# Builds the initramfs of the "tests" guests: $LAB_WORK/initramfs/tests.cpio.gz
#
# Contents: the pinned static busybox, every musl test binary from build.sh, the host's Xvfb with its
# shared libraries, xkbcomp and keyboard data (the same X server the repository's own tests use), the
# test scripts. It is independent of the kernel: one initramfs boots under every kernel in the lab.
# gzip (not zstd/xz) because the oldest kernel in the lab (5.4) cannot unpack zstd.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=lib.sh
. "$here/lib.sh"
need cpio cpio; need gzip gzip; need ldd libc-bin
BB=$LAB_WORK/bin/busybox
[ -x "$BB" ] || die "no busybox: run fetch.sh first"
XVFB=$(command -v Xvfb || true); XKBCOMP=$(command -v xkbcomp || true)
[ -n "$XVFB" ] && [ -n "$XKBCOMP" ] || die "Xvfb and xkbcomp are needed (apt install xvfb x11-xkb-utils)"

st=$LAB_WORK/initramfs/tests-root
rm -rf "$st"; mkdir -p "$st"/{bin,sbin,usr/bin,usr/sbin,proc,sys,dev,tmp,run,root,etc,lab/desktop/tests,sys/fs/cgroup,lib,lib64,usr/share/X11}
cp "$BB" "$st/bin/busybox"
for a in $("$BB" --list); do
  [ "$a" = busybox ] && continue
  ln -sf busybox "$st/bin/$a"
done
cp "$here/guest/init.sh" "$st/init"; chmod 0755 "$st/init"
cp "$here"/guest/tests/*.sh "$st/lab/tests/"
# `true` must be a real ELF that still runs when copied elsewhere (see guest/true.rs).
# (it is installed below with the other musl binaries)
cat >"$st/etc/passwd" <<'P'
root:x:0:0:root:/root:/bin/sh
computer:x:1000:1000:computer:/home/computer:/bin/sh
nobody:x:65534:65534:nobody:/nonexistent:/bin/false
P
printf 'root:x:0:\ncomputer:x:1000:\nnogroup:x:65534:\n' >"$st/etc/group"
for f in "$LAB_WORK"/musl/*; do install -m 0755 "$f" "$st/usr/bin/$(basename "$f")"; done
ln -sf ../usr/bin/true "$st/bin/true"

# Xvfb, xkbcomp and the libraries they load (copied under the same paths, glibc loader included).
copy_with_libs() {
  local bin=$1
  install -D -m 0755 "$bin" "$st$bin"
  ldd "$bin" | awk '/=>/ {print $3} /^[[:space:]]*\/.*ld-linux/ {print $1}' | while read -r lib; do
    [ -n "$lib" ] && [ -e "$lib" ] && install -D -m 0755 "$(readlink -f "$lib")" "$st$lib"
  done
}
copy_with_libs "$XVFB"; copy_with_libs "$XKBCOMP"
# Workloads run under `/bin/sh -c`. Busybox's ash runs `sleep`, `head` ... inside the forked shell
# without exec, so they never show up as processes of their own (the tests that count "sleep 4040"
# processes would see none). dash execs them like a normal system does.
DASH=$(command -v dash || true); [ -n "$DASH" ] || die "dash is needed (apt install dash)"
copy_with_libs "$(readlink -f "$DASH")"; ln -sf ../usr/bin/dash "$st/bin/sh"
[ -e "$st/usr/bin/Xvfb" ] || { mkdir -p "$st/usr/bin"; ln -sf "$XVFB" "$st/usr/bin/Xvfb"; }
cp -a /usr/share/X11/xkb "$st/usr/share/X11/xkb"
# Xvfb opens the core font "fixed"; the misc bitmap fonts are small.
if [ -d /usr/share/fonts/X11/misc ]; then mkdir -p "$st/usr/share/fonts/X11"; cp -a /usr/share/fonts/X11/misc "$st/usr/share/fonts/X11/misc"; fi

# The Ubuntu 24.04 python3.12 (pinned in lab.lock): the Landlock ladder probe uses it for truncate(2),
# an ioctl on an open device and kill(2).
if [ -x "$LAB_WORK/python/usr/bin/python3.12" ]; then
  mkdir -p "$st/usr/lib"; cp -a "$LAB_WORK/python/usr/lib/python3.12" "$st/usr/lib/python3.12"
  mkdir -p "$st/etc"; cp -a "$LAB_WORK/python/etc/python3.12" "$st/etc/python3.12" 2>/dev/null || true
  ldd "$LAB_WORK/python/usr/bin/python3.12" | awk '/=>/ {print $3}' | while read -r lib; do
    [ -e "$lib" ] && install -D -m 0755 "$(readlink -f "$lib")" "$st$lib"
  done
  install -m 0755 "$LAB_WORK/python/usr/bin/python3.12" "$st/usr/bin/python3.12"
  ln -sf python3.12 "$st/usr/bin/python3"
fi
# Some tests read a file of the development checkout to prove an unconfined workload sees the host
# (`repo_source`). The guest has no checkout; a stand-in at the same path keeps that probe meaningful.
mkdir -p "$st/home/user/at-spi2-cua"; printf '[workspace]\n' >"$st/home/user/at-spi2-cua/Cargo.toml"

mkdir -p "$LAB_WORK/initramfs"
( cd "$st" && find . -print0 | sort -z | cpio --null -o -H newc -R 0:0 --quiet | gzip -6 -n ) >"$LAB_WORK/initramfs/tests.cpio.gz"
{ dpkg-query -W -f='${Package} ${Version}\n' xvfb x11-xkb-utils xkb-data libc6 2>/dev/null || true; } >"$LAB_WORK/initramfs/tests.host-packages"
ls -l "$LAB_WORK/initramfs/tests.cpio.gz" >&2
