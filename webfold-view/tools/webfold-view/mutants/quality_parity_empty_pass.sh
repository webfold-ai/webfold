#!/usr/bin/env bash
# Negative mutation control — quality_parity partial-score branch.
#
# Invariant under test: a non-empty extraction with missing expected
# substrings MUST report a partial quality score (< 1.0), not 1.0.
# PLAN.md M3.4: "Mutate the quality scorer to accept an empty
# extraction as a pass; a known-bad-input control (per TEST-PLAN.md
# §PARITY) MUST go RED."
#
# The unit test `tests::non_empty_partial_scores_partial_not_one` in
# bench/quality_parity.rs is the known-bad-input control. The
# mutation targets the partial-score branch's final expression
# (the `(md.chars().count() as f64 / expected.min_chars as f64)`
# multiplier) and replaces it with `1.0`. The test must then fail.
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED ->
# RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="bench/quality_parity.rs"
GATE=(cargo test --bin quality_parity)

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
  echo "FAIL: baseline GREEN not established (cargo test failed on the unmutated file)" >&2
  exit 1
}

echo "== MUTANT RED: partial-score branch returns 1.0 (instead of partial) =="
# The partial branch's last expression is the char-floor multiplier.
# Replacing it with 1.0 makes the partial score always 1.0.
NEEDLE='* (md.chars().count() as f64 / min_chars as f64)'
REPLACEMENT='1.0'

if ! grep -qF "$NEEDLE" "$FILE"; then
  echo "FAIL: needle not found in $FILE — was the file edited?" >&2
  exit 1
fi

# Sanity check: ensure the matched line is inside score_markdown's
# partial branch (the line above has `h as f64 / total as f64`).
LINE_NUM=$(grep -nF "$NEEDLE" "$FILE" | head -1 | cut -d: -f1)
PREV_LINE=$(sed -n "$((LINE_NUM - 1))p" "$FILE")
if ! grep -q "h as f64 / total as f64" <<< "$PREV_LINE"; then
  echo "FAIL: needle is not in the partial-score branch; got line $LINE_NUM with prev '$PREV_LINE'" >&2
  exit 1
fi

sed -i "s/$(printf '%s' "$NEEDLE" | sed 's/[][\.*^$/]/\\&/g')/$(printf '%s' "$REPLACEMENT" | sed 's/[][\.*^$/]/\\&/g')/g" "$FILE"

if grep -qF "$NEEDLE" "$FILE"; then
  echo "FAIL: mutation did not apply (needle still present)" >&2
  git checkout -- "$FILE"
  exit 1
fi

if "${GATE[@]}" 2>&1 | grep -q "non_empty_partial_scores_partial_not_one .* FAILED"; then
  echo "confirmed RED as expected (partial-score mutation caught by unit test)"
else
  echo "FAIL: gate did not flag the partial-score mutation" >&2
  git checkout -- "$FILE"
  exit 1
fi

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}" || true

echo "PASS: quality_parity partial-score mutation control"