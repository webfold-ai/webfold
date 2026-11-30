#!/usr/bin/env bash
# Builds the static musl binaries the guests run, into $LAB_WORK/musl/ under stable names.
#
#   landlock_ladder cgroup_real seccomp_real local_backend kernel_compat   (computer-session tests)
#   lab_host_cgroup                                                         (computer-microvm test)
#   computer-guest-agent                                                    (the PID 1 of a micro-VM)
#
# Test binaries are the repository's own integration tests compiled for x86_64-unknown-linux-musl
# (`cargo test --no-run`): the same source the host runs, now runnable on a kernel of your choice.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=lib.sh
. "$here/lib.sh"
need cargo rustup
rustup target list --installed | grep -qx "$LAB_TARGET" || { say "adding rust target $LAB_TARGET"; rustup target add "$LAB_TARGET"; }

out=$LAB_WORK/musl
mkdir -p "$out"
cd "$REPO_ROOT"
export CARGO_PROFILE_DEV_DEBUG=${CARGO_PROFILE_DEV_DEBUG:-0} CARGO_INCREMENTAL=${CARGO_INCREMENTAL:-0}

collect() { # parses cargo's "Executable tests/NAME.rs (PATH)" lines
  sed -nE 's/^ *Executable (tests\/([A-Za-z0-9_]+)\.rs|unittests[^(]*) \((.*)\)$/\2 \3/p'
}

say "building computer-session tests for $LAB_TARGET"
tests_cs=(landlock_ladder cgroup_real seccomp_real local_backend kernel_compat)
args=()
for t in "${tests_cs[@]}"; do
  [ -f src/crates/computer-session/tests/$t.rs ] && args+=(--test "$t")
done
cargo test -p computer-session --target "$LAB_TARGET" --no-run "${args[@]}" 2>&1 | tee "$LAB_WORK/build-cs.log" | collect | while read -r name path; do
  [ -n "$name" ] && install -m 0755 "$path" "$out/$name"
done

say "building computer-microvm pieces for $LAB_TARGET"
mt=()
for t in lab_host_cgroup; do [ -f src/crates/computer-microvm/tests/$t.rs ] && mt+=(--test "$t"); done
if [ ${#mt[@]} -gt 0 ]; then
  cargo test -p computer-microvm --target "$LAB_TARGET" --no-run "${mt[@]}" 2>&1 | tee "$LAB_WORK/build-mv.log" | collect | while read -r name path; do
    [ -n "$name" ] && install -m 0755 "$path" "$out/$name"
  done
fi
cargo build --release --locked -p computer-microvm --no-default-features --bin computer-guest-agent --target "$LAB_TARGET" 2>&1 | tail -2
install -m 0755 "$CARGO_TARGET_DIR/$LAB_TARGET/release/computer-guest-agent" "$out/computer-guest-agent"
# The X client the end-to-end tests use as their workload (a test fixture, not a product).
cargo build --locked -p computer-microvm --features test-support --bin guest-probe --target "$LAB_TARGET" 2>&1 | tail -2
install -m 0755 "$CARGO_TARGET_DIR/$LAB_TARGET/debug/guest-probe" "$out/guest-probe"
rustc --edition 2021 --target "$LAB_TARGET" -C opt-level=s -C panic=abort -C strip=symbols \
  "$here/guest/true.rs" -o "$out/true"
ls -l "$out" >&2
