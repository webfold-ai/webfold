#!/bin/sh
# Regenerate the Charon+Aeneas-extracted Lean math files from
# proof/extract_tokenizer.rs (M2.2) and proof/extract_layout.rs (M2.4).
# Mirrors webfold's own proof/regen.sh pattern exactly, pointed at this
# environment's charon/aeneas build (charon and aeneas are built from source
# under /home/ctown/Workspace/aeneas -- see AGENTS.md Pillar 3).
set -eu

PROOF_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
CHARON="/home/ctown/Workspace/aeneas/charon/bin/charon"
AENEAS="/home/ctown/Workspace/aeneas/bin/aeneas"

regen_one() {
    crate="$1"
    src="$2"
    shift 2
    llbc="$PROOF_DIR/$crate.llbc"

    echo "== running charon on $src ($crate) =="
    "$CHARON" rustc \
        --sysroot default \
        --preset aeneas \
        --dest-file "$llbc" \
        "$@" \
        -- \
        --crate-type lib \
        --crate-name "$crate" \
        "$PROOF_DIR/$src"

    echo "== running aeneas on $crate =="
    "$AENEAS" -backend lean -dest "$PROOF_DIR" -warnings-as-errors -no-progress-bar "$llbc"
    rm -f "$llbc"
}

regen_one webfold_view_tokenizer_math extract_tokenizer.rs \
    --start-from crate::push_allowed \
    --start-from crate::depth_after_push \
    --start-from crate::depth_after_pop

regen_one webfold_view_layout_math extract_layout.rs \
    --start-from crate::combine_width \
    --start-from crate::combine_height

echo "extraction complete"
