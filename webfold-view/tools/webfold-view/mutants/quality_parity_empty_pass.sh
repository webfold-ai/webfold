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
# Multiply it by 1.0 and comment-out the rest so the partial score
# becomes `(h/total) * 1.0` (always 1.0 when all substrings hit)
# without breaking the surrounding expression syntax. Use python
# for the substitution — sed's escape rules get fragile across the
# nested shell interpolation here.
NEEDLE='* (md.chars().count() as f64 / min_chars as f64)'
REPLACEMENT='* 1.0 /* mutated: ignore the char-floor ratio */'

if ! grep -qF "$NEEDLE" "$FILE"; then
  echo "FAIL: needle not found in $FILE — was the file edited?" >&2
  exit 1
fi

LINE_NUM=$(grep -nF "$NEEDLE" "$FILE" | head -1 | cut -d: -f1)
PREV_LINE=$(sed -n "$((LINE_NUM - 1))p" "$FILE")
if ! grep -q "h as f64 / total as f64" <<< "$PREV_LINE"; then
  echo "FAIL: needle is not in the partial-score branch; got line $LINE_NUM with prev '$PREV_LINE'" >&2
  exit 1
fi

python3 - <<PYEOF
import pathlib, os
p = pathlib.Path("$FILE")
text = p.read_text()
needle = '''$NEEDLE'''
replacement = '''$REPLACEMENT'''
count = text.count(needle)
if count == 0:
    raise SystemExit("FAIL: needle vanished between check and apply")
new = text.replace(needle, replacement, 1)
p.write_text(new)
PYEOF

# Verify the mutation is on disk before running cargo (in case of
# filesystem buffering or python exit-without-flush edge cases).
if grep -qF "$NEEDLE" "$FILE"; then
  echo "FAIL: mutation did not apply (needle still present after python)" >&2
  git checkout -- "$FILE"
  exit 1
fi

if grep -qF "$NEEDLE" "$FILE"; then
  echo "FAIL: mutation did not apply (needle still present)" >&2
  git checkout -- "$FILE"
  exit 1
fi

# Capture cargo's exit and grep's match separately so set -o pipefail
# on a failing cargo test doesn't poison the gate's exit.
GATE_LOG=$(mktemp)
trap 'rm -f "$GATE_LOG"' EXIT
set +e
"${GATE[@]}" > "$GATE_LOG" 2>&1
CARGO_EXIT=$?
set -e
if grep -q "non_empty_partial_scores_partial_not_one.*FAILED" "$GATE_LOG"; then
  echo "confirmed RED as expected (partial-score mutation caught by unit test)"
else
  echo "FAIL: gate did not flag the partial-score mutation" >&2
  echo "--- gate log (cargo exit $CARGO_EXIT) ---"
  tail -30 "$GATE_LOG"
  echo "--- end gate log ---"
  git checkout -- "$FILE"
  exit 1
fi
rm -f "$GATE_LOG"
trap - EXIT

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}" || true

echo "PASS: quality_parity partial-score mutation control"