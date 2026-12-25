#!/usr/bin/env bash
# Negative mutation control — M0.4 structured_surface node-query selector.
#
# Invariant under test: `query()` only returns regions `Selector` actually
# matches. PLAN.md M0.4's named mutation: "Mutate node-query to ignore the
# requested selector and return the root; a selector-specificity test MUST go
# RED." (This graph has no single "root" node; the equivalent fault here is
# `Selector::matches` ignoring the selector and matching every region.)
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="src/crates/webfold-view/src/view/structured_surface.rs"
GATE=(cargo test -p webfold-view structured_surface::)

if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
"${GATE[@]}"

echo "== MUTANT RED: Selector::matches() ignores the selector, matches everything =="
sed -i '/fn matches(&self, region: &Region) -> bool {/a\        return true;' "$FILE"
if ! grep -q 'return true;' "$FILE"; then
  echo "FAIL: mutation did not apply (target line not found)" >&2
  exit 1
fi

if "${GATE[@]}"; then
  echo "FAIL: gate stayed GREEN after mutation — control cannot detect the fault" >&2
  git checkout -- "$FILE"
  exit 1
fi
echo "confirmed RED as expected (selector is now ignored, all regions match)"

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}"

echo "PASS: M0.4 structured_surface selector-specificity mutation control"
