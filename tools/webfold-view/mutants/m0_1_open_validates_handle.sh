#!/usr/bin/env bash
# Negative mutation control — M0.1 host_api open()/close() lifecycle.
#
# Invariant under test: `HostApi::open` only marks a handle valid after real
# acquisition validation (a zero-byte document must not validate). PLAN.md M0.1's
# named mutation: "Mutate open() to skip validating the acquired-document handle;
# test asserting handle-validity MUST go RED."
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="src/crates/webfold-view/src/view/host_api.rs"
GATE=(cargo test -p webfold-view host_api::)

if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
"${GATE[@]}"

echo "== MUTANT RED: open() skips validating the acquired-document handle =="
sed -i 's/let valid = !bytes\.is_empty();/let valid = true;/' "$FILE"
if ! grep -q 'let valid = true;' "$FILE"; then
  echo "FAIL: mutation did not apply (target line not found)" >&2
  exit 1
fi

if "${GATE[@]}"; then
  echo "FAIL: gate stayed GREEN after mutation — control cannot detect the fault" >&2
  git checkout -- "$FILE"
  exit 1
fi
echo "confirmed RED as expected (open() now marks empty content valid)"

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}"

echo "PASS: M0.1 host_api open() validity-gate mutation control"
