# Shared by the lab scripts. Source it; do not run it.
# shellcheck shell=bash

LAB_ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
REPO_ROOT=$(cd "$LAB_ROOT/../../.." && pwd)
# Everything downloaded or built goes here. Keep it on a disk with ~1.5 GB free. In order:
#   1. $LAB_WORK, when set;
#   2. the directory named in the git-ignored file deploy/lab/desktop/.work-dir (one line), when it exists;
#   3. deploy/lab/desktop/.work (git-ignored).
if [ -z "${LAB_WORK:-}" ] && [ -f "$LAB_ROOT/.work-dir" ]; then
  LAB_WORK=$(head -n1 "$LAB_ROOT/.work-dir")
fi
LAB_WORK=${LAB_WORK:-$LAB_ROOT/.work}
LAB_TARGET=${LAB_TARGET:-x86_64-unknown-linux-musl}
# Host cargo target dir (shared with the rest of the repo's builds when set).
: "${CARGO_TARGET_DIR:=$LAB_WORK/target}"
export CARGO_TARGET_DIR

say() { printf '%s\n' "lab: $*" >&2; }
die() { printf '%s\n' "lab: error: $*" >&2; exit 1; }
need() { command -v "$1" >/dev/null 2>&1 || die "missing tool: $1 ($2)"; }

# The directory of an extracted kernel: $LAB_WORK/kernels/<upstream-version-abi>, e.g. 6.8.0-147.
kernel_dir() { printf '%s/kernels/%s' "$LAB_WORK" "$1"; }

# Resolve a user-supplied kernel selector ("6.8", "6.8.0-147", a path to a vmlinuz) to a vmlinuz path.
resolve_kernel() {
  local sel=$1 d
  if [ -f "$sel" ]; then printf '%s' "$sel"; return 0; fi
  for d in "$LAB_WORK"/kernels/"$sel"*; do
    if [ -f "$d/vmlinuz" ]; then printf '%s' "$d/vmlinuz"; return 0; fi
  done
  return 1
}

kernel_name() { basename "$(dirname "$1")"; }
