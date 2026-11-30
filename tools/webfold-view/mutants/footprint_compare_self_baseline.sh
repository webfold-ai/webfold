#!/usr/bin/env bash
# Negative mutation control — footprint_compare self-baseline bug.
#
# Invariant under test: the baseline binary MUST NOT resolve to the
# same path as the webfold-view self binary. PLAN.md M3.3: "Mutate the
# RSS baseline to read webfold-view's own number as the Chromium
# baseline (self-comparison bug); a distinct-process-tree check MUST
# go RED."
#
# The self-comparison guard in bench/footprint_compare.rs refuses to
# emit a report when baseline == self (exits non-zero with a
# 'self-comparison' message). This script mutates BASELINE_BINARY to
# "m0_footprint" so even the default --baseline chromium path resolves
# to the self binary, and expects the guard to fire.
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED ->
# RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="tools/webfold-view/bench/footprint_compare.rs"
GATE=(cargo run --release --bin footprint_compare)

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
  echo "FAIL: baseline GREEN not established (chromium unavailable on this host?)" >&2
  exit 1
}

echo "== MUTANT RED: BASELINE_BINARY = 'm0_footprint' (self-comparison) =="
# Use grep+temp+mv so the substitution is grep-quoted, not sed-bash
# escaped. Easy to read, easy to grep for the needle afterwards.
NEEDLE='const BASELINE_BINARY: &str = "chromium";'
REPLACEMENT='const BASELINE_BINARY: &str = "m0_footprint";'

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

if "${GATE[@]}" 2>&1 | grep -q "self-comparison"; then
  echo "confirmed RED as expected (self-comparison detected)"
else
  echo "FAIL: gate did not flag the self-comparison mutation" >&2
  git checkout -- "$FILE"
  exit 1
fi

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}" || true

echo "PASS: footprint_compare self-baseline mutation control"