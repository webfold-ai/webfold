#!/bin/sh
# run-gates.sh - verification gates for yokoszn/warc-capture-clean.
# Called from box-run; the working directory is the repo root on the box.
set -u
LOG=.box-stage/gates.log
mkdir -p .box-stage
exec >"$LOG" 2>&1
echo "=== run-gates.sh START $(date -u +%Y-%m-%dT%H:%M:%SZ) ==="
echo "HEAD: $(git rev-parse HEAD)"
echo "origin/main: $(git rev-parse origin/main)"
echo "branch: $(git rev-parse --abbrev-ref HEAD)"
echo

section() {
  echo
  echo "----- $1 -----"
  date -u +%Y-%m-%dT%H:%M:%SZ
}

run() {
  section "$2"
  # shellcheck disable=SC2086
  timeout 900 sh -c "$1"
  rc=$?
  echo "exit=$rc"
  if [ "$rc" -ne 0 ]; then
    echo "FAIL: $2 (exit $rc)" >&2
    echo "=== run-gates.sh FAIL $(date -u +%Y-%m-%dT%H:%M:%SZ) ===" >&2
    exit "$rc"
  fi
  return 0
}

# 1. Focused WARC tests.
run "cargo test -p webfold --lib warc 2>&1 | tail -80" "cargo test -p webfold --lib warc"

# 2. Crawl-index tests (fa6e425).
run "cargo test -p webfold --lib crawl_index 2>&1 | tail -60" "cargo test -p webfold --lib crawl_index"

# 3. webfold-mcp tests (capture module + flaresolverr).
run "cargo test --bin webfold-mcp 2>&1 | tail -80" "cargo test --bin webfold-mcp"

# 4. Clippy for the touched crates only (no workspace).
run "cargo clippy -p webfold --lib --no-deps --locked -- -D warnings 2>&1 | tail -60" "cargo clippy -p webfold --lib -- -D warnings"
run "cargo clippy --bin webfold-mcp --no-deps --locked -- -D warnings 2>&1 | tail -60" "cargo clippy --bin webfold-mcp -- -D warnings"

# 5. rustfmt on every file this branch touches.
run "rustfmt --edition 2021 --check src/warc/mod.rs src/warc/records.rs src/warc/random.rs src/warc/index.rs src/warc/reader_tests.rs src/warc/roundtrip_tests.rs src/bin/webfold_mcp.rs src/bin/webfold_mcp/tests.rs src/bin/webfold_mcp_capture.rs src/crawl_index.rs 2>&1 | tail -20" "rustfmt per-file check"

echo
echo "=== run-gates.sh PASS $(date -u +%Y-%m-%dT%H:%M:%SZ) ==="
