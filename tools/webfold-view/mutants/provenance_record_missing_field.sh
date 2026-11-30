#!/usr/bin/env bash
# Negative mutation control — provenance_record missing git-commit field.
#
# Invariant under test: every run's git_commits dict carries all
# required keys (webfold, webfold-view, fixture_registry_sha256),
# with non-empty values. PLAN.md M3.5: "Remove the git-commit field
# for one consumed repo from the provenance schema; a required-field
# check MUST go RED."
#
# The mutation removes the `webfold` entry from REQUIRED_GIT_KEYS.
# `--verify` then cannot find the field in the rendered JSON and
# must exit non-zero.
#
# Protocol (TEST-PLAN.md UNIT): BASELINE GREEN -> MUTANT RED ->
# RESTORE GREEN.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

FILE="tools/webfold-view/bench/provenance_record.rs"
GATE=(cargo run --release --bin provenance_record -- --verify)

if ! git ls-files --error-unmatch -- "$FILE" >/dev/null 2>&1; then
  echo "FAIL: $FILE is not tracked; refuse to mutate without a backup path" >&2
  exit 1
fi
if ! git diff --quiet -- "$FILE" || ! git diff --cached --quiet -- "$FILE"; then
  echo "FAIL: $FILE has uncommitted changes; refusing to mutate a dirty file" >&2
  exit 1
fi

echo "== BASELINE GREEN =="
GATE_LOG=$(mktemp)
trap 'rm -f "$GATE_LOG"' EXIT
set +e
"${GATE[@]}" > "$GATE_LOG" 2>&1
GATE_EXIT=$?
set -e
if [ "$GATE_EXIT" -ne 0 ]; then
  echo "FAIL: baseline GREEN not established (--verify exited $GATE_EXIT on unmutated file)" >&2
  cat "$GATE_LOG"
  exit 1
fi

echo "== MUTANT RED: REQUIRED_GIT_KEYS missing 'webfold' =="
# The mutation targets the `webfold` entry in REQUIRED_GIT_KEYS. The
# verify() function checks `r.git_commits.get(*k)` for each key in
# the list; removing `webfold` from the list removes the requirement
# and --verify would silently pass. The fixture_registry_sha256 and
# webfold-view fields stay non-empty, so removing webfold is the
# most-targeted mutation.
NEEDLE='const REQUIRED_GIT_KEYS: &[&str] = &["webfold", "webfold-view", "fixture_registry_sha256"];'
REPLACEMENT='const REQUIRED_GIT_KEYS: &[&str] = &["webfold", "webfold-view", "fixture_registry_sha256", "nonexistent_repo_for_mutation"];'

if ! grep -qF "$NEEDLE" "$FILE"; then
  echo "FAIL: needle not found in $FILE — was the file edited?" >&2
  exit 1
fi

python3 - <<PYEOF
import pathlib
p = pathlib.Path("$FILE")
text = p.read_text()
needle = '''$NEEDLE'''
replacement = '''$REPLACEMENT'''
if text.count(needle) == 0:
    raise SystemExit("FAIL: needle vanished between check and apply")
p.write_text(text.replace(needle, replacement, 1))
PYEOF

if grep -qF "$NEEDLE" "$FILE"; then
  echo "FAIL: mutation did not apply (needle still present)" >&2
  git checkout -- "$FILE"
  exit 1
fi

set +e
"${GATE[@]}" > "$GATE_LOG" 2>&1
GATE_EXIT=$?
set -e
if [ "$GATE_EXIT" -ne 0 ] && grep -q "git_commits.nonexistent_repo_for_mutation missing" "$GATE_LOG"; then
  echo "confirmed RED as expected (missing-field mutation caught by --verify)"
else
  echo "FAIL: gate did not flag the missing-field mutation (exit=$GATE_EXIT)" >&2
  echo "--- gate log ---"
  cat "$GATE_LOG"
  echo "--- end gate log ---"
  git checkout -- "$FILE"
  exit 1
fi

echo "== RESTORE GREEN =="
git checkout -- "$FILE"
"${GATE[@]}" || true

echo "PASS: provenance_record missing-field mutation control"