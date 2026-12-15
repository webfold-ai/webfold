import WebfoldDAGMath
import WebfoldDAGProofs
open Lean Elab Command

/-! Audit every authored declaration in the standalone DAG proof modules.

The audit rejects *unexpected* axioms. The three axioms Lean's classical
foundation may introduce are allowed: `propext`, `Classical.choice` and
`Quot.sound` (a `Float`-backed definition inherits `Classical.choice` from the
primitive's implementation). Anything else - above all `sorryAx`, or a custom
axiom - fails the build. -/
run_cmd do
  let env ← getEnv
  let modules := #[`WebfoldDAGMath, `WebfoldDAGProofs]
  let allowed : Array Name := #[``propext, ``Classical.choice, ``Quot.sound]
  let mut names : Array Name := #[]
  for (actual, _) in env.constants.toList do
    if let some idx := env.getModuleIdxFor? actual then
      if modules.contains env.header.moduleNames[idx.toNat]! then
        if (← findDeclarationRangesCore? actual).isSome then
          names := names.push actual
  unless names.size > 0 do
    throwError "No authored DAG declarations found for axiom audit"
  for actual in names do
    let axioms ← collectAxioms actual
    let unexpected := axioms.filter (fun a => !allowed.contains a)
    unless unexpected.isEmpty do
      throwError "DAG axiom audit failed for {actual}: {unexpected}"
  logInfo m!"DAG axiom audit passed for {names.size} authored declarations; no axiom outside propext, Classical.choice, Quot.sound"
