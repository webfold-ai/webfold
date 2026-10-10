import Lake
open Lake DSL

package webfoldDAGProof where
  leanOptions := #[
    { name := `autoImplicit, value := false },
    { name := `warningAsError, value := true }
  ]

require aeneas from git
  "https://github.com/AeneasVerif/aeneas" @ "557f7a15f3b75e18ddae224fc65db0807b70acdf" / "backends/lean"

@[default_target]
lean_lib WebfoldDAGProofs where
  roots := #[`WebfoldDAGMath, `WebfoldDAGProofs, `WebfoldDAGAudit]