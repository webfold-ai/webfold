#!/usr/bin/env bash
# Negative mutation control — cdp_compat_matrix wire-protocol status parser.
#
# Invariant under test: `--against-cdp-conformance` reads webfold's generated
# CDP-CONFORMANCE JSON and keeps the four wire statuses distinct
# (PASS | FAIL | NO-OP-ACKNOWLEDGED | UNSUPPORTED). If the parser collapses a
# failing method into PASS, the side-by-side report would show a method as
# answered when the server errored on every call: exactly the conflation this
# mode exists to prevent.
#
# Mutation: map the string "FAIL" to `WireStatus::Pass` in `WireStatus::parse`.
# The unit tests (`status_strings_round_trip_and_unknown_is_rejected`,
# `sample_fixture_parses_with_all_four_statuses`) must go RED.
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="tools/webfold-view/bench/cdp_compat_matrix.rs"
GATE=(cargo test --locked --bin cdp_compat_matrix)
NEEDLE='"FAIL" => Some(Self::Fail),'
REPLACEMENT='"FAIL" => Some(Self::Pass),'

if ! git ls-files --error-unmatch -- "$FILE" >/dev/null 2>&1; then
  echo "FAIL: $FILE is not tracked; refuse to mutate without a backup path" >&2
  exit 1
fi
if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi
if [ "$(grep -cF "$NEEDLE" "$FILE")" -ne 1 ]; then
  echo "FAIL: needle must occur exactly once in $FILE — was the file edited?" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
"${GATE[@]}"

echo "== MUTANT RED: \"FAIL\" parsed as PASS =="
python3 - "$FILE" "$NEEDLE" "$REPLACEMENT" <<'PYEOF'
import pathlib, sys
p = pathlib.Path(sys.argv[1])
text = p.read_text()
if text.count(sys.argv[2]) != 1:
    raise SystemExit("FAIL: needle vanished between check and apply")
p.write_text(text.replace(sys.argv[2], sys.argv[3], 1))
PYEOF

if grep -qF "$NEEDLE" "$FILE"; then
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
if [ "$GATE_EXIT" -ne 0 ] && grep -q "FAILED" "$GATE_LOG"; then
  echo "confirmed RED as expected (FAIL->PASS parser mutation caught by unit tests)"
else
  echo "FAIL: gate did not flag the parser mutation (exit=$GATE_EXIT)" >&2
  tail -30 "$GATE_LOG" >&2
  exit 1
fi

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
trap 'rm -f "$GATE_LOG"' EXIT
"${GATE[@]}"

echo "PASS: cdp_compat_matrix wire-status parser mutation control"
