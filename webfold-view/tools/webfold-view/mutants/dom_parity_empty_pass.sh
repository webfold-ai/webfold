#!/usr/bin/env bash
# Negative mutation control — dom_parity empty-extraction pass.
#
# Invariant under test: every fixture must report structural quality
# 1.0 (HTML landmarks == DOM landmarks for each of title/h1/h2/p/a/code/img).
# PLAN.md M3.4's broader negative-mutation rule: a mutation that
# silently makes the gate pass MUST be caught.
#
# The mutation targets the per-fixture quality line:
#     let quality = if total == 0 { 1.0 } else { matches as f64 / total as f64 };
# Replacing the else-branch's `matches as f64` with `total as f64` makes
# every fixture report 1.0 (numerator equal to denominator by
# construction). The test then asserts --check exits non-zero with
# "structural-parity violation" in its diagnostic.
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED ->
# RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="bench/dom_parity.rs"
GATE=(cargo run --release --bin dom_parity -- --check)

if ! git ls-files --error-unmatch -- "$FILE" >/dev/null 2>&1; then
  echo "FAIL: $FILE is not tracked; refuse to mutate without a backup path" >&2
  exit 1
fi
if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
GATE_LOG=$(mktemp)
trap 'rm -f "$GATE_LOG"' EXIT
set +e
"${GATE[@]}" > "$GATE_LOG" 2>&1
GATE_EXIT=$?
set -e
if [ "$GATE_EXIT" -ne 0 ]; then
  echo "FAIL: baseline GREEN not established (--check exited $GATE_EXIT on unmutated file)" >&2
  cat "$GATE_LOG"
  exit 1
fi

echo "== MUTANT RED: per-fixture quality always reports 1.0 =="
NEEDLE='matches as f64 / total as f64'
REPLACEMENT='total as f64 / total as f64'

if ! grep -qF "$NEEDLE" "$FILE"; then
  echo "FAIL: needle not found in $FILE — was the file edited?" >&2
  exit 1
fi

python3 - <<PYEOF
import pathlib
p = pathlib.Path("$FILE")
text = p.read_text()
needle = '''$NEEDLE'''
replacement = '''$REPLACEMENT'''
if text.count(needle) == 0:
    raise SystemExit("FAIL: needle vanished between check and apply")
p.write_text(text.replace(needle, replacement, 1))
PYEOF

if grep -qF "$NEEDLE" "$FILE"; then
  echo "FAIL: mutation did not apply (needle still present)" >&2
  git checkout -- "$FILE"
  exit 1
fi

set +e
"${GATE[@]}" > "$GATE_LOG" 2>&1
GATE_EXIT=$?
set -e
if [ "$GATE_EXIT" -ne 0 ] && grep -q "structural-parity violation" "$GATE_LOG"; then
  echo "confirmed RED as expected (always-1.0 mutation caught by --check)"
else
  echo "FAIL: gate did not flag the always-1.0 mutation (exit=$GATE_EXIT)" >&2
  echo "--- gate log ---"
  cat "$GATE_LOG"
  echo "--- end gate log ---"
  git checkout -- "$FILE"
  exit 1
fi

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}" || true

echo "PASS: dom_parity always-1.0 mutation control"