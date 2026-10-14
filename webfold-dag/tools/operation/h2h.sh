#!/usr/bin/env bash
# W9+ h2h CI gate: run the operation_bench_h2h binary, parse the
# JSON report, compare the accuracy against a threshold. Fails the
# build if the accuracy drops below the threshold.
#
# Usage: tools/operation/h2h.sh
#        tools/operation/h2h.sh --n 5
#        tools/operation/h2h.sh --threshold 0.95
#
# Default threshold: 0.95 (95% accuracy on the labeled dataset).
# The h2h dataset is 15 items; 95% means at most one fail is
# tolerated in a run of n=5 per site (so a single flaky site
# doesn't break the gate).

set -euo pipefail

N=5
THRESHOLD=0.95

while [[ $# -gt 0 ]]; do
    case "$1" in
        --n) N="$2"; shift 2 ;;
        --threshold) THRESHOLD="$2"; shift 2 ;;
        *) echo "unknown arg: $1" >&2; exit 2 ;;
    esac
done

REPO_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
BIN="$REPO_ROOT/.agent-work/f03-stage/webfold/target/release/operation_bench_h2h"

# The bench binary lives in the webfold crate's bin target.
# Find it relative to the worktree.
WORKTREE_BIN="$REPO_ROOT/.agent-work/f03-stage/webfold/target/release/operation_bench_h2h"
if [[ ! -x "$WORKTREE_BIN" ]]; then
    echo "h2h: building operation_bench_h2h (release)..." >&2
    cargo build --release --bin operation_bench_h2h \
        --manifest-path "$REPO_ROOT/.agent-work/f03-stage/webfold/Cargo.toml" >&2
fi

REPORT="$("$WORKTREE_BIN" --n "$N")"

echo "$REPORT" | jq .

# Accuracy check: webfold_pass / webfold_total >= THRESHOLD.
PASS=$(echo "$REPORT" | jq '.totals.webfold_pass')
TOTAL=$(echo "$REPORT" | jq '.totals.webfold_total')
PLAIN_PASS=$(echo "$REPORT" | jq '.totals.plain_pass')
PLAIN_TOTAL=$(echo "$REPORT" | jq '.totals.plain_total')

# Use awk for the floating-point comparison.
ACC=$(awk -v p="$PASS" -v t="$TOTAL" 'BEGIN { if (t > 0) printf "%.4f", p / t; else print "0.0000" }')
PLAIN_ACC=$(awk -v p="$PLAIN_PASS" -v t="$PLAIN_TOTAL" 'BEGIN { if (t > 0) printf "%.4f", p / t; else print "0.0000" }')

echo ""
echo "webfold: $PASS/$TOTAL  (acc $ACC)"
echo "plain : $PLAIN_PASS/$PLAIN_TOTAL  (acc $PLAIN_ACC)"

# Threshold check
if (( $(awk -v a="$ACC" -v t="$THRESHOLD" 'BEGIN { print (a < t) }') )); then
    echo ""
    echo "FAIL: webfold accuracy $ACC < threshold $THRESHOLD"
    exit 1
fi

# Sanity check: webfold should match or exceed the plain HTTP
# baseline (it has the W2 classifier + body-shape signals).
if (( $(awk -v w="$ACC" -v p="$PLAIN_ACC" 'BEGIN { print (w + 0.001 < p) }') )); then
    echo ""
    echo "FAIL: webfold accuracy $ACC is below plain HTTP baseline $PLAIN_ACC"
    exit 1
fi

echo ""
echo "OK: webfold $ACC >= threshold $THRESHOLD, >= plain $PLAIN_ACC"
