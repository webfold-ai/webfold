#!/usr/bin/env bash
# dom_tokenizer_mutants.sh — mutation controls for the HTML tokenizer.
#
# The tokenizer was extended because real pages proved it wrong: github.com, Wikipedia,
# LinkedIn, Amazon and x.com each produced **zero** characters of text and **one** rectangle,
# because one unmatched close tag unwound the element stack and the document root was then
# overwritten by whatever element came last in the file. A fix with no mutation control is a fix
# the next "simplification" silently undoes, so every rule added here gets a mutant, and every
# mutant must turn `tests/dom_tokenizer.rs` red.
#
# The mutations themselves live in `mutate.py` as exact literal replacements: a `sed` that
# matches nothing reports a false pass, and one that half-matches reports a false failure.
set -uo pipefail

CRATE="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$CRATE" || exit 1

TARGETS=(src/headless.rs src/dom.rs)
BACKUP_DIR="$CRATE/.mutant-backups"
FAILED=0

cleanup() { restore; }
restore() {
  [ -d "$BACKUP_DIR" ] || return 0
  for f in "${TARGETS[@]}"; do
    [ -f "$BACKUP_DIR/$(basename "$f")" ] && mv -f "$BACKUP_DIR/$(basename "$f")" "$f" && touch "$f"
  done
  rm -rf "$BACKUP_DIR"
  return 0
}
trap cleanup EXIT

run_suite() { cargo test -q --test dom_tokenizer >/dev/null 2>&1; }

echo "mutation controls for the HTML tokenizer"

if ! run_suite; then
  echo "  baseline suite is RED — fix the tokenizer before trusting any mutant" >&2
  exit 1
fi
echo "  baseline: green"

mkdir -p "$BACKUP_DIR"
for f in "${TARGETS[@]}"; do cp "$f" "$BACKUP_DIR/$(basename "$f")"; done

run_mutant() {
  local file="$1" name="$2"
  if ! python3 tools/mutation/mutate.py "$file" "$name" 2>/tmp/mutant.err; then
    echo "  BROKEN MUTANT: $name — $(cat /tmp/mutant.err)" >&2
    FAILED=1; restore; mkdir -p "$BACKUP_DIR"
    for f in "${TARGETS[@]}"; do cp "$CRATE/$f" "$BACKUP_DIR/$(basename "$f")"; done
    return
  fi
  if run_suite; then
    echo "  BROKEN CONTROL: $name — the suite stayed green" >&2
    FAILED=1
  else
    echo "  ok (caught): $name"
  fi
  restore
  mkdir -p "$BACKUP_DIR"
  for f in "${TARGETS[@]}"; do cp "$f" "$BACKUP_DIR/$(basename "$f")"; done
}

while read -r file name; do
  [ -n "$name" ] || continue
  run_mutant "$file" "$name"
done < <(python3 tools/mutation/mutate.py --list)

restore
if [ "$FAILED" -ne 0 ]; then
  echo "MUTATION CONTROL FAILED" >&2
  exit 1
fi
echo "all mutants caught"
