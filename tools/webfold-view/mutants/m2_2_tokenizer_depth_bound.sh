#!/usr/bin/env bash
# Negative mutation control — M2.2 L1 tokenizer stack-depth bound.
#
# Invariant under test: the tokenizer's open-tag stack is bounded at
# MAX_DEPTH=64 on BOTH sides of the Charon+Aeneas extraction boundary:
# the real Rust path (src/crates/webfold-view/src/view/l1_tokenizer.rs) and the extracted Lean model
# (tools/webfold-view/proof/WebfoldViewTokenizerMath.lean, checked against
# tools/webfold-view/proof/WebfoldViewArena.lean's D<=64 model by
# WebfoldViewTokenizerProofs.max_depth_matches_model). PLAN.md M2.2's named
# mutation: "Mutate the stack-depth guard from 64 to unbounded; both the
# Rust bounds test AND the Lean-extracted proof obligation MUST go RED."
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

RUST_FILE="src/crates/webfold-view/src/view/l1_tokenizer.rs"
LEAN_FILE="tools/webfold-view/proof/WebfoldViewTokenizerMath.lean"
RUST_GATE=(cargo test -p webfold-view l1_tokenizer::)
LEAN_GATE=(lake build WebfoldViewTokenizerProofs)

for f in "$RUST_FILE" "$LEAN_FILE"; do
  if ! git diff --quiet -- "$f" || ! git diff --cached --quiet -- "$f"; then
    echo "FAIL: $f has uncommitted changes; refusing to mutate a dirty file" >&2
    exit 1
  fi
done

echo "== BASELINE GREEN (Rust) =="
"${RUST_GATE[@]}"
echo "== BASELINE GREEN (Lean) =="
(cd tools/webfold-view/proof && "${LEAN_GATE[@]}")

echo "== MUTANT RED: relax MAX_DEPTH from 64 to unbounded (Rust) =="
sed -i 's/pub const MAX_DEPTH: u32 = 64;/pub const MAX_DEPTH: u32 = u32::MAX;/' "$RUST_FILE"
if ! grep -q 'MAX_DEPTH: u32 = u32::MAX;' "$RUST_FILE"; then
  echo "FAIL: Rust mutation did not apply (target line not found)" >&2
  exit 1
fi

echo "== MUTANT RED: desync the extracted MAX_DEPTH from the M1 model (Lean) =="
sed -i 's/def MAX_DEPTH : Std.U32 := 64#u32/def MAX_DEPTH : Std.U32 := 65#u32/' "$LEAN_FILE"
if ! grep -q '65#u32' "$LEAN_FILE"; then
  echo "FAIL: Lean mutation did not apply (target line not found)" >&2
  exit 1
fi

rust_rc=0
"${RUST_GATE[@]}" || rust_rc=$?
lean_rc=0
(cd tools/webfold-view/proof && "${LEAN_GATE[@]}") || lean_rc=$?

if [[ "$rust_rc" -eq 0 ]]; then
  echo "FAIL: Rust gate stayed GREEN after mutation — control cannot detect the fault" >&2
  git checkout -- "$RUST_FILE" "$LEAN_FILE"
  exit 1
fi
if [[ "$lean_rc" -eq 0 ]]; then
  echo "FAIL: Lean gate stayed GREEN after mutation — control cannot detect the fault" >&2
  git checkout -- "$RUST_FILE" "$LEAN_FILE"
  exit 1
fi
echo "confirmed RED as expected (Rust exit $rust_rc, Lean exit $lean_rc)"

echo "== RESTORE GREEN =="
git checkout -- "$RUST_FILE" "$LEAN_FILE"
"${RUST_GATE[@]}"
(cd tools/webfold-view/proof && "${LEAN_GATE[@]}")

echo "PASS: M2.2 l1_tokenizer stack-depth-bound mutation control (Rust + Lean)"
