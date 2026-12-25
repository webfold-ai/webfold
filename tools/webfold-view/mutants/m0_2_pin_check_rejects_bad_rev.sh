#!/usr/bin/env bash
# Negative mutation control — M0.2 acquire pinned-revision check.
#
# Invariant under test: `check_pinned_rev` rejects any revision that is not
# `WEBFOLD_PINNED_REV`. PLAN.md M0.2's named mutation: "Mutate the pinned webfold
# revision check to accept any revision; a test pinning a known-bad revision MUST
# go RED."
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="src/crates/webfold-view/src/view/acquire.rs"
GATE=(cargo test -p webfold-view acquire::)

if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
"${GATE[@]}"

echo "== MUTANT RED: check_pinned_rev() accepts any revision =="
sed -i 's/if locked_rev != WEBFOLD_PINNED_REV {/if false {/' "$FILE"
if ! grep -q 'if false {' "$FILE"; then
  echo "FAIL: mutation did not apply (target line not found)" >&2
  exit 1
fi

if "${GATE[@]}"; then
  echo "FAIL: gate stayed GREEN after mutation — control cannot detect the fault" >&2
  git checkout -- "$FILE"
  exit 1
fi
echo "confirmed RED as expected (a known-bad revision is now accepted)"

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}"

echo "PASS: M0.2 acquire pinned-revision-check mutation control"
