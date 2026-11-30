#!/usr/bin/env bash
# Negative mutation control for M1.4 (WebfoldViewDom — tag containment).
#
# BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
#
# Mutation: remove the containment hypothesis `(h : t' ≠ t)` from
# `mismatch_close_then_text` (both the theorem's signature and its proof's
# use of `h`). The downstream consumer `concrete_no_leak_example` still
# calls it with 7 arguments including a `(by decide)` proof of `2 ≠ 1` —
# with the hypothesis removed, that call has too many arguments, so the
# downstream proof MUST fail to build.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
target="$repo_root/tools/webfold-view/proof/WebfoldViewDom.lean"

if [[ ! -f "$target" ]]; then
  echo "FAIL: $target not found" >&2
  exit 1
fi

cd "$repo_root/tools/webfold-view/proof"

if ! git diff --quiet -- WebfoldViewDom.lean; then
  echo "FAIL: tools/webfold-view/proof/WebfoldViewDom.lean has uncommitted changes; refusing to mutate" >&2
  exit 1
fi

echo "== BASELINE: lake build (expect GREEN) =="
if ! lake build WebfoldViewDom; then
  echo "FAIL: baseline build is not green before mutation" >&2
  exit 1
fi
echo "BASELINE: GREEN"

cleanup() {
  git checkout -- WebfoldViewDom.lean
}
trap cleanup EXIT

echo "== MUTANT: remove the containment hypothesis (h : t' ≠ t) =="
python3 - "$target" <<'PY'
import sys
path = sys.argv[1]
src = open(path).read()

old_sig = (
    "theorem mismatch_close_then_text (t' : Tag) (kids : List Node) (rest : List Frame)\n"
    "    (out : List Node) (t : Tag) (c : Nat) (h : t' ≠ t) :\n"
    "    step (step ((t', kids) :: rest, out) (.close t)) (.text c)\n"
    "      = step ((t', kids) :: rest, out) (.text c) := by\n"
    "  rw [close_mismatch_noop t' kids rest out t h]"
)
new_sig = (
    "theorem mismatch_close_then_text (t' : Tag) (kids : List Node) (rest : List Frame)\n"
    "    (out : List Node) (t : Tag) (c : Nat) :\n"
    "    step (step ((t', kids) :: rest, out) (.close t)) (.text c)\n"
    "      = step ((t', kids) :: rest, out) (.text c) := by\n"
    "  sorry"
)
assert old_sig in src, "expected mismatch_close_then_text text not found"
open(path, "w").write(src.replace(old_sig, new_sig, 1))
PY

echo "-- mutated signature: --"
grep -n "mismatch_close_then_text" WebfoldViewDom.lean

build_rc=0
lake build WebfoldViewDom || build_rc=$?

if [[ "$build_rc" -eq 0 ]]; then
  echo "FAIL: mutant build succeeded (expected RED: downstream concrete_no_leak_example should fail to typecheck against the narrowed signature)" >&2
  exit 1
fi
echo "MUTANT: RED (build failed, exit $build_rc — downstream consumer concrete_no_leak_example no longer matches)"

echo "== RESTORE: git checkout -- WebfoldViewDom.lean =="
git checkout -- WebfoldViewDom.lean
trap - EXIT

echo "== RESTORED: lake build (expect GREEN) =="
if ! lake build WebfoldViewDom; then
  echo "FAIL: restored build is not green" >&2
  exit 1
fi
echo "RESTORED: GREEN"

echo "PASS: M1.4 negative mutation control (dom containment hypothesis removal) BASELINE GREEN -> MUTANT RED -> RESTORE GREEN"
