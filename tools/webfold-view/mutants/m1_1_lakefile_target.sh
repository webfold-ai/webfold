#!/usr/bin/env bash
# Negative mutation control for M1.1 (tools/webfold-view/proof/ scaffold).
#
# BASELINE GREEN -> MUTANT RED -> RESTORE GREEN, per AGENTS.md Pillar 4 and
# TEST-PLAN.md's mutation-control protocol.
#
# Mutation: point lakefile.lean's default_target roots at a module that does
# not exist on disk. `lake build` MUST fail (RED). Restoring the clean
# source MUST return the gate to GREEN.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
lakefile="$repo_root/tools/webfold-view/proof/lakefile.lean"

if [[ ! -f "$lakefile" ]]; then
  echo "FAIL: $lakefile not found" >&2
  exit 1
fi

cd "$repo_root/tools/webfold-view/proof"

if ! git diff --quiet -- lakefile.lean; then
  echo "FAIL: tools/webfold-view/proof/lakefile.lean has uncommitted changes; refusing to mutate" >&2
  exit 1
fi

echo "== BASELINE: lake build (expect GREEN) =="
if ! lake build; then
  echo "FAIL: baseline build is not green before mutation" >&2
  exit 1
fi
echo "BASELINE: GREEN"

cleanup() {
  git checkout -- lakefile.lean
}
trap cleanup EXIT

echo "== MUTANT: point default_target roots at a nonexistent module =="
# Append a nonexistent module into whatever `roots := #[...]` currently
# holds, rather than assuming a specific (e.g. empty) roots list — the
# roots list grows as later M1 tasks land, so the mutation must be robust
# to its current contents, not just the M1.1-era empty list.
python3 - lakefile.lean <<'PY'
import re, sys
path = sys.argv[1]
src = open(path).read()
mutated, n = re.subn(
    r"roots := #\[(.*?)\]",
    lambda m: "roots := #[" + (m.group(1) + ", " if m.group(1).strip() else "") + "`NonexistentModule]",
    src,
    count=1,
)
assert n == 1, "expected exactly one `roots := #[...]` occurrence"
open(path, "w").write(mutated)
PY

echo "-- mutated roots line: --"
grep -n "roots :=" lakefile.lean

if lake build; then
  echo "FAIL: mutant build succeeded (expected RED)" >&2
  exit 1
fi
echo "MUTANT: RED (as expected)"

echo "== RESTORE: git checkout -- lakefile.lean =="
git checkout -- lakefile.lean
trap - EXIT

echo "== RESTORED: lake build (expect GREEN) =="
if ! lake build; then
  echo "FAIL: restored build is not green" >&2
  exit 1
fi
echo "RESTORED: GREEN"

echo "PASS: M1.1 negative mutation control (lakefile target) BASELINE GREEN -> MUTANT RED -> RESTORE GREEN"
