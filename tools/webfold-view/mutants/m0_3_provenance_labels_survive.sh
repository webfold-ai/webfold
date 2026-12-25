#!/usr/bin/env bash
# Negative mutation control — M0.3 convert DocumentGraph provenance passthrough.
#
# Invariant under test: `provenance_labels` returns every region's real `Source`
# label, not an empty/dropped list. PLAN.md M0.3's named mutation: "Mutate the
# DocumentGraph provenance passthrough to drop source labels; a
# provenance-preservation test MUST go RED."
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="src/crates/webfold-view/src/view/convert.rs"
GATE=(cargo test -p webfold-view convert::)

if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
"${GATE[@]}"

echo "== MUTANT RED: provenance_labels() drops source labels =="
sed -i \
  's/regions.iter().map(|region| region.source.label()).collect()/Vec::new()/' \
  "$FILE"
if ! grep -q 'Vec::new()' "$FILE"; then
  echo "FAIL: mutation did not apply (target line not found)" >&2
  exit 1
fi

if "${GATE[@]}"; then
  echo "FAIL: gate stayed GREEN after mutation — control cannot detect the fault" >&2
  git checkout -- "$FILE"
  exit 1
fi
echo "confirmed RED as expected (provenance labels are now dropped)"

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}"

echo "PASS: M0.3 convert provenance-passthrough mutation control"
