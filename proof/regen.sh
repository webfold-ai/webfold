#!/bin/sh
set -eu

PROOF_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
CHARON="/home/socol/Workspace/aeneas/charon/bin/charon"
AENEAS="/home/socol/Workspace/aeneas/bin/aeneas"

CRATE=webfold_math
LLBC="$PROOF_DIR/$CRATE.llbc"

echo "== running charon =="
"$CHARON" rustc \
    --sysroot default \
    --preset aeneas \
    --dest-file "$LLBC" \
    --start-from crate::template_freq_add \
    --start-from crate::is_chrome \
    --start-from crate::keep_content \
    --start-from crate::is_drop_tag \
    --start-from crate::to_lowercase_ascii \
    --start-from crate::is_safe_public_ipv4 \
    --start-from crate::mix2_guard_active \
    --start-from crate::retry_step \
    --start-from crate::must_escalate \
    -- \
    --crate-type lib \
    --crate-name "$CRATE" \
    "$PROOF_DIR/extract_algebra.rs"

echo "== running aeneas =="
"$AENEAS" -backend lean -dest "$PROOF_DIR" -warnings-as-errors -no-progress-bar "$LLBC"
rm -f "$LLBC"

echo "extraction complete"
