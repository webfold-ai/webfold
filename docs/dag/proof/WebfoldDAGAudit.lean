import WebfoldDAGMath
import WebfoldDAGProofs
open Lean Elab Command

/-! Audit every authored *theorem* in the standalone DAG proof modules.

Definitions are deliberately not audited: a `def` that uses `Float` (or any
opaque primitive) inherits the primitive's implementation axioms, so its cone
says nothing about the proof. The question this audit answers is what an
authored proof relies on. -/
run_cmd do
  let env ← getEnv
  let modules := #[`WebfoldDAGMath, `WebfoldDAGProofs]
  let mut names : Array Name := #[]
  for (actual, _) in env.constants.toList do
    if let some idx := env.getModuleIdxFor? actual then
      if modules.contains env.header.moduleNames[idx.toNat]! then
        if (← findDeclarationRangesCore? actual).isSome then
          names := names.push actual
  unless names.size > 0 do
    throwError "No authored DAG declarations found for axiom audit"
  let mut audited := 0
  for actual in names do
    -- Only theorems carry a proof; definitions have no axiom cone of their own.
    if let some (.thmInfo _) := env.find? actual then
      audited := audited + 1
      let axioms ← collectAxioms actual
      unless axioms.isEmpty do
        throwError "DAG axiom audit failed for {actual}: {axioms}"
  unless audited > 0 do
    throwError "No authored DAG theorems found for axiom audit"
  logInfo m!"DAG axiom audit passed for {audited} authored theorems; axiom cone is empty"
