import AcquisitionProofs

open Lean Elab Command

run_cmd do
  let env ← getEnv
  let modules := #[`AcquisitionMath, `AcquisitionStateMath, `AcquisitionProofs, `AcquisitionAudit]
  let required := #[
    `webfold_acquisition.core.action_eligible,
    `webfold_acquisition.core.reserve_action,
    `webfold_acquisition.coordinator.select_strategy,
    `webfold_extraction_state.frames.EdgeBound,
    `webfold_extraction_state.frames.EdgeBound.Admissible,
    `webfold_extraction_state.frames.EdgeBound.DepthExceeded,
    `webfold_extraction_state.frames.EdgeBound.Loop,
    `webfold_extraction_state.frames.decide_edge_bounds,
    `AcquisitionProofs.action_eligible_iff,
    `AcquisitionProofs.reserve_unauthorized_identity,
    `AcquisitionProofs.reserve_zero_identity,
    `AcquisitionProofs.reserve_eligible_decrements,
    `AcquisitionProofs.reserve_never_exceeds,
    `AcquisitionProofs.reserve_strictly_decreases_when_eligible,
    `AcquisitionProofs.acquisition_success_witness,
    `AcquisitionProofs.acquisition_refusal_witness,
    `AcquisitionProofs.select_strategy_total,
    `AcquisitionProofs.select_clean_returns_markdown,
    `AcquisitionProofs.select_blocked_dom_navigation,
    `AcquisitionProofs.select_empty_openapi_before_dom_navigation,
    `AcquisitionProofs.select_blocked_conversion_refuses,
    `AcquisitionProofs.select_empty_conversion_preserves,
    `AcquisitionProofs.select_conversion_only_blocks_navigation,
    `AcquisitionProofs.selector_recovery_witness,
    `AcquisitionProofs.selector_refusal_witness,
    `AcquisitionProofs.edge_admissible_iff,
    `AcquisitionProofs.edge_depth_exceeded_iff,
    `AcquisitionProofs.edge_loop_iff,
    `AcquisitionProofs.edge_loop_on_own_parent,
    `AcquisitionProofs.edge_loop_on_repeated,
    `AcquisitionProofs.edge_depth_bound_precedes_loop,
    `AcquisitionProofs.edge_loop_reports_within_depth,
    `AcquisitionProofs.edge_depth_exceeded_at_bound_false,
    `AcquisitionProofs.edge_total,
    `AcquisitionProofs.edge_admissible_witness,
    `AcquisitionProofs.edge_admissible_at_bound_witness,
    `AcquisitionProofs.edge_depth_exceeded_witness,
    `AcquisitionProofs.edge_loop_own_parent_witness,
    `AcquisitionProofs.edge_loop_repeated_witness,
    `AcquisitionProofs.edge_over_depth_and_loop_witness
  ]
  let mut names : Array Name := #[]
  for (actual, _) in env.constants.toList do
    if let some idx := env.getModuleIdxFor? actual then
      if modules.contains env.header.moduleNames[idx.toNat]! then
        if (← findDeclarationRangesCore? actual).isSome then
          names := names.push actual
  unless names.size > 0 do throwError "No acquisition source declarations discovered"
  for name in required do
    let candidates := names.filter fun actual =>
      actual == name || privateToUserName? actual == some name
    unless candidates.size == 1 do throwError "Missing acquisition contract: {name}"
  for actual in names do
    let axioms ← collectAxioms actual
    unless axioms.isEmpty do throwError "ACQUISITION AXIOM AUDIT FAILED: {actual}: {axioms}"
  logInfo m!"ACQUISITION AXIOM AUDIT PASS: {names.size} source declarations; empty transitive axiom sets (including sorryAx)."
