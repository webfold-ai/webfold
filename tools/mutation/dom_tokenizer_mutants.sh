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

# Put the sources back and remove the backup directory.
#
# The directory is emptied with `find … -delete` and then `rmdir`, never with a recursive force
# delete: a `-rf` in a script that runs unattended over the source tree is exactly the kind of
# thing that should not be typed, let alone committed.
restore() {
  [ -d "$BACKUP_DIR" ] || return 0
  for f in "${TARGETS[@]}"; do
    [ -f "$BACKUP_DIR/$(basename "$f")" ] && mv -f "$BACKUP_DIR/$(basename "$f")" "$f" && touch "$f"
  done
  find "$BACKUP_DIR" -mindepth 1 -delete && rmdir "$BACKUP_DIR"
  return 0
}
trap restore EXIT

# `--features native`: this branch carries the agent slice (src/agent), and the binary target is
# built as part of `cargo test`, so without the feature the whole command fails to compile and
# every mutant would "fail" for the wrong reason.
run_suite() { cargo test -q --features native --test dom_tokenizer >/dev/null 2>&1; }

echo "mutation controls for the HTML tokenizer"

if ! run_suite; then
  echo "  baseline suite is RED — fix the tokenizer before trusting any mutant" >&2
  exit 1
fi
echo "  baseline: green"

mkdir -p "$BACKUP_DIR"
for f in "${TARGETS[@]}"; do
  cp "$f" "$BACKUP_DIR/$(basename "$f")"
  # Fingerprint what the run STARTED with. The end-of-run check compares against this rather
  # than against git: the working tree may legitimately differ from HEAD, and a control that
  # fails on that is a control nobody keeps running.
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
  for f in "${TARGETS[@]}"; do
    cp "$f" "$BACKUP_DIR/$(basename "$f")"
    sha256sum "$f" | cut -d' ' -f1 > "$BACKUP_DIR/$(basename "$f").sha"
  done
}

while read -r file name; do
  [ -n "$name" ] || continue
  run_mutant "$file" "$name"
done < <(python3 tools/mutation/mutate.py --list)

# ── the check that should have been here from the start ────────────────────────
# A mutation harness that finishes with a mutant still applied has not merely reported a false
# result: it has left the repository broken. This is not hypothetical — `is_non_rendered()` was
# left as the `non_rendered_list_empty` mutant (`{ let _ = tag; false }`) and committed, because
# the run printed "all mutants caught", the suite was not re-run afterwards, and cargo was
# entitled to reuse the mutant's build because a restored-by-`mv` source keeps an older mtime.
#
# So after restoring: every source must be byte-identical to its state at the start of this run,
# and the suite must be green again.
for f in "${TARGETS[@]}"; do
  want="$(cat "$BACKUP_DIR/$(basename "$f").sha" 2>/dev/null)"
  have="$(sha256sum "$f" | cut -d' ' -f1)"
  if [ "$want" != "$have" ]; then
    echo "FAILED: $f differs from its state at the start of this run — a mutant was left applied" >&2
    exit 1
  fi
done

if ! run_suite; then
  echo "FAILED: the suite is not green after restoring the sources" >&2
  exit 1
fi

restore
if [ -d "$BACKUP_DIR" ]; then
  echo "FAILED: $BACKUP_DIR still exists; the restore did not complete" >&2
  exit 1
fi

if [ "$FAILED" -ne 0 ]; then
  echo "MUTATION CONTROL FAILED" >&2
  exit 1
fi
echo "all mutants caught; sources verified identical to their state at the start of this run"
