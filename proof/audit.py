#!/usr/bin/env python3
"""Audit source declarations using Lean metadata, including private lemmas and instances.

Lean's generated constructor convenience lemmas (e.g. injEq) are not roots;
any dependency on them is still traversed by Lean.collectAxioms. There is no
axiom allowlist. Compilation, missing roots and timeout all fail closed.
"""
import pathlib
import subprocess
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent
KERNELS = set('template_freq_add is_chrome keep_content is_drop_tag to_lowercase_ascii is_safe_public_ipv4 mix2_guard_active retry_step must_escalate aria_hidden_suppressed serp_rank_step serp_classify serp_dedup_keep cache_entry_stale cache_expires_at cache_sat_sub cache_max_u64 cache_clamp_add cache_apparent_age webmcp_coerce_bool webmcp_values_unique robots_verdict robots_entry_reusable proxy_transfer_outcome robots_permits is_leap_year days_in_month days_before_month days_before_year days_from_civil http_date_ms rfc850_year webmcp_control_eligible webmcp_required_applies webmcp_entry_accept webmcp_choice_accept webmcp_value_missing webmcp_required_met webmcp_submit_allowed'.split())
CONTRACTS = set('cache_entry_stale_iff cache_no_fresh_past_expiry cache_fresh_iff_before_expiry cache_forced_stale cache_missing_expiry_stale cache_max_age_overrides_expires cache_max_age_zero_expires_now cache_max_age_zero_stale_later webmcp_coerce_total webmcp_bool_agrees_json webmcp_bool_text_tokens webmcp_bool_number_tokens webmcp_coerce_rejects_non_scalar distinctCount_le distinctCount_eq_length_iff webmcp_values_accepts_iff_nodup template_freq_add_comm template_freq_add_zero template_freq_add_zero_left template_freq_add_assoc_no_overflow chrome_content_orthogonal ssrf_loopback_blocked ssrf_cloud_metadata_blocked ssrf_rfc1918_10_blocked ssrf_rfc1918_192_blocked content_tag_not_dropped mix2_guard_rejects_identical mix2_guard_accepts_distinct retry_step_zero escalate_when_blocked escalate_when_thin no_escalate_when_clean_and_dense frequency_rollover checked_byte_add_overflow checked_byte_sub_underflow retry_one ascii_lowercase_total aria_policy_result_total aria_policy_default_matches_explicit_or_aria aria_policy_explicit_hidden_always_suppressed aria_policy_include_returns_explicit_hidden aria_policy_nonvacuous serp_rank_step_ad_preserves_organic serp_rank_step_organic_preserves_ad serp_classify_requires_empty_roots_for_challenge serp_classify_captcha_precedes_blocked serp_classify_total serp_dedup_keep_iff_not_seen to_lowercase_ascii_idempotent'.split())

MOLI_SPEC = set('robots_server_error_disallows robots_unreachable_disallows robots_allow_all_only_from_4xx robots_rules_only_from_2xx robots_never_reused_past_ttl robots_backwards_clock_not_reused RobotsGate.robots_location_fields RobotsGate.robots_location_origin_only RobotsGate.robots_location_same_origin RobotsGate.transfer_incomplete_disallows RobotsGate.transfer_no_status_disallows RobotsGate.transfer_proxy_auth_disallows RobotsGate.transfer_server_error_disallows RobotsGate.transfer_complete_response RobotsGate.transfer_rules_only_from_complete_2xx RobotsGate.transfer_allow_all_only_from_complete_4xx RobotsGate.robots_permits_disallow_all RobotsGate.robots_permits_cases RobotsGate.entryFor_spec RobotsGate.entryFor_other_route RobotsGate.robots_governing_observed_on_route RobotsGate.governing_route_local RobotsGate.robots_gate_route_local RobotsGate.robots_gate_silent_route_blocks RobotsGate.robots_verdict_4xx RobotsGate.robots_proxy_not_blocked_by_direct_failure RobotsGate.robots_direct_success_never_opens_proxy leap_year_rule monthLength_le_31 monthLength_pos http_date_rejects_bad_month http_date_rejects_bad_day http_date_rejects_bad_time http_date_rejects_pre_epoch http_date_feb29_needs_leap_year http_date_some_iff http_date_examples days_epoch days_next_day days_next_month daysBeforeMonth_dec daysBeforeYear_succ days_next_year daysBeforeYear_mono civil_year_unique rfc850_year_digits rfc850_year_not_far_future rfc850_year_within_century rfc850_year_most_recent rfc850_year_unique rfc850_year_examples rfc850_resolve_window rfc850_resolve_rejects_bad_digits rfc850_resolve_rejects_wrong_year expiry_within_lifetime expiry_old_response_stale expiry_max_age_overrides_expires expiry_invalid_expires_expired expiry_expires_counts_age stale_without_lifetime stale_when_forced Arith.div_add_mod Arith.sub_add_cancel Arith.add_sub_cancel Arith.sub_eq_zero_of_le Arith.succ_sub Arith.sub_le_of_le_add WebMCP.band_left WebMCP.band_right WebMCP.band_intro WebMCP.bnot_true WebMCP.allOf_mem WebMCP.allOf_intro WebMCP.memB_iff WebMCP.nodupB_nodup WebMCP.isEmpty_false WebMCP.hits_le WebMCP.hits_eq_length_iff WebMCP.distinctCount_le WebMCP.distinctCount_eq_length_iff WebMCP.ControlKind.ofCode_code WebMCP.choice_single_fields WebMCP.choice_multi_fields WebMCP.argOk_choice_fields WebMCP.missing_fields WebMCP.entry_fields WebMCP.lookupParam_some WebMCP.lookupArg_mem WebMCP.webmcp_accepted_names_known WebMCP.webmcp_unknown_rejected WebMCP.webmcp_accepted_required_present WebMCP.webmcp_select_offered WebMCP.webmcp_radio_offered WebMCP.webmcp_multiselect_offered_nodup WebMCP.webmcp_checkboxes_offered_nodup WebMCP.webmcp_required_flag_checked WebMCP.webmcp_required_text_nonempty WebMCP.webmcp_required_select_not_placeholder WebMCP.webmcp_required_radio_checked WebMCP.webmcp_required_multiselect_nonempty WebMCP.unmet_zero_cover WebMCP.webmcp_required_checkboxes_cover WebMCP.webmcp_offered_enabled WebMCP.webmcp_eligible_enabled WebMCP.webmcp_readonly_inert WebMCP.webmcp_required_inapplicable WebMCP.webmcp_plan_examples WebMCP.countTrue_zero_iff WebMCP.submit_fields WebMCP.webmcp_submit_blocked_by_missing CookieImport.length_append CookieImport.length_replicate CookieImport.take_append CookieImport.drop_append CookieImport.add_right_cancel CookieImport.isNil_false CookieImport.lastOf_append CookieImport.lastOf_replicate CookieImport.lastOf_padded CookieImport.trailRun_le CookieImport.trailRun_cons CookieImport.trailRun_append CookieImport.trailRun_replicate CookieImport.drop_trailRun CookieImport.pkcs7_unique CookieImport.pkcs7Unpad_sound CookieImport.pkcs7Unpad_complete CookieImport.pkcs7Unpad_iff CookieImport.pkcs7_examples CookieImport.pkcs7_fields_rejects_zero CookieImport.pkcs7_fields_rejects_over_16 CookieImport.pkcs7_fields_rejects_partial_block CookieImport.pkcs7_fields_rejects_empty CookieImport.pkcs7_fields_rejects_long_pad CookieImport.pkcs7_fields_rejects_short_run CookieImport.pkcs7_fields_strip CookieImport.pkcs7_rejects_zero_pad CookieImport.pkcs7_rejects_pad_over_16 CookieImport.pkcs7_strips_at_most_a_block CookieImport.cbcOpen_padded CookieImport.Layout.ofCode_code CookieImport.layout_fields CookieImport.layout_plain_iff CookieImport.layout_tags CookieImport.layout_tagged CookieImport.layout_short_unknown CookieImport.Material.ofCode_code CookieImport.route_unknown_rejected CookieImport.route_value_column_iff CookieImport.route_both_columns_rejected CookieImport.route_no_key_rejected CookieImport.route_key_tags CookieImport.route_v11_never_gcm CookieImport.route_v20_gcm_or_rejected CookieImport.stripPrefix_some CookieImport.stripPrefix_append CookieImport.host_value_fields CookieImport.host_value_below_24 CookieImport.host_value_unknown_version CookieImport.host_value_exact CookieImport.host_value_mismatch CookieImport.host_value_examples CookieImport.digest_fields_cases CookieImport.digest_fields_bounded CookieImport.rowValue_route CookieImport.row_encrypted CookieImport.row_plain CookieImport.row_both_columns_rejected CookieImport.row_unknown_version_rejected CookieImport.row_below_24_untouched CookieImport.row_from_24_strips_digest'.split())
MOLI_CONTRACTS = set('robots_verdict_refines robots_kernel_unreachable_disallows robots_kernel_server_error_disallows robots_entry_reusable_refines proxy_transfer_outcome_refines proxy_transfer_decodes robots_kernel_transfer_never_invents_rules robots_kernel_incomplete_transfer_disallows robots_kernel_proxy_407_disallows robots_kernel_transfer_server_error_disallows robots_permits_refines robots_kernel_gate_refines robots_kernel_disallow_blocks robots_kernel_server_error_blocks robots_kernel_unreachable_blocks robots_kernel_never_reused_past_ttl is_leap_year_refines days_in_month_refines days_before_month_refines days_before_year_refines days_from_civil_refines http_date_ms_refines httpDateMs_fits_u64 http_date_kernel_rejects_bad_month http_date_kernel_rejects_bad_day http_date_kernel_rejects_bad_time http_date_kernel_rejects_pre_epoch http_date_kernel_feb29_needs_leap_year http_date_kernel_rfc9110_example rfc850_year_refines rfc850_kernel_never_far_future rfc850_kernel_most_recent rfc850_kernel_digits rfc850_kernel_rejects_wrong_year cache_expires_at_refines cache_kernel_expires_counts_age cache_sat_sub_refines cache_max_u64_refines cache_clamp_add_refines cache_apparent_age_refines cache_expires_at_max_age webmcp_control_eligible_refines webmcp_required_applies_refines webmcp_entry_accept_refines webmcp_choice_accept_refines webmcp_value_missing_refines webmcp_required_met_refines webmcp_submit_allowed_refines webmcp_kernel_unknown_rejected webmcp_kernel_unoffered_rejected webmcp_kernel_duplicate_rejected webmcp_kernel_required_flag_unchecked_rejected webmcp_kernel_required_absent_rejected webmcp_kernel_checkbox_unmet_rejected webmcp_kernel_placeholder_missing webmcp_kernel_disabled_ineligible webmcp_kernel_required_inapplicable webmcp_kernel_readonly_inert webmcp_kernel_submit_blocked webmcp_choice_kernel_single webmcp_choice_kernel_single_arg webmcp_choice_kernel_multi'.split())

FLOW_CONTRACTS = set('eval_total run_stabilizes run_fixed_of_stuck length_store preserves_seq bounded_defineProp bounded_challengeStep bounded_domMut bounded_textWrite eval_bounded run_bounded ObsEq.refl ObsEq.symm ObsEq.trans proj_seq textResp_seq textResp_of_frame frame_eval frame_ops textResp_map_state obs_map'.split())


def main():
    subprocess.run(['lake', 'build'], cwd=ROOT, check=True, timeout=180)
    required = {'webfold_math.' + n for n in KERNELS} | {'WebfoldProofs.' + n for n in CONTRACTS} | {'WebExtraction.' + n for n in FLOW_CONTRACTS} | {'MoliSpec.' + n for n in MOLI_SPEC} | {'MoliProofs.' + n for n in MOLI_CONTRACTS}
    declarations = ', '.join('`' + name for name in sorted(required))
    program = '''import WebfoldProofs
import MoliProofs
open Lean Elab Command
run_cmd do
  let env ← getEnv
  let modules := #[`Constructive, `WebfoldMath, `WebfoldProofs, `WebExtractionFlow, `MoliSpec, `MoliProofs]
  let required := #[ROOT_NAMES]
  let mut names : Array Name := #[]
  for (actual, _) in env.constants.toList do
    if let some idx := env.getModuleIdxFor? actual then
      if modules.contains env.header.moduleNames[idx.toNat]! then
        -- Lean records declaration ranges for authored declarations, instances,
        -- constructors and projections. Compiler-only auxiliaries without a
        -- source range are reached transitively if an audited root uses them.
        if (← findDeclarationRangesCore? actual).isSome then
          names := names.push actual
  unless names.size > 0 do throwError "No source declarations discovered"
  for name in required do
    let candidates := names.filter fun actual =>
      actual == name || privateToUserName? actual == some name
    unless candidates.size == 1 do throwError "Missing contracts: {name}"
  for actual in names do
    let axioms ← collectAxioms actual
    unless axioms.isEmpty do throwError "AXIOM AUDIT FAILED: {actual}: {axioms}"
  logInfo m!"AXIOM AUDIT PASS: {names.size} source declarations; empty transitive axiom sets (including sorryAx)."
'''.replace('ROOT_NAMES', declarations)
    with tempfile.TemporaryDirectory(prefix='webfold-axioms-') as tmp:
        path = pathlib.Path(tmp) / 'Audit.lean'
        path.write_text(program)
        subprocess.run(['lake', 'env', 'lean', str(path)], cwd=ROOT, check=True, timeout=90)
    # The acquisition audit discovers all authored declarations in its scope,
    # including private helpers; the executing source is checked by regeneration.
    subprocess.run(['lake', 'env', 'lean', 'AcquisitionAudit.lean'],
                   cwd=ROOT, check=True, timeout=90)


if __name__ == '__main__':
    main()
