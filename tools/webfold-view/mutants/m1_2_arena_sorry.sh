#!/usr/bin/env bash
# Negative mutation control for M1.2 (WebfoldViewArena — stack-depth bound).
#
# BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
#
# Mutation: replace the proof body of `depth_never_exceeds_bound` with
# `sorry`. Because tools/webfold-view/proof/lakefile.lean sets `warningAsError := true`, the
# "declaration uses sorry" warning `lake build` emits becomes a hard build
# failure — RED. The independent 0-sorry grep gate MUST also go RED.
# Restoring the clean source MUST return both to GREEN.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
target="$repo_root/tools/webfold-view/proof/WebfoldViewArena.lean"

if [[ ! -f "$target" ]]; then
  echo "FAIL: $target not found" >&2
  exit 1
fi

cd "$repo_root/tools/webfold-view/proof"

if ! git diff --quiet -- WebfoldViewArena.lean; then
  echo "FAIL: tools/webfold-view/proof/WebfoldViewArena.lean has uncommitted changes; refusing to mutate" >&2
  exit 1
fi

echo "== BASELINE: lake build (expect GREEN) =="
if ! lake build WebfoldViewArena; then
  echo "FAIL: baseline build is not green before mutation" >&2
  exit 1
fi
if grep -q "sorry" WebfoldViewArena.lean; then
  echo "FAIL: baseline source already contains sorry" >&2
  exit 1
fi
echo "BASELINE: GREEN (0 sorries)"

cleanup() {
  git checkout -- WebfoldViewArena.lean
}
trap cleanup EXIT

echo "== MUTANT: replace depth_never_exceeds_bound's proof body with sorry =="
python3 - "$target" <<'PY'
import re, sys
path = sys.argv[1]
src = open(path).read()
marker = "theorem depth_never_exceeds_bound :"
i = src.index(marker)
j = src.index(":= by", i)
end = src.index("\n\n", j)
mutated = src[:j] + ":= by\n  sorry" + src[end:]
open(path, "w").write(mutated)
PY

echo "-- mutated source contains sorry: --"
grep -n "sorry" WebfoldViewArena.lean

build_rc=0
lake build WebfoldViewArena || build_rc=$?
sorry_count="$(grep -c "sorry" WebfoldViewArena.lean || true)"

if [[ "$build_rc" -eq 0 ]]; then
  echo "FAIL: mutant build succeeded (expected RED from warningAsError on sorry)" >&2
  exit 1
fi
if [[ "$sorry_count" -eq 0 ]]; then
  echo "FAIL: 0-sorry grep gate did not detect the injected sorry" >&2
  exit 1
fi
echo "MUTANT: RED (build failed, exit $build_rc; grep gate found $sorry_count sorry occurrence(s))"

echo "== RESTORE: git checkout -- WebfoldViewArena.lean =="
git checkout -- WebfoldViewArena.lean
trap - EXIT

echo "== RESTORED: lake build (expect GREEN) =="
if ! lake build WebfoldViewArena; then
  echo "FAIL: restored build is not green" >&2
  exit 1
fi
if grep -q "sorry" WebfoldViewArena.lean; then
  echo "FAIL: restored source still contains sorry" >&2
  exit 1
fi
echo "RESTORED: GREEN (0 sorries)"

echo "PASS: M1.2 negative mutation control (arena sorry injection) BASELINE GREEN -> MUTANT RED -> RESTORE GREEN"
