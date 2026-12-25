#!/usr/bin/env bash
# Negative mutation control — M2.1 L0 primitives hash-table collision detection.
#
# Invariant under test: `L0Store::get` must use `apeiron::map::hashtrinity::Table::get_exact`
# (which compares the stored key), never the bare `Table::get` (which trusts
# the folded 64-bit coordinate alone and returns a different key's value on a
# coordinate collision). PLAN.md M2.1's named mutation: "Mutate the hash-table
# lookup to ignore key collisions; a collision test MUST go RED."
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="src/crates/webfold-view/src/view/l0_primitives.rs"
GATE=(cargo test -p webfold-view l0_primitives::)

if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
"${GATE[@]}"

echo "== MUTANT RED: get() ignores key collisions (get_exact -> get) =="
sed -i 's/self\.table\.get_exact(key)/self.table.get(key)/' "$FILE"
if ! grep -q 'self.table.get(key)' "$FILE"; then
  echo "FAIL: mutation did not apply (target line not found)" >&2
  exit 1
fi

if "${GATE[@]}"; then
  echo "FAIL: gate stayed GREEN after mutation — control cannot detect the fault" >&2
  git checkout -- "$FILE"
  exit 1
fi
echo "confirmed RED as expected (a coordinate collision now returns the wrong key's value)"

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}"

echo "PASS: M2.1 l0_primitives collision-detection mutation control"
