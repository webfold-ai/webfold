import Lake
open Lake DSL

package webfoldViewProof where
  leanOptions := #[
    { name := `autoImplicit, value := false },
    { name := `warningAsError, value := true }
  ]

-- M2.2/M2.4 (PLAN.md): Charon+Aeneas-extracted math (WebfoldViewTokenizerMath,
-- WebfoldViewLayoutMath) needs the Aeneas standard library, same as webfold's
-- own proof/lakefile.lean. Aeneas is built from source, not published as a
-- Lean package; this is a local-checkout path for the proof TOOLCHAIN itself
-- (AGENTS.md §8's sibling-checkout-path rule governs Cargo product
-- dependencies, not the verification tool this repo builds proofs with).
require aeneas from "/home/ctown/Workspace/aeneas/backends/lean"

@[default_target]
lean_lib WebfoldViewProofs where
  roots := #[
    `WebfoldViewArena, `WebfoldViewLayout, `WebfoldViewDom,
    `WebfoldViewTokenizerMath, `WebfoldViewTokenizerProofs
  ]
