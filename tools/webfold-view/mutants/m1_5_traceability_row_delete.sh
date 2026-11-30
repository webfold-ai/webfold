#!/usr/bin/env bash
# Negative mutation control for M1.5 (tools/webfold-view/proof/TRACEABILITY.md row-count gate).
#
# BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
#
# Mutation: delete one TRACEABILITY.md row while its theorem still exists
# in tools/webfold-view/proof/*.lean. tools/webfold-view/traceability_check.sh's row-count-vs-
# theorem-count check MUST go RED. Restoring the clean source MUST return
# it to GREEN.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
target="$repo_root/tools/webfold-view/proof/TRACEABILITY.md"
check_script="$repo_root/tools/webfold-view/traceability_check.sh"

if [[ ! -f "$target" ]]; then
  echo "FAIL: $target not found" >&2
  exit 1
fi
if [[ ! -x "$check_script" ]]; then
  echo "FAIL: $check_script not found or not executable" >&2
  exit 1
fi

cd "$repo_root"

if ! git diff --quiet -- tools/webfold-view/proof/TRACEABILITY.md; then
  echo "FAIL: tools/webfold-view/proof/TRACEABILITY.md has uncommitted changes; refusing to mutate" >&2
  exit 1
fi

echo "== BASELINE: traceability_check.sh (expect GREEN) =="
if ! "$check_script"; then
  echo "FAIL: baseline traceability check is not green before mutation" >&2
  exit 1
fi
echo "BASELINE: GREEN"

cleanup() {
  git checkout -- tools/webfold-view/proof/TRACEABILITY.md
}
trap cleanup EXIT

echo "== MUTANT: delete one row (close_match_pops) while its theorem still exists =="
rows_before="$(grep -cE '^\| `[A-Za-z0-9_'"'"']+` \|' tools/webfold-view/proof/TRACEABILITY.md)"
# NOTE: GNU sed treats an unescaped '\|' inside a BRE as alternation (a GNU
# extension), not a literal pipe. Do not backslash-escape the pipe here —
# that would turn this address into "match everything" and wipe the whole
# table instead of the one target row.
sed -i '/^| `close_match_pops` |/d' tools/webfold-view/proof/TRACEABILITY.md
rows_after="$(grep -cE '^\| `[A-Za-z0-9_'"'"']+` \|' tools/webfold-view/proof/TRACEABILITY.md)"

if grep -q 'close_match_pops' tools/webfold-view/proof/TRACEABILITY.md; then
  echo "FAIL: mutation did not remove the close_match_pops row" >&2
  exit 1
fi
if [[ "$rows_after" -ne $((rows_before - 1)) ]]; then
  echo "FAIL: mutation removed the wrong number of rows (before=$rows_before, after=$rows_after, expected exactly one fewer)" >&2
  exit 1
fi
if ! grep -q '^theorem close_match_pops' tools/webfold-view/proof/WebfoldViewDom.lean; then
  echo "FAIL: close_match_pops theorem unexpectedly missing from source" >&2
  exit 1
fi

check_rc=0
"$check_script" || check_rc=$?

if [[ "$check_rc" -eq 0 ]]; then
  echo "FAIL: mutant traceability check succeeded (expected RED)" >&2
  exit 1
fi
echo "MUTANT: RED (traceability_check.sh exit $check_rc)"

echo "== RESTORE: git checkout -- tools/webfold-view/proof/TRACEABILITY.md =="
git checkout -- tools/webfold-view/proof/TRACEABILITY.md
trap - EXIT

echo "== RESTORED: traceability_check.sh (expect GREEN) =="
if ! "$check_script"; then
  echo "FAIL: restored traceability check is not green" >&2
  exit 1
fi
echo "RESTORED: GREEN"

echo "PASS: M1.5 negative mutation control (traceability row deletion) BASELINE GREEN -> MUTANT RED -> RESTORE GREEN"
