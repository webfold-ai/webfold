#!/usr/bin/env bash
# Negative mutation control — M0.5 bench/m0_footprint RSS sampler.
#
# Invariant under test: the "after" VmRSS sample is taken after the workload runs,
# not frozen to the "before" (process-start) value. PLAN.md M0.5's named mutation:
# "Mutate the RSS sampler to read /proc/self/status once at process start instead
# of after load; a before/after-load delta test MUST go RED."
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="tools/webfold-view/bench/m0_footprint.rs"
GATE=(cargo test -p webfold-view --bin m0_footprint)

if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
"${GATE[@]}"

echo "== MUTANT RED: after-load RSS sample frozen to the before-load value =="
sed -i 's/let rss_after_kb = read_vm_rss_kb();/let rss_after_kb = rss_before_kb;/' "$FILE"
if ! grep -q 'let rss_after_kb = rss_before_kb;' "$FILE"; then
  echo "FAIL: mutation did not apply (target line not found)" >&2
  exit 1
fi

if "${GATE[@]}"; then
  echo "FAIL: gate stayed GREEN after mutation — control cannot detect the fault" >&2
  git checkout -- "$FILE"
  exit 1
fi
echo "confirmed RED as expected (after-sample no longer reflects the real load)"

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}"

echo "PASS: M0.5 bench/m0_footprint RSS-sampled-after-load mutation control"
