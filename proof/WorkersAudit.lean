import WorkersProofs
open Lean Elab Command

run_cmd do
  let env ← getEnv
  let modules := #[`Constructive, `WorkersMath, `WorkersProofs, `WorkersAudit]
  let required := #[
    `workers.session.timer_eligible, `workers.session.record_eligible,
    `workers.session.next_counter, `workers.session.pending_after, `workers.session.session_alive,
    `WorkersProofs.timer_closed, `WorkersProofs.timer_stale, `WorkersProofs.timer_not_pending,
    `WorkersProofs.timer_early, `WorkersProofs.timer_due,
    `WorkersProofs.recording_closed, `WorkersProofs.recording_disabled, `WorkersProofs.recording_scope,
    `WorkersProofs.cancelled_not_pending, `WorkersProofs.consumed_not_pending,
    `WorkersProofs.pending_identity, `WorkersProofs.counter_exhaustion_refused,
    `WorkersProofs.counter_increment, `WorkersProofs.nonvacuous,
    `WorkersProofs.session_closed, `WorkersProofs.absolute_expired,
    `WorkersProofs.idle_expired, `WorkersProofs.session_before_limits
  ]
  let mut names : Array Name := #[]
  for (actual, _) in env.constants.toList do
    if let some idx := env.getModuleIdxFor? actual then
      if modules.contains env.header.moduleNames[idx.toNat]! then
        if (← findDeclarationRangesCore? actual).isSome then
          names := names.push actual
  unless names.size > 0 do throwError "No Worker lifecycle source declarations discovered"
  for name in required do
    unless (names.filter fun actual => actual == name || privateToUserName? actual == some name).size == 1 do
      throwError "Missing Worker lifecycle contract: {name}"
  for actual in names do
    let axioms ← collectAxioms actual
    unless axioms.isEmpty do throwError "WORKERS AXIOM AUDIT FAILED: {actual}: {axioms}"
  logInfo m!"WORKERS AXIOM AUDIT PASS: {names.size} source declarations; empty transitive axiom sets."
