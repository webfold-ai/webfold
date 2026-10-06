#!/bin/sh
# Negative control for the webfold-exad mechanical guard.
#
# Steps (one violation per step; the guard has TWO independent #[test]s
# so each step exercises exactly one of them):
#
#   RED 1: add serde_json to Cargo.toml [dependencies]
#          -> cargo_toml_does_not_depend_on_banned_crates must FAIL
#   RED 2: keep serde_json in Cargo.toml (so the lib compiles and the guard
#          test actually runs) and add a `use serde_json` line to src/lib.rs
#          -> src_does_not_use_banned_crates must FAIL
#   RED 3: restore src/lib.rs, add reqwest to Cargo.toml [dependencies]
#          -> cargo_toml_does_not_depend_on_banned_crates must FAIL
#   GREEN: restore everything
#          -> both guard tests PASS
#
# Each step logs the full output to a file under
# .box/scratch/negative-control/ (the dir is rsync-excluded, so logs are
# written on the box and pulled back via `box-run --fetch`).

set -u
cd "$(dirname "$0")/.."  # worktree root (script is in scripts/)
echo "[nc] pwd=$(pwd)"

LOG_DIR=".box/scratch/negative-control"
mkdir -p "$LOG_DIR"

# Snapshot the originals so we can restore at the end.
cp webfold-exad/Cargo.toml "$LOG_DIR/Cargo.toml.original"
cp webfold-exad/src/lib.rs  "$LOG_DIR/lib.rs.original"
echo "[nc] original files snapshotted to $LOG_DIR/{Cargo.toml,lib.rs}.original"

# Run the guard, capture rc. Logs to $1.
run_guard() {
    log="$1"
    set +e
    cargo test -p webfold-exad --test guard_no_banned_deps >"$log" 2>&1
    rc=$?
    set -e
    echo "=========================================="
    echo "[nc] STEP: $log"
    echo "[nc] log:  $log"
    echo "=========================================="
    cat "$log"
    echo "[nc] guard rc=$rc"
}

# ----------------------------------------------------------------------------
# RED 1: add serde_json to Cargo.toml [dependencies]
# ----------------------------------------------------------------------------
printf '\nserde_json = "1.0"\n' >> webfold-exad/Cargo.toml
run_guard "$LOG_DIR/red-1-cargo-toml-serde_json.log"
# Restore for the next step.
cp "$LOG_DIR/Cargo.toml.original" webfold-exad/Cargo.toml

# ----------------------------------------------------------------------------
# RED 2: keep serde_json in Cargo.toml (so the lib still compiles) and add
# `use serde_json` to src/lib.rs. The first guard test stays red (serde_json
# in deps); the SECOND guard test must ALSO be red (use serde_json in src).
# ----------------------------------------------------------------------------
printf '\nserde_json = "1.0"\n' >> webfold-exad/Cargo.toml
# Renamed import keeps the lib compilable; the guard only cares about the
# first segment of the use path being the banned crate name.
printf '\n// negative-control: temporary use serde_json line\nuse serde_json as _serde_json_for_neg_control;\n' >> webfold-exad/src/lib.rs
run_guard "$LOG_DIR/red-2-src-use-serde_json.log"
# Restore for the next step.
cp "$LOG_DIR/Cargo.toml.original" webfold-exad/Cargo.toml
cp "$LOG_DIR/lib.rs.original" webfold-exad/src/lib.rs

# ----------------------------------------------------------------------------
# RED 3: add reqwest to Cargo.toml [dependencies]
# ----------------------------------------------------------------------------
printf '\nreqwest = { version = "0.12", default-features = false }\n' >> webfold-exad/Cargo.toml
run_guard "$LOG_DIR/red-3-cargo-toml-reqwest.log"
# Restore for the next step.
cp "$LOG_DIR/Cargo.toml.original" webfold-exad/Cargo.toml

# ----------------------------------------------------------------------------
# GREEN: everything restored
# ----------------------------------------------------------------------------
run_guard "$LOG_DIR/green-restored.log"

# Final safety: confirm on-disk matches original.
if diff -q webfold-exad/Cargo.toml "$LOG_DIR/Cargo.toml.original" >/dev/null && \
   diff -q webfold-exad/src/lib.rs  "$LOG_DIR/lib.rs.original"  >/dev/null; then
    echo "[nc] on-disk files match originals"
else
    echo "[nc] WARNING: on-disk files diverged from originals"
fi

echo
echo "[nc] summary of guard rc across steps:"
for f in red-1-cargo-toml-serde_json red-2-src-use-serde_json red-3-cargo-toml-reqwest green-restored; do
    rc_line=$(grep -E "^\[nc\] guard rc=" "$LOG_DIR/${f}.log" | tail -1)
    ok_line=$(grep -E "test result: ok" "$LOG_DIR/${f}.log" | tail -1)
    fail_line=$(grep -E "test result: FAILED" "$LOG_DIR/${f}.log" | head -1)
    panic_line=$(grep -E "panicked at" "$LOG_DIR/${f}.log" | head -1)
    echo "  $f:"
    echo "    rc:    $rc_line"
    echo "    ok:    $ok_line"
    echo "    fail:  $fail_line"
    echo "    panic: $panic_line"
done
