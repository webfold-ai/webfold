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
for f in "${TARGETS[@]}"; do
  cp "$f" "$BACKUP_DIR/$(basename "$f")"
  # Fingerprint what the script STARTED with. The end-of-run check compares against this, not
  # against git: the working tree may legitimately differ from HEAD (an uncommitted fix, another
  # slice's work in progress), and a control that fails on that is a control nobody will keep.
  sha256sum "$f" | cut -d' ' -f1 > "$BACKUP_DIR/$(basename "$f").sha"
done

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

# ── the check that should have been here from the start ─────────────────────────
# A mutation harness that ends with a mutant still applied has not merely reported a false
# result: it has left the repository broken, and the next `cargo test` may not even rebuild —
# a restored-by-`mv` source keeps an older mtime than the mutant build, so cargo is entitled to
# reuse that binary. This exact trap committed `is_non_rendered() { false }` (the
# `non_rendered_list_empty` mutant) to the tree: the suite was "18/18 caught", the next commit
# went in, and the damage only surfaced when the suite was run again afterwards.
#
# So: after restoring, require (a) the suite green, (b) no source file differing from what the
# script started with, and (c) the backup directory gone. Any of these failing is a hard error.
if ! run_suite; then
  echo "FAILED: the suite is not green after restoring the sources" >&2
  exit 1
fi
for f in "${TARGETS[@]}"; do
  want="$(cat "$BACKUP_DIR/$(basename "$f").sha" 2>/dev/null)"
  have="$(sha256sum "$f" | cut -d' ' -f1)"
  if [ "$want" != "$have" ]; then
    echo "FAILED: $f differs from its state at the start of this run — a mutant was left applied" >&2
    diff -u "$BACKUP_DIR/$(basename "$f")" "$f" | head -30 >&2
    exit 1
  fi
done
if [ -d "$BACKUP_DIR" ]; then
  echo "FAILED: $BACKUP_DIR still exists; the restore did not complete" >&2
  exit 1
fi

if [ "$FAILED" -ne 0 ]; then
  echo "MUTATION CONTROL FAILED" >&2
  exit 1
fi
echo "all mutants caught, sources restored and verified"
