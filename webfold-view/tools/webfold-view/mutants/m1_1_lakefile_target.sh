#!/usr/bin/env bash
# Negative mutation control for M1.1 (proof/ scaffold).
#
# BASELINE GREEN -> MUTANT RED -> RESTORE GREEN, per AGENTS.md Pillar 4 and
# TEST-PLAN.md's mutation-control protocol.
#
# Mutation: point lakefile.lean's default_target roots at a module that does
# not exist on disk. `lake build` MUST fail (RED). Restoring the clean
# source MUST return the gate to GREEN.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
lakefile="$repo_root/proof/lakefile.lean"

if [[ ! -f "$lakefile" ]]; then
  echo "FAIL: $lakefile not found" >&2
  exit 1
fi

cd "$repo_root/proof"

if ! git diff --quiet -- lakefile.lean; then
  echo "FAIL: proof/lakefile.lean has uncommitted changes; refusing to mutate" >&2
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
sed -i 's/roots := #\[\]/roots := #[`NonexistentModule]/' lakefile.lean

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
