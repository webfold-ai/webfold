/-
WebfoldViewTokenizerProofs.lean — L1 tokenizer stack-depth bound, re-proved
on the Charon+Aeneas-extracted Rust arithmetic (PLAN.md M2.2).

`WebfoldViewArena.lean` models the tokenizer's stack-depth guard over an
abstract `List Frame`; its theorems depend only on `stack.length`, never on
frame content. `proof/extract_tokenizer.rs` is that same guard's arithmetic
core, Charon+Aeneas-extracted into `WebfoldViewTokenizerMath.lean`.
`src/l1_tokenizer.rs` (M2.2) implements the real stack using exactly these
extracted functions, so the theorems below are not a second, independent
model — they are the same D <= 64 bound, re-proved against the Rust
arithmetic Aeneas actually translated (checked `u32` add/sub), not the `Nat`
arithmetic `WebfoldViewArena.lean` uses.

A separate file, not an extension of `WebfoldViewArena.lean`: importing
`Aeneas` registers `as` as a tactic-syntax token, which collides with `as`
used as a plain pattern-binder name in `WebfoldViewArena.lean`'s own
(pre-M2, already-verified) `run`/`depth_never_exceeds_bound` definitions.
Keeping the extracted-arithmetic proofs in their own file avoids touching
that file at all.
-/

import WebfoldViewTokenizerMath
import WebfoldViewArena

open Aeneas Std Result
open webfold_view_tokenizer_math

namespace WebfoldViewTokenizerProofs

/-- The extracted `MAX_DEPTH` matches `WebfoldViewArena.maxDepth` — the two
    models agree on the bound they each check. -/
theorem max_depth_matches_model : MAX_DEPTH.val = WebfoldViewArena.maxDepth := by
  simp [MAX_DEPTH, WebfoldViewArena.maxDepth]

/-- `push_allowed` reports exactly the same guard `WebfoldViewArena.step`
    checks: strictly below the bound. -/
theorem push_allowed_iff (depth : U32) :
    push_allowed depth ⦃ b => b = (depth.val < MAX_DEPTH.val) ⦄ := by
  unfold push_allowed
  simp

/-- Core theorem, on the extracted Rust arithmetic: a guarded push never
    produces a depth exceeding `MAX_DEPTH` — the `u32` analogue of
    `WebfoldViewArena.step_bounded`. -/
theorem depth_after_push_bounded (depth : U32) (h : depth.val ≤ MAX_DEPTH.val) :
    depth_after_push depth ⦃ r => r.val ≤ MAX_DEPTH.val ⦄ := by
  simp only [MAX_DEPTH] at *
  unfold depth_after_push
  simp only [MAX_DEPTH]
  split
  · rename_i hlt
    step with U32.add_spec as ⟨r, hr⟩
    scalar_tac
  · simp
    scalar_tac

/-- A guarded push is refused, not truncated, once at the bound — the `u32`
    analogue of `WebfoldViewArena.push_refused_at_bound`. -/
theorem depth_after_push_refused_at_bound (depth : U32) (h : depth.val = MAX_DEPTH.val) :
    depth_after_push depth = ok depth := by
  simp only [MAX_DEPTH] at *
  unfold depth_after_push
  simp only [MAX_DEPTH]
  split
  · scalar_tac
  · rfl

/-- A guarded pop never grows the stack, and is floored at zero — the `u32`
    analogue of `step`'s `.tail` on an empty stack being a no-op. -/
theorem depth_after_pop_bounded (depth : U32) :
    depth_after_pop depth ⦃ r => r.val ≤ depth.val ⦄ := by
  unfold depth_after_pop
  split
  · simp
  · rename_i hne
    step with U32.sub_spec as ⟨r, hr⟩
    scalar_tac

end WebfoldViewTokenizerProofs
