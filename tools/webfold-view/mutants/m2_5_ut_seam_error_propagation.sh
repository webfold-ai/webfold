#!/usr/bin/env bash
# Negative mutation control — M2.5 L2 UT-seam client error propagation.
#
# Invariant under test: `UtSeamClient::dispatch` surfaces the seam's `Result`
# verbatim (SPEC.md §3.3: "L2 MUST treat every UT-seam call as fallible").
# PLAN.md M2.5's named mutation: "Mutate the seam client to swallow UT-seam
# errors instead of propagating them; an error-propagation test MUST go RED."
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="src/crates/webfold-view/src/view/l2_ut_seam.rs"
GATE=(cargo test -p webfold-view l2_ut_seam::)

if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
"${GATE[@]}"

echo "== MUTANT RED: dispatch() swallows UT-seam errors into Ok(vec![]) =="
sed -i 's/self\.seam\.execute(script, snapshot)$/self.seam.execute(script, snapshot).or_else(|_| Ok(Vec::new()))/' "$FILE"
if ! grep -q 'or_else(|_| Ok(Vec::new()))' "$FILE"; then
  echo "FAIL: mutation did not apply (target line not found)" >&2
  exit 1
fi

if "${GATE[@]}"; then
  echo "FAIL: gate stayed GREEN after mutation — control cannot detect the fault" >&2
  git checkout -- "$FILE"
  exit 1
fi
echo "confirmed RED as expected (a UT-seam error is now swallowed into a synthetic Ok)"

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}"

echo "PASS: M2.5 l2_ut_seam error-propagation mutation control"
