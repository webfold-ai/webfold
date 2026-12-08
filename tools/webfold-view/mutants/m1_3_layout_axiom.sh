#!/usr/bin/env bash
# Negative mutation control for M1.3 (WebfoldViewLayout — fold determinism).
#
# BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
#
# Mutation: replace the proved `combine_comm` theorem with an unproved
# `axiom` of the same statement. `lake build` still succeeds (an axiom
# type-checks without a proof term), so this mutation is invisible to the
# build gate by design — it is caught by the independent 0-axiom grep gate,
# exactly as AGENTS.md Pillar 3 / webfold-governance-check (b) requires.
# Restoring the clean source MUST return the grep gate to GREEN.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
target="$repo_root/tools/webfold-view/proof/WebfoldViewLayout.lean"

if [[ ! -f "$target" ]]; then
  echo "FAIL: $target not found" >&2
  exit 1
fi

cd "$repo_root/tools/webfold-view/proof"

if ! git diff --quiet -- WebfoldViewLayout.lean; then
  echo "FAIL: tools/webfold-view/proof/WebfoldViewLayout.lean has uncommitted changes; refusing to mutate" >&2
  exit 1
fi

axiom_grep() {
  grep -nE '(^|[^a-zA-Z_])axiom([^a-zA-Z_]|$)' "$repo_root"/tools/webfold-view/proof/*.lean
}

echo "== BASELINE: lake build + 0-axiom grep gate (expect GREEN) =="
if ! lake build WebfoldViewLayout; then
  echo "FAIL: baseline build is not green before mutation" >&2
  exit 1
fi
if axiom_grep >/dev/null; then
  echo "FAIL: baseline source already contains an axiom declaration" >&2
  exit 1
fi
echo "BASELINE: GREEN (build passes, 0 axioms)"

cleanup() {
  git checkout -- WebfoldViewLayout.lean
}
trap cleanup EXIT

echo "== MUTANT: weaken combine_comm from a proved theorem to an axiom =="
python3 - "$target" <<'PY'
import sys
path = sys.argv[1]
src = open(path).read()
old = (
    "theorem combine_comm (a b : Extent) : combine a b = combine b a := by\n"
    "  unfold combine\n"
    "  simp [Nat.max_comm, Nat.add_comm]"
)
new = "axiom combine_comm (a b : Extent) : combine a b = combine b a"
assert old in src, "expected combine_comm theorem text not found"
open(path, "w").write(src.replace(old, new, 1))
PY

echo "-- mutated source: --"
grep -n "combine_comm" WebfoldViewLayout.lean

build_rc=0
lake build WebfoldViewLayout || build_rc=$?
axiom_hits="$(axiom_grep || true)"

if [[ "$build_rc" -ne 0 ]]; then
  echo "note: build also went red (exit $build_rc) — acceptable, grep gate is the binding check"
fi
if [[ -z "$axiom_hits" ]]; then
  echo "FAIL: 0-axiom grep gate did not detect the injected axiom" >&2
  exit 1
fi
echo "MUTANT: RED (0-axiom grep gate found: $axiom_hits)"

echo "== RESTORE: git checkout -- WebfoldViewLayout.lean =="
git checkout -- WebfoldViewLayout.lean
trap - EXIT

echo "== RESTORED: lake build + 0-axiom grep gate (expect GREEN) =="
if ! lake build WebfoldViewLayout; then
  echo "FAIL: restored build is not green" >&2
  exit 1
fi
if axiom_grep >/dev/null; then
  echo "FAIL: restored source still contains an axiom declaration" >&2
  exit 1
fi
echo "RESTORED: GREEN (build passes, 0 axioms)"

echo "PASS: M1.3 negative mutation control (layout axiom weakening) BASELINE GREEN -> MUTANT RED -> RESTORE GREEN"
