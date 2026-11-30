#!/usr/bin/env bash
# Negative mutation control — M3.1 CDP-surface compat matrix.
#
# Invariant under test: the curated matrix in
# `bench/cdp_compat_matrix.rs` MUST keep a set of CDP methods
# (CHECK_FIXTURE) at their declared status. The mutation this control
# catches is the simplest one: editing a row marked `unsupported` (e.g.,
# `Page.captureScreenshot`) to `supported` without the underlying
# `webfold` API actually existing. PLAN.md M3.1: "Mutate the matrix
# generator to mark an unsupported CDP method as supported; a known-
# unsupported-method fixture MUST flip the check to RED."
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED ->
# RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="tools/webfold-view/bench/cdp_compat_matrix.rs"
GATE=(cargo run --release --bin cdp_compat_matrix -- --check)

if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi
# Also reject if the file is untracked — `git checkout -- <file>` does
# not restore an untracked file and the script would leave the mutation
# in place.
if ! git ls-files --error-unmatch -- "$FILE" >/dev/null 2>&1; then
  echo "FAIL: $FILE is not tracked by git; refuse to mutate without a backup path" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
"${GATE[@]}"

echo "== MUTANT RED: mark Page.captureScreenshot as supported =="
# `captureScreenshot` is an `unsupported` row in the matrix. Flipping it
# to `supported` violates the CHECK_FIXTURE and must make --check exit
# non-zero. The matrix is multi-line per row, so the sed targets the
# `status:` line in the row whose preceding `method:` line is
# `captureScreenshot`.
sed -i '/method: "captureScreenshot"/{n;s|status: Status::Unsupported,|status: Status::Supported,|;}' "$FILE"

if ! "${GATE[@]}"; then
  echo "confirmed RED as expected (Page.captureScreenshot is now wrongly marked supported)"
else
  echo "FAIL: gate stayed GREEN after mutation — control cannot detect the fault" >&2
  git checkout -- "$FILE"
  exit 1
fi

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}"

echo "PASS: M3.1 cdp_compat_matrix unsupported-marked-supported mutation control"