#!/usr/bin/env bash
# Negative mutation control — quality_parity empty-extraction pass.
#
# Invariant under test: an empty extractor output MUST report quality
# 0.0 (the empty markdown branch), not 1.0. PLAN.md M3.4: "Mutate the
# quality scorer to accept an empty extraction as a pass; a known-
# bad-input control (per TEST-PLAN.md §PARITY) MUST go RED."
#
# The scorer sets `quality = 1.0` when the markdown is empty under
# `else { 0.0 }` (the empty-markdown branch). The mutation swaps the
# `0.0` literal for `1.0` and asserts `--check` exits non-zero.
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED ->
# RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="bench/quality_parity.rs"
GATE=(cargo run --release --bin quality_parity -- --check)

if ! git ls-files --error-unmatch -- "$FILE" >/dev/null 2>&1; then
  echo "FAIL: $FILE is not tracked; refuse to mutate without a backup path" >&2
  exit 1
fi
if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
"${GATE[@]}" || {
  echo "FAIL: baseline GREEN not established (--check exited non-zero on the unmutated file?)" >&2
  exit 1
}

echo "== MUTANT RED: empty extraction reports quality = 1.0 =="
# The empty-markdown branch in score_one() returns 0.0. Mutate the
# literal 1.0 over a neighbouring cell so the empty path reports
# perfect quality. Anchored to the explicit empty-branch return so a
# future refactor that removes the literal can't silently swallow
# the control.
NEEDLE='            } else {
                0.0
            };'
REPLACEMENT='            } else {
                1.0
            };'

if ! grep -qF "$NEEDLE" "$FILE"; then
  echo "FAIL: needle not found in $FILE — was the file edited?" >&2
  exit 1
fi

TMP=$(mktemp)
trap 'rm -f "$TMP"' EXIT
grep -vF "$NEEDLE" "$FILE" > "$TMP"
printf '%s\n' "$REPLACEMENT" >> "$TMP"
mv "$TMP" "$FILE"
trap - EXIT

if grep -qF "$NEEDLE" "$FILE"; then
  echo "FAIL: mutation did not apply (needle still present)" >&2
  git checkout -- "$FILE"
  exit 1
fi

if "${GATE[@]}" 2>&1 | grep -q "quality violation"; then
  echo "confirmed RED as expected (empty-extraction mutation detected by --check)"
else
  echo "FAIL: gate did not flag the empty-extraction mutation" >&2
  git checkout -- "$FILE"
  exit 1
fi

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}" || true

echo "PASS: quality_parity empty-pass mutation control"