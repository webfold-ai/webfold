#!/usr/bin/env bash
# Negative mutation control — fixture registry SHA-256 pin mismatch.
#
# Invariant under test: every fixture's bytes hash to the SHA-256 listed
# in `bench/fixtures/registry.sha256`. PLAN.md M3.2: "Mutate one fixture
# byte after pinning; the SHA-256 check MUST go RED."
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED ->
# RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FIXTURE="tools/webfold-view/bench/fixtures/html/minimal.html"
GATE=(cargo run --release --bin fixture_registry -- --check --strict)

if ! git ls-files --error-unmatch -- "$FIXTURE" >/dev/null 2>&1; then
  echo "FAIL: $FIXTURE is not tracked; refuse to mutate without a backup path" >&2
  exit 1
fi
if ! git diff --quiet -- "$FIXTURE" || ! git diff --cached --quiet -- "$FIXTURE"; then
  echo "FAIL: $FIXTURE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
"${GATE[@]}"

echo "== MUTANT RED: append a byte to $FIXTURE =="
# Appending a single newline (or any byte) is enough to invalidate the
# SHA-256 in registry.sha256 while keeping the file syntactically
# valid. The check must then report the mismatch.
ORIG_SIZE=$(stat -c '%s' "$FIXTURE")
printf '\n' >> "$FIXTURE"
NEW_SIZE=$(stat -c '%s' "$FIXTURE")
if [ "$NEW_SIZE" -ne "$((ORIG_SIZE + 1))" ]; then
  echo "FAIL: mutation did not apply (size unchanged)" >&2
  exit 1
fi

if ! "${GATE[@]}"; then
  echo "confirmed RED as expected (fixture sha256 mismatch detected)"
else
  echo "FAIL: gate stayed GREEN after mutation — control cannot detect the fault" >&2
  git checkout -- "$FIXTURE"
  exit 1
fi

echo "== RESTORE GREEN =="
git checkout -- "$FIXTURE"
"${GATE[@]}"

echo "PASS: fixture_registry sha256 pin mismatch mutation control"