#!/usr/bin/env bash
set -euo pipefail

PROOF_DIR="$(cd -- "$(dirname -- "$0")" && pwd)"
ROOT_DIR="$(cd -- "$PROOF_DIR/.." && pwd)"
cd "$ROOT_DIR"

CHARON="${WEBFOLD_CHARON:-charon}"
AENEAS="${WEBFOLD_AENEAS:-aeneas}"
source "$PROOF_DIR/lean-header.sh"
MODE="${1:-write}"
if [[ "$MODE" != write && "$MODE" != --check ]]; then
    echo "usage: proof/regen.sh [--check]" >&2
    exit 2
fi

TMP="$(mktemp -d)"
trap 'rm -rf -- "$TMP"' EXIT
if [[ -n "${WEBFOLD_SCAN_MODEL_OUT:-}" ]]; then
    SCAN_MODEL_OUT="$WEBFOLD_SCAN_MODEL_OUT"
elif [[ "$MODE" == write ]]; then
    SCAN_MODEL_OUT="$PROOF_DIR/ScanMath.lean"
else
    # Pure check callers do not leave an untracked generated module behind.
    SCAN_MODEL_OUT="$TMP/ScanMath.lean"
fi

echo "== extracting constructive Webfold kernel =="
"$CHARON" rustc --sysroot default --preset aeneas \
    --dest-file "$TMP/webfold_math.llbc" \
    --start-from crate::template_freq_add --start-from crate::is_chrome \
    --start-from crate::keep_content --start-from crate::is_drop_tag \
    --start-from crate::to_lowercase_ascii --start-from crate::is_safe_public_ipv4 \
    --start-from crate::mix2_guard_active --start-from crate::retry_step \
    --start-from crate::must_escalate --start-from crate::aria_hidden_suppressed \
    --start-from crate::serp_rank_step --start-from crate::serp_classify \
    --start-from crate::serp_dedup_keep \
    --start-from crate::cache_entry_stale --start-from crate::cache_expires_at \
    --start-from crate::cache_sat_sub --start-from crate::cache_max_u64 \
    --start-from crate::cache_clamp_add --start-from crate::cache_apparent_age \
    --start-from crate::webmcp_coerce_bool --start-from crate::webmcp_values_unique \
    --start-from crate::robots_verdict --start-from crate::robots_entry_reusable \
    --start-from crate::proxy_transfer_outcome --start-from crate::robots_permits \
    --start-from crate::is_leap_year --start-from crate::days_in_month --start-from crate::days_before_month --start-from crate::days_before_year --start-from crate::days_from_civil --start-from crate::http_date_ms --start-from crate::rfc850_year \
    --start-from crate::cookie_layout --start-from crate::cookie_route \
    --start-from crate::cookie_pkcs7_body_len --start-from crate::cookie_digest_strip \
    --start-from crate::webmcp_control_eligible --start-from crate::webmcp_required_applies --start-from crate::webmcp_entry_accept \
    --start-from crate::webmcp_choice_accept --start-from crate::webmcp_value_missing --start-from crate::webmcp_required_met --start-from crate::webmcp_submit_allowed \
    --start-from crate::pdf_range_ok --start-from crate::pdf_range_step \
    --start-from crate::pdf_select_outcome --start-from crate::pdf_scale_ok \
    --start-from crate::pdf_orient --start-from crate::pdf_content_extent \
    --start-from crate::pdf_points \
    --start-from crate::flex_clamp --start-from crate::flex_auto_min --start-from crate::flex_inflexible --start-from crate::flex_free \
    --start-from crate::flex_limit_free --start-from crate::flex_raw_weight --start-from crate::flex_reduce --start-from crate::flex_share \
    --start-from crate::flex_target --start-from crate::flex_freeze --start-from crate::flex_px \
    --start-from crate::grid_len \
    --start-from crate::grid_track_init \
    --start-from crate::grid_track_contribute \
    --start-from crate::grid_track_limit \
    --start-from crate::grid_fr_leftover \
    --start-from crate::grid_fr_total \
    --start-from crate::grid_fr_violates \
    --start-from crate::grid_fr_size \
    --start-from crate::grid_ratio_le \
    --start-from crate::grid_fr_apply \
    --start-from crate::grid_next_start \
    --start-from crate::grid_span_size \
    --start-from crate::grid_auto_repeat \
    --start-from crate::grid_line \
    --start-from crate::grid_axis_place \
    --start-from crate::grid_axis_deficit \
    --start-from crate::grid_meet \
    --start-from crate::grid_fits \
    --start-from crate::grid_row_from \
    --start-from crate::grid_locked_start \
    --start-from crate::grid_max \
    --start-from crate::grid_self_mode \
    --start-from crate::grid_stretches \
    --start-from crate::grid_align_offset \
    --start-from crate::bidi_level_max \
    --start-from crate::bidi_level_min \
    --start-from crate::bidi_lowest_odd \
    --start-from crate::bidi_pass_runs \
    --start-from crate::bidi_in_pass \
    --start-from crate::bidi_is_rtl \
    --start-from crate::ws_wraps \
    --start-from crate::ws_collapses \
    --start-from crate::ws_end_spaces_hang \
    --start-from crate::css_doc_white_space \
    --start-from crate::soft_wrap \
    --start-from crate::line_seg_step \
    --start-from crate::line_break_before \
    --start-from crate::line_advance \
    --start-from crate::binding_add_decision \
    --start-from crate::binding_call_route \
    --start-from crate::binding_arg_form \
    --start-from crate::cdp_nav_event_delivered \
    --start-from crate::cdp_lifecycle_replayed \
    --start-from crate::cdp_target_start_paused \
    --start-from crate::cdp_debugger_release \
    --start-from crate::cdp_focus_effective \
    --start-from crate::cdp_focus_change \
    --start-from crate::cdp_download_params \
    --start-from crate::cdp_download_route \
    --start-from crate::cdp_is_download \
    --start-from crate::cdp_download_name_byte \
    --start-from crate::cdp_download_name_fallback \
    --start-from crate::cdp_download_progress \
    --start-from crate::cdp_cache_read_allowed \
    --start-from crate::cdp_cache_write_allowed \
    --start-from crate::cdp_cache_request_headers \
    --start-from crate::cdp_perf_counter_step \
    --start-from crate::cdp_stream_enable_replays \
    --start-from crate::cdp_stream_evicts \
    --start-from crate::cdp_log_entry \
    --start-from crate::cdp_mixed_content \
    --start-from crate::cdp_cookie_verdict \
    --start-from crate::font_lookup_type \
    --start-from crate::font_glyph_skipped \
    --start-from crate::font_lig_step \
    --start-from crate::font_feature_on \
    --start-from crate::font_scale \
    --start-from crate::font_mark_base_candidate \
    --start-from crate::font_mark_attach \
    --start-from crate::font_spacing_after \
    --start-from crate::float_meets \
    --start-from crate::float_on_side \
    --start-from crate::float_edge \
    --start-from crate::float_side_base \
    --start-from crate::float_fits \
    --start-from crate::float_band_ok \
    --start-from crate::float_lower \
    --start-from crate::float_clears \
    --start-from crate::float_clear_step \
    --start-from crate::float_max \
    --start-from crate::float_start \
    --start-from crate::float_avail \
    --start-from crate::float_x \
    --start-from crate::float_line_top \
    --start-from crate::float_shrink_fit \
    --start-from crate::float_bfc_root \
    --start-from crate::float_auto_height \
    --start-from crate::float_effective \
    --start-from crate::float_clear_effective \
    -- --crate-type lib --crate-name webfold_math "$PROOF_DIR/extract_algebra.rs"
"$AENEAS" -backend lean -dest "$TMP" -warnings-as-errors -no-progress-bar \
    "$TMP/webfold_math.llbc"

lean_module_header "$TMP/WebfoldMath.lean"
python3 - "$TMP/WebfoldMath.lean" <<'PY'
import pathlib
import re
import sys

path = pathlib.Path(sys.argv[1])
raw = path.read_text()
assert raw.count('public import Aeneas') == 1
assert raw.count('open Aeneas Aeneas.Std Result ControlFlow Error') == 1
body = raw.split('namespace webfold_math\n', 1)[1]
expected = set('font_lookup_type font_glyph_skipped font_lig_step font_feature_on font_scale font_mark_base_candidate font_mark_attach font_spacing_after template_freq_add is_chrome keep_content is_drop_tag to_lowercase_ascii is_safe_public_ipv4 mix2_guard_active retry_step must_escalate aria_hidden_suppressed serp_rank_step serp_classify serp_dedup_keep cache_entry_stale cache_expires_at cache_sat_sub cache_max_u64 cache_clamp_add cache_apparent_age webmcp_coerce_bool webmcp_values_unique robots_verdict robots_entry_reusable proxy_transfer_outcome robots_permits is_leap_year days_in_month days_before_month days_before_year days_from_civil http_date_ms rfc850_year webmcp_control_eligible webmcp_required_applies webmcp_entry_accept webmcp_choice_accept webmcp_value_missing webmcp_required_met webmcp_submit_allowed cookie_layout cookie_route cookie_pkcs7_body_len cookie_digest_strip pdf_range_ok pdf_range_step pdf_select_outcome pdf_scale_ok pdf_orient pdf_content_extent pdf_points flex_clamp flex_auto_min flex_inflexible flex_free flex_limit_free flex_raw_weight flex_reduce flex_share flex_target flex_freeze flex_px grid_len grid_track_init grid_track_contribute grid_track_limit grid_fr_leftover grid_fr_total grid_fr_violates grid_fr_size grid_ratio_le grid_fr_apply grid_next_start grid_span_size grid_auto_repeat grid_line grid_axis_place grid_axis_deficit grid_meet grid_fits grid_row_from grid_locked_start grid_max grid_self_mode grid_stretches grid_align_offset bidi_level_max bidi_level_min bidi_lowest_odd bidi_pass_runs bidi_in_pass bidi_is_rtl ws_wraps ws_collapses ws_end_spaces_hang css_doc_white_space soft_wrap line_seg_step line_break_before line_advance binding_add_decision binding_call_route binding_arg_form cdp_nav_event_delivered cdp_lifecycle_replayed cdp_target_start_paused cdp_debugger_release cdp_focus_effective cdp_focus_change cdp_download_params cdp_download_route cdp_is_download cdp_download_name_byte cdp_download_name_fallback cdp_download_progress cdp_cache_read_allowed cdp_cache_write_allowed cdp_cache_request_headers cdp_perf_counter_step cdp_stream_enable_replays cdp_stream_evicts cdp_log_entry cdp_mixed_content cdp_cookie_verdict float_meets float_on_side float_edge float_side_base float_fits float_band_ok float_lower float_clears float_clear_step float_max float_start float_avail float_x float_line_top float_shrink_fit float_bfc_root float_auto_height float_effective float_clear_effective'.split())
assert set(re.findall(r'^def (\w+)', body, re.M)) == expected, 'Kernel surface changed; review required'
assert not re.search(r'\b(sorry|axiom|opaque|unsafe|partial_fixpoint|noncomputable)\b|Result\.div', body), 'Unsupported extraction'
adapted = raw.replace('public import Aeneas', 'public import Constructive').replace(
    'open Aeneas Aeneas.Std Result ControlFlow Error', 'open WebfoldModel WebfoldModel.Std Result Error')
adapted = '\n'.join(line for line in adapted.split('\n') if not line.startswith('set_option linter.'))
assert adapted.split('namespace webfold_math\n', 1)[1] == body
path.write_text(adapted)
PY

if [[ "$MODE" == --check ]]; then
    diff -u "$PROOF_DIR/WebfoldMath.lean" "$TMP/WebfoldMath.lean"
    echo "PASS: fresh Charon/Aeneas extraction matches the constructive model."
else
    cp "$TMP/WebfoldMath.lean" "$PROOF_DIR/WebfoldMath.lean"
fi

# ScanProofs intentionally uses Aeneas's result carrier. Emit the generated
# model next to ScanProofs.lean so the following Lake build checks it directly.
echo "== extracting scanner kernel =="
"$CHARON" rustc --sysroot default --preset aeneas \
    --dest-file "$TMP/scan_algebra.llbc" \
    --start-from crate::odd_mult_is_odd --start-from crate::addr_step \
    --start-from crate::blocklist_emit --start-from crate::rate_ok \
    --start-from crate::syn_cookie --start-from crate::syn_verify \
    --start-from crate::dedup_key --start-from crate::dedup_ip \
    --start-from crate::dedup_port --start-from crate::dedup_proto \
    --start-from crate::fp_match --start-from crate::fp_unmatched \
    --start-from crate::host_count --start-from crate::cidr_addr \
    --start-from crate::cidr_host --start-from crate::shard_of \
    --start-from crate::shard_owns --start-from crate::probe_index \
    --start-from crate::probe_ip --start-from crate::probe_port \
    --start-from crate::classify_tcp --start-from crate::should_retry \
    --start-from crate::retries_left --start-from crate::backoff_ms \
    -- --crate-type lib --crate-name scan_algebra "$PROOF_DIR/scan_algebra.rs"
"$AENEAS" -backend lean -dest "$TMP" -warnings-as-errors -no-progress-bar \
    "$TMP/scan_algebra.llbc"
test -s "$TMP/ScanAlgebra.lean"
lean_module_header "$TMP/ScanAlgebra.lean"
if [[ "$MODE" == --check ]]; then
    diff -u "$PROOF_DIR/ScanMath.lean" "$TMP/ScanAlgebra.lean"
fi
cp "$TMP/ScanAlgebra.lean" "$SCAN_MODEL_OUT"
echo "PASS: generated ScanMath.lean for the subsequent Lake proof build."
