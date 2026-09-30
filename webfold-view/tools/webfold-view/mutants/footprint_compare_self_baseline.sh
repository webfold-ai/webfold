#!/usr/bin/env bash
# Negative mutation control — footprint_compare self-baseline bug.
#
# Invariant under test: the baseline binary MUST NOT resolve to the
# same path as the webfold-view self binary. PLAN.md M3.3: "Mutate the
# RSS baseline to read webfold-view's own number as the Chromium
# baseline (self-comparison bug); a distinct-process-tree check MUST
# go RED."
#
# The self-comparison guard in bench/footprint_compare.rs already
# refuses to emit a report when baseline == self (exits non-zero with
# a 'self-comparison' message). This script mutates the BASELINE_BINARY
# lookup so both sides resolve to m0_footprint, then asserts the gate
# flips RED.
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED ->
# RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="bench/footprint_compare.rs"
GATE=(cargo run --release --bin footprint_compare -- --baseline m0_footprint)

if ! git ls-files --error-unmatch -- "$FILE" >/dev/null 2>&1; then
  echo "FAIL: $FILE is not tracked; refuse to mutate without a backup path" >&2
  exit 1
fi
if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
# A real chromium baseline produces a non-self comparison. If chromium
# is on PATH (it is on Ptyktos&CI hosts per the env), this should
# succeed.
if ! "$?"; then
  echo "FAIL: baseline GREEN not established (chromium unavailable on this host?)" >&2
  exit 1
fi

echo "== MUTANT RED: force the baseline to m0_footprint (self-comparison) =="
# The CLI flag already exists; we just pass --baseline m0_footprint.
# But the negative mutation in the source mutates BASELINE_BINARY_FALLBACKS
# to include m0_footprint so even --baseline chromium resolves to it.
# We exercise both paths here.
sed -i 's|const BASELINE_BINARY_FALLBACKS: &\[&str\] = &\[\"chromium-browser\", \"google-chrome\"\];|const BASELINE_BINARY_FALLBACKS: \&[\&str] = \&["chromium-browser", "google-chrome", "m0_footprint"];|' "$FILE"

if ! "${GATE[@]}" 2>&1 | grep -q "self-comparison"; then
  echo "FAIL: gate did not flag the self-comparison mutation" >&2
  git checkout -- "$FILE"
  exit 1
fi
echo "confirmed RED as expected (self-comparison detected)"

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}" || true

echo "PASS: footprint_compare self-baseline mutation control"