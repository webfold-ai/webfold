import Lake
open Lake DSL

package webfoldProof where
  leanOptions := #[
    { name := `autoImplicit, value := false },
    { name := `warningAsError, value := true }
  ]

@[default_target]
lean_lib WebfoldProofs where
  roots := #[`Constructive, `WebfoldMath, `WebfoldProofs, `WebExtractionFlow,
    `AcquisitionMath, `AcquisitionProofs, `AcquisitionAudit]
