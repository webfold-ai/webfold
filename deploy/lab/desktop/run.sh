#!/usr/bin/env bash
# Boots one kernel under QEMU software emulation (TCG, no KVM) and runs one test in it.
#
#   deploy/lab/desktop/run.sh [options] <kernel> <test>
#
#   <kernel>   a prefix of a directory under $LAB_WORK/kernels (6.8 -> 6.8.0-147), or a path to a vmlinuz
#   <test>     a script name under deploy/lab/desktop/guest/tests/ (ladder cgroup seccomp local compat facts ...)
#
#   --kargs "…"        extra kernel command line (for example `lsm=capability,yama`)
#   --cgroup v2|v1|hybrid   cgroup hierarchies mounted by the guest init (default v2)
#   --leaf             v2 only: test runs in a leaf cgroup beside an empty delegated one
#   --env K=V          exported to the test (repeatable; no spaces)
#   --nic              attach one virtio-net NIC
#   --smp N  --mem MB  guest CPUs (default 2) and memory (default 768; 1536 for cgroup and compat)
#   --timeout S        wall-clock limit for the whole boot+test (default 900)
#   --initrd FILE      default $LAB_WORK/initramfs/tests.cpio.gz
#   --tag NAME         suffix for the output directory (so variants do not overwrite each other)
#   --script FILE      run FILE (a busybox sh script) as the test, instead of a named one; handy for probes
#   --quiet            do not echo the guest output
#   --verbose          boot without `quiet` (kernel messages in the log)
#
# Output: $LAB_WORK/out/<kernel>/<test>[.<tag>]/{console.log,result}. The exit status is the guest
# test's own status. Harness statuses: 124 timeout, 125 harness failure (qemu missing, bad option),
# 126 the guest never reported (kernel panic or hang before/while running the test).
set -uo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=lib.sh
. "$here/lib.sh"

kargs="" cgroup=v2 leaf=0 nic=0 smp=2 mem="" tmo=900 initrd="" tag="" quiet=0 verbose=0 envs=() pos=() script=""
while [ $# -gt 0 ]; do
  case "$1" in
    --kargs) kargs=$2; shift 2 ;;
    --cgroup) cgroup=$2; shift 2 ;;
    --leaf) leaf=1; shift ;;
    --env) envs+=("$2"); shift 2 ;;
    --nic) nic=1; shift ;;
    --smp) smp=$2; shift 2 ;;
    --mem) mem=$2; shift 2 ;;
    --timeout) tmo=$2; shift 2 ;;
    --initrd) initrd=$2; shift 2 ;;
    --tag) tag=$2; shift 2 ;;
    --script) script=$2; shift 2 ;;
    --quiet) quiet=1; shift ;;
    --verbose) verbose=1; shift ;;
    -*) die "unknown option $1" ;;
    *) pos+=("$1"); shift ;;
  esac
done
if [ -n "$script" ] && [ ${#pos[@]} -eq 1 ]; then pos+=(adhoc); fi
[ ${#pos[@]} -eq 2 ] || { sed -n '2,24p' "$0" >&2; exit 125; }
sel=${pos[0]}; test=${pos[1]}
# The cgroup tests' memory hog is a 300 MB shell variable (about twice that in the shell's buffers).
if [ -z "$mem" ]; then case "$test" in cgroup|compat) mem=1536 ;; *) mem=768 ;; esac; fi
command -v qemu-system-x86_64 >/dev/null || { say "qemu-system-x86_64 not installed"; exit 125; }
vmlinuz=$(resolve_kernel "$sel") || { say "no kernel matches '$sel' (run deploy/lab/desktop/fetch.sh and deploy/lab/desktop/mkinitramfs.sh)"; exit 125; }
: "${initrd:=$LAB_WORK/initramfs/tests.cpio.gz}"
[ -f "$initrd" ] || { say "no initramfs at $initrd (run deploy/lab/desktop/fetch.sh and deploy/lab/desktop/mkinitramfs.sh)"; exit 125; }

kname=$(kernel_name "$vmlinuz"); [ -f "$vmlinuz" ] && [ "$kname" != "." ] || kname=custom
od=$LAB_WORK/out/$kname/$test${tag:+.$tag}
mkdir -p "$od"
log=$od/console.log

if [ -n "$script" ]; then
  need cpio cpio
  x=$(mktemp -d "$od/extra.XXXXXX"); mkdir -p "$x/lab/tests"; cp "$script" "$x/lab/tests/adhoc.sh"; chmod 0755 "$x/lab/tests/adhoc.sh"
  ( cd "$x" && find . | cpio -o -H newc -R 0:0 --quiet | gzip -1 -n ) >"$od/extra.cpio.gz"
  cat "$initrd" "$od/extra.cpio.gz" >"$od/initrd.cpio.gz"; initrd=$od/initrd.cpio.gz; rm -rf "$x"
fi
append="console=ttyS0 panic=-1 lab.test=$test lab.cgroup=$cgroup"
[ "$leaf" = 1 ] && append="$append lab.leaf=1"
[ "$verbose" = 1 ] || append="$append quiet loglevel=3"
for e in "${envs[@]+"${envs[@]}"}"; do append="$append lab.env.$e"; done
[ -n "$kargs" ] && append="$append $kargs"

net=(-nic none)
[ "$nic" = 1 ] && net=(-netdev user,id=n0 -device virtio-net-pci,netdev=n0)

start=$(date +%s%N)
timeout --foreground -k 5 "$tmo" qemu-system-x86_64 \
  -accel tcg,thread=multi -cpu max -smp "$smp" -m "$mem" \
  -display none -monitor none -serial stdio -no-reboot "${net[@]}" \
  -kernel "$vmlinuz" -initrd "$initrd" -append "$append" \
  </dev/null >"$log" 2>"$od/qemu.stderr"
qrc=$?
end=$(date +%s%N)

# The console carries terminal escapes from the firmware and CRs from the tty; normalise for parsing.
tr -d '\r' <"$log" | sed -E 's/\x1b\[[0-9;?]*[A-Za-z]//g; s/\x1bc//g' >"$od/console.txt"
status=126
if [ "$qrc" = 124 ] || [ "$qrc" = 137 ]; then
  status=124
elif line=$(grep -a '^LAB-EXIT: ' "$od/console.txt" | tail -1); then
  status=${line#LAB-EXIT: }
fi
printf 'kernel=%s\ntest=%s\ntag=%s\nstatus=%s\nqemu_rc=%s\nwall_seconds=%.1f\nappend=%s\n' \
  "$kname" "$test" "$tag" "$status" "$qrc" "$(awk -v a="$start" -v b="$end" 'BEGIN{print (b-a)/1e9}')" "$append" >"$od/result"
[ "$quiet" = 1 ] || cat "$od/console.txt"
say "$kname $test${tag:+ ($tag)}: status $status in $(awk -v a="$start" -v b="$end" 'BEGIN{printf "%.0f", (b-a)/1e9}') s  ($od)"
exit "$status"
