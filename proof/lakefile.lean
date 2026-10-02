import Lake
open Lake DSL

package webfoldProof where
  leanOptions := #[
    { name := `autoImplicit, value := false },
    { name := `warningAsError, value := true }
  ]

require aeneas from "../../aeneas/backends/lean"

@[default_target]
lean_lib WebfoldProofs where
  roots := #[`WebfoldMath, `WebfoldProofs, `ScanAlgebra, `ScanProofs, `CaretakersHMAC, `CaretakerProofs]
