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
    -- \
    --crate-type lib \
    --crate-name "$CRATE" \
    "$PROOF_DIR/extract_algebra.rs"

echo "== running aeneas =="
"$AENEAS" -backend lean -dest "$PROOF_DIR" -warnings-as-errors -no-progress-bar "$LLBC"
rm -f "$LLBC"

echo "== running charon (scan kernel) =="
SCAN_CRATE=scan_algebra
SCAN_LLBC="$PROOF_DIR/$SCAN_CRATE.llbc"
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

echo "extraction complete"
