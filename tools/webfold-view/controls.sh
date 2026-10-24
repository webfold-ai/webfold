#!/usr/bin/env bash
# webfold-view's negative mutation control suite (AGENTS.md §7, PR acceptance
# criterion 2; PLAN.md's cross-milestone rule; TEST-PLAN.md's UNIT protocol).
#
# Runs every tools/webfold-view/mutants/*.sh control in order. Each control is
# independently responsible for BASELINE GREEN -> MUTANT RED -> RESTORE GREEN and
# for leaving the working tree clean (`git checkout` on its own target file) even
# on failure. This script additionally verifies the tree is clean before it starts
# and clean again after every control, so a control that mutates and fails to
# restore cannot silently corrupt the next one.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

MUTANTS_DIR="tools/webfold-view/mutants"

if [[ ! -d "$MUTANTS_DIR" ]]; then
  echo "FAIL: $MUTANTS_DIR does not exist" >&2
  exit 1
fi

if ! git diff --quiet || ! git diff --cached --quiet; then
  echo "FAIL: working tree is not clean; commit or stash before running controls.sh" >&2
  git status --short >&2
  exit 1
fi

mapfile -t controls < <(find "$MUTANTS_DIR" -maxdepth 1 -name '*.sh' -type f | sort)

if [[ ${#controls[@]} -eq 0 ]]; then
  echo "FAIL: no mutation controls found under $MUTANTS_DIR" >&2
  exit 1
fi

echo "webfold-view mutation control suite: ${#controls[@]} control(s)"
echo

failed=0
for control in "${controls[@]}"; do
  echo "############################################################"
  echo "# $control"
  echo "############################################################"
  if bash "$control"; then
    echo "-> PASS: $control"
  else
    echo "-> FAIL: $control" >&2
    failed=1
  fi
  if ! git diff --quiet || ! git diff --cached --quiet; then
    echo "FAIL: $control left the working tree dirty after running" >&2
    git status --short >&2
    failed=1
  fi
  echo
done

if [[ "$failed" -ne 0 ]]; then
  echo "FAIL: one or more mutation controls did not pass" >&2
  exit 1
fi

echo "PASS: all ${#controls[@]} mutation control(s) demonstrated BASELINE GREEN -> MUTANT RED -> RESTORE GREEN"
