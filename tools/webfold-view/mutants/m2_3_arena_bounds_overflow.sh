#!/usr/bin/env bash
# Negative mutation control — M2.3 L1 arena allocator bounds.
#
# Invariant under test: `Arena::alloc` refuses once `len() == capacity()` —
# bounded memory (SPEC.md §3.2). PLAN.md M2.3's named mutation: "Mutate the
# arena to allow allocation past its declared bound; a bounds-overflow test
# MUST go RED."
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="src/crates/webfold-view/src/view/l1_arena.rs"
GATE=(cargo test -p webfold-view l1_arena::)

if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
"${GATE[@]}"

echo "== MUTANT RED: alloc() allows allocation past its declared bound =="
sed -i 's/if self\.slots\.len() >= self\.capacity {/if false {/' "$FILE"
if ! grep -q 'if false {' "$FILE"; then
  echo "FAIL: mutation did not apply (target line not found)" >&2
  exit 1
fi

if "${GATE[@]}"; then
  echo "FAIL: gate stayed GREEN after mutation — control cannot detect the fault" >&2
  git checkout -- "$FILE"
  exit 1
fi
echo "confirmed RED as expected (alloc() now grows past the declared capacity)"

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}"

echo "PASS: M2.3 l1_arena bounds-overflow mutation control"
