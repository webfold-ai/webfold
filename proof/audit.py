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
KERNELS = set('template_freq_add is_chrome keep_content is_drop_tag to_lowercase_ascii is_safe_public_ipv4 mix2_guard_active retry_step must_escalate aria_hidden_suppressed serp_rank_step serp_classify serp_dedup_keep cache_entry_stale cache_expires_at webmcp_coerce_bool webmcp_values_unique robots_verdict robots_entry_reusable'.split())
CONTRACTS = set('cache_entry_stale_iff cache_no_fresh_past_expiry cache_fresh_iff_before_expiry cache_forced_stale cache_missing_expiry_stale cache_max_age_overrides_expires cache_max_age_zero_expires_now cache_max_age_zero_stale_later webmcp_coerce_total webmcp_bool_agrees_json webmcp_bool_text_tokens webmcp_bool_number_tokens webmcp_coerce_rejects_non_scalar distinctCount_le distinctCount_eq_length_iff webmcp_values_accepts_iff_nodup template_freq_add_comm template_freq_add_zero template_freq_add_zero_left template_freq_add_assoc_no_overflow chrome_content_orthogonal ssrf_loopback_blocked ssrf_cloud_metadata_blocked ssrf_rfc1918_10_blocked ssrf_rfc1918_192_blocked content_tag_not_dropped mix2_guard_rejects_identical mix2_guard_accepts_distinct retry_step_zero escalate_when_blocked escalate_when_thin no_escalate_when_clean_and_dense frequency_rollover checked_byte_add_overflow checked_byte_sub_underflow retry_one ascii_lowercase_total aria_policy_result_total aria_policy_default_matches_explicit_or_aria aria_policy_explicit_hidden_always_suppressed aria_policy_include_returns_explicit_hidden aria_policy_nonvacuous serp_rank_step_ad_preserves_organic serp_rank_step_organic_preserves_ad serp_classify_requires_empty_roots_for_challenge serp_classify_captcha_precedes_blocked serp_classify_total serp_dedup_keep_iff_not_seen to_lowercase_ascii_idempotent'.split())

MOLI_SPEC = set('robots_server_error_disallows robots_unreachable_disallows robots_allow_all_only_from_4xx robots_rules_only_from_2xx robots_never_reused_past_ttl robots_backwards_clock_not_reused'.split())
MOLI_CONTRACTS = set('robots_verdict_refines robots_kernel_unreachable_disallows robots_kernel_server_error_disallows robots_entry_reusable_refines robots_kernel_never_reused_past_ttl'.split())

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
