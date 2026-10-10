import Lake
open Lake DSL

package webfoldDAGProof where
  leanOptions := #[
    { name := `autoImplicit, value := false },
    { name := `warningAsError, value := true }
  ]

require aeneas from "../../aeneas/backends/lean"

@[default_target]
lean_lib WebfoldDAGProofs where
  roots := #[`WebfoldDAGMath, `WebfoldDAGProofs]