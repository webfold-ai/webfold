import Lake
open Lake DSL

package webfoldProof where
  leanOptions := #[
    { name := `autoImplicit, value := false },
    { name := `warningAsError, value := true }
  ]

require aeneas from git
  "https://github.com/AeneasVerif/aeneas" @ "557f7a15f3b75e18ddae224fc65db0807b70acdf" / "backends/lean"

@[default_target]
lean_lib WebfoldProofs where
  roots := #[`Constructive, `WebfoldMath, `WebfoldProofs, `WebExtractionFlow,
    `AcquisitionMath, `AcquisitionStateMath, `AcquisitionProofs, `AcquisitionAudit,
    `MoliSpec, `MoliProofs, `WorkersMath, `WorkersProofs, `WorkersAudit]

lean_lib ScannerProofs where
  roots := #[`ScanMath, `ScanProofs]
