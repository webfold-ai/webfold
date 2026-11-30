#!/usr/bin/env bash
# Negative mutation control — quality_parity partial-score branch.
#
# Invariant under test: a non-empty extraction that misses the character floor
# MUST report a partial quality score (< 1.0), not 1.0.
# PLAN.md M3.4: "Mutate the quality scorer ... a known-bad-input control (per
# TEST-PLAN.md §PARITY) MUST go RED."
#
# The unit test `tests::non_empty_partial_scores_partial_not_one` calls the
# PRODUCTION scorer `score_markdown` (the same function `score_one` uses). The
# mutation replaces the char-floor multiplier in that function with `1.0`. (An
# earlier version of this control mutated a test-local mirror of the formula,
# which proved nothing about the shipped code.)
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="tools/webfold-view/bench/quality_parity.rs"
GATE=(cargo test --locked --bin quality_parity)
PATTERN='\* \(chars as f64 / min_chars as f64\)'
REPLACEMENT='* 1.0 /* mutated: ignore the char-floor ratio */'

if ! git ls-files --error-unmatch -- "$FILE" >/dev/null 2>&1; then
  echo "FAIL: $FILE is not tracked; refuse to mutate without a backup path" >&2
  exit 1
fi
if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi
if [ "$(grep -cE "$PATTERN" "$FILE")" -ne 1 ]; then
  echo "FAIL: char-floor multiplier must occur exactly once in $FILE — was the file edited?" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
"${GATE[@]}"

echo "== MUTANT RED: partial-score branch ignores the char floor =="
python3 - "$FILE" "$PATTERN" "$REPLACEMENT" <<'PYEOF'
import pathlib, re, sys
p = pathlib.Path(sys.argv[1])
text = p.read_text()
new, n = re.subn(sys.argv[2], sys.argv[3], text, count=1)
if n != 1:
    raise SystemExit("FAIL: pattern vanished between check and apply")
p.write_text(new)
PYEOF

if grep -qE "$PATTERN" "$FILE"; then
  echo "FAIL: mutation did not apply" >&2
  git checkout -- "$FILE"
  exit 1
fi

GATE_LOG=$(mktemp)
trap 'rm -f "$GATE_LOG"; git checkout -- "$FILE"' EXIT
set +e
"${GATE[@]}" > "$GATE_LOG" 2>&1
GATE_EXIT=$?
set -e
if [ "$GATE_EXIT" -ne 0 ] && grep -q "non_empty_partial_scores_partial_not_one.*FAILED" "$GATE_LOG"; then
  echo "confirmed RED as expected (partial-score mutation caught by unit test)"
else
  echo "FAIL: gate did not flag the partial-score mutation (exit=$GATE_EXIT)" >&2
  tail -30 "$GATE_LOG" >&2
  exit 1
fi

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
trap 'rm -f "$GATE_LOG"' EXIT
"${GATE[@]}"

echo "PASS: quality_parity partial-score mutation control"
