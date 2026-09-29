import Lake
open Lake DSL

package webfoldViewProof where
  leanOptions := #[
    { name := `autoImplicit, value := false },
    { name := `warningAsError, value := true }
  ]

@[default_target]
lean_lib WebfoldViewProofs where
  roots := #[`WebfoldViewArena, `WebfoldViewLayout, `WebfoldViewDom]
