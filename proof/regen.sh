#!/bin/sh
set -eu

PROOF_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
CHARON="${AENEAS_HOME:-/home/ctown/Workspace/aeneas}/charon/bin/charon"
AENEAS="${AENEAS_HOME:-/home/ctown/Workspace/aeneas}/bin/aeneas"

# ── webfold math kernel ──────────────────────────────────────────────────
CRATE=webfold_math
LLBC="$PROOF_DIR/$CRATE.llbc"

echo "== running charon (webfold math) =="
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
    -- \
    --crate-type lib \
    --crate-name "$CRATE" \
    "$PROOF_DIR/extract_algebra.rs"

echo "== running aeneas (webfold math) =="
"$AENEAS" -backend lean -dest "$PROOF_DIR" -warnings-as-errors -no-progress-bar "$LLBC"
rm -f "$LLBC"

# ── scan kernel ──────────────────────────────────────────────────────────
SCAN_CRATE=scan_algebra
SCAN_LLBC="$PROOF_DIR/$SCAN_CRATE.llbc"
echo "== running charon (scan kernel) =="
"$CHARON" rustc \
    --sysroot default \
    --preset aeneas \
    --dest-file "$SCAN_LLBC" \
    --start-from crate::odd_mult_is_odd \
    --start-from crate::addr_step \
    --start-from crate::blocklist_emit \
    --start-from crate::rate_ok \
    --start-from crate::syn_cookie \
    --start-from crate::syn_verify \
    --start-from crate::dedup_key \
    --start-from crate::dedup_ip \
    --start-from crate::dedup_port \
    --start-from crate::dedup_proto \
    --start-from crate::fp_match \
    --start-from crate::fp_unmatched \
    --start-from crate::host_count \
    --start-from crate::cidr_addr \
    --start-from crate::cidr_host \
    --start-from crate::shard_of \
    --start-from crate::shard_owns \
    --start-from crate::probe_index \
    --start-from crate::probe_ip \
    --start-from crate::probe_port \
    --start-from crate::classify_tcp \
    --start-from crate::should_retry \
    --start-from crate::retries_left \
    --start-from crate::backoff_ms \
    -- \
    --crate-type lib \
    --crate-name "$SCAN_CRATE" \
    "$PROOF_DIR/scan_algebra.rs"

echo "== running aeneas (scan kernel) =="
"$AENEAS" -backend lean -dest "$PROOF_DIR" -warnings-as-errors -no-progress-bar "$SCAN_LLBC"
rm -f "$SCAN_LLBC"

# ── caretakers HMAC + replay guard ───────────────────────────────────────
# caretakers is a webfold-level concern: caretakerd and
# caretaker-incumbent-watch are the daemons the caretakers plane runs.
# The full caretakerd code is too heavy for aeneas (axum/tokio/chrono/serde),
# so we maintain an aeneas-friendly mirror at
#   $PROJECTS/caretakerd/src/lean/aeneas_target.rs
# and translate just that. Hand-written theorems on top live in
# CaretakerProofs.lean (anchored on the aeneas output).
CARETAKER_TARGET="/home/ctown/projects/caretakerd/src/lean/aeneas_target.rs"
CARETAKER_LLBC="$PROOF_DIR/caretakers_hmac.llbc"

if [ ! -f "$CARETAKER_TARGET" ]; then
    echo "regen.sh: caretakers aeneas_target.rs not found at $CARETAKER_TARGET" >&2
    echo "           skipping caretakers translation (file intentionally absent)" >&2
else
    echo "== running charon (caretakers HMAC) =="
    CARGO_NET_OFFLINE=true "$CHARON" rustc \
        --precise-drops \
        --preset aeneas \
        --format json \
        --dest-file "$CARETAKER_LLBC" \
        -- "$CARETAKER_TARGET"

    echo "== running aeneas (caretakers HMAC) =="
    TMP_DIR=$(mktemp -d)
    "$AENEAS" -backend lean -dest "$TMP_DIR" -warnings-as-errors -no-progress-bar "$CARETAKER_LLBC"
    # aeneas names the file based on the Rust crate. The `aeneas_target`
    # crate produces either `AeneasTarget.lean` or `CaretakersHmac.lean`
    # depending on aeneas's internal naming heuristics. We accept either
    # and rename to the canonical `CaretakersHMAC.lean` for the lakefile.
    for f in "$TMP_DIR"/*.lean; do
        if [ -f "$f" ]; then
            cp "$f" "$PROOF_DIR/CaretakersHMAC.lean"
            break
        fi
    done
    rm -f "$CARETAKER_LLBC"
    rm -rf "$TMP_DIR"
fi

echo "extraction complete"
