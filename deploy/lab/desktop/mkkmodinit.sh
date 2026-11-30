#!/usr/bin/env bash
# Builds $LAB_WORK/initramfs/kmods-<kernel>.cpio.gz for a kernel whose virtio-blk driver is a module
# (Ubuntu 5.4 to 6.2): a busybox, the virtio .ko files of that kernel, and an /init that loads them,
# mounts /dev/vda read-only and hands over to the guest agent, which then runs as PID 1 exactly as
# on a kernel with the drivers built in. (GuestImage has an `initrd` field for this.)
#
#   deploy/lab/desktop/mkkmodinit.sh <kernel>
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=lib.sh
. "$here/lib.sh"
need cpio cpio; need gzip gzip
[ $# -eq 1 ] || die "usage: mkkmodinit.sh <kernel>"
vmlinuz=$(resolve_kernel "$1") || die "no kernel matches '$1'"
k=$(kernel_name "$vmlinuz")
mods=$LAB_WORK/kmods/$k
[ -d "$mods" ] || die "no modules for $k (pin linux-modules-$k-generic in pins.txt, run relock.sh and fetch.sh)"
st=$LAB_WORK/initramfs/kmods-root-$k
rm -rf "$st"; mkdir -p "$st"/{bin,proc,sys,dev,newroot,lib/modules}
cp "$LAB_WORK/bin/busybox" "$st/bin/busybox"
for a in sh mount umount insmod switch_root sleep echo ls test; do ln -sf busybox "$st/bin/$a"; done
for m in failover net_failover virtio_net virtio_blk; do
  [ -f "$mods/$m.ko" ] && install -m 0644 "$mods/$m.ko" "$st/lib/modules/$m.ko"
done
cat >"$st/init" <<'INIT'
#!/bin/sh
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs dev /dev
for m in failover net_failover virtio_net virtio_blk; do
  [ -f /lib/modules/$m.ko ] && insmod /lib/modules/$m.ko
done
i=0
while [ ! -b /dev/vda ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i + 1)); done
mount -t ext4 -o ro /dev/vda /newroot || { echo "kmods init: cannot mount /dev/vda"; exec sh; }
# The kernel mounts devtmpfs on a root it mounts itself; hand the same three mounts over.
mount --move /dev /newroot/dev
umount /proc /sys
exec switch_root /newroot /sbin/computer-guest-agent
INIT
chmod 0755 "$st/init"
out=$LAB_WORK/initramfs/kmods-$k.cpio.gz
(cd "$st" && find . | cpio -o -H newc --quiet --owner=0:0 | gzip -9) >"$out"
rm -rf "$st"
chmod 0644 "$out"
ls -l "$out" >&2
