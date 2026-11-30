#!/usr/bin/env bash
# Boots the micro-VM guest image (its real PID 1, `computer-guest-agent`) under QEMU software
# emulation on the chosen kernel and runs the gated scenarios of src/crates/computer-microvm/tests/lab_guest.rs:
# boot, authenticate, serve a desktop, enforce the in-guest rules, power off; a guest with a NIC is
# refused; an RFB session end to end.
#
#   deploy/lab/desktop/guest.sh <kernel> [cargo test filter...]
#
# Output (console logs, timings): $LAB_WORK/out/<kernel>/guest/. Needs fetch.sh, build.sh, mkrootfs.sh.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=lib.sh
. "$here/lib.sh"
[ $# -ge 1 ] || { sed -n '2,10p' "$0" >&2; exit 2; }
vmlinuz=$(resolve_kernel "$1") || die "no kernel matches '$1' (run deploy/lab/desktop/fetch.sh)"; shift
rootfs=$LAB_WORK/guest/rootfs.ext4
[ -f "$rootfs" ] || die "no root file system: run deploy/lab/desktop/mkrootfs.sh"
command -v qemu-system-x86_64 >/dev/null || die "qemu-system-x86_64 is not installed"
out=$LAB_WORK/out/$(kernel_name "$vmlinuz")/guest
mkdir -p "$out"
# Kernels whose virtio-blk driver is a module need an initrd that loads it (see mkkmodinit.sh).
k=$(kernel_name "$vmlinuz")
if [ -d "$LAB_WORK/kmods/$k" ]; then
  [ -f "$LAB_WORK/initramfs/kmods-$k.cpio.gz" ] || "$here/mkkmodinit.sh" "$k"
  export COMPUTERS_LAB_INITRD=$LAB_WORK/initramfs/kmods-$k.cpio.gz
fi
export COMPUTERS_LAB=1 COMPUTERS_LAB_KERNEL=$vmlinuz COMPUTERS_LAB_ROOTFS=$rootfs COMPUTERS_LAB_OUT=$out
export COMPUTERS_TEST_TIME_FACTOR=${COMPUTERS_TEST_TIME_FACTOR:-6}
export CARGO_PROFILE_DEV_DEBUG=${CARGO_PROFILE_DEV_DEBUG:-0} CARGO_INCREMENTAL=${CARGO_INCREMENTAL:-0}
cd "$REPO_ROOT"
cargo test -p computer-microvm --test lab_guest -- --ignored --nocapture --test-threads=1 "$@" 2>&1 | tee "$out/result.txt"
