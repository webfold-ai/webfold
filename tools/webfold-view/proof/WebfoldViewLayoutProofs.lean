/-
WebfoldViewLayoutProofs.lean — L1 layout-fold commutativity, re-proved on
the Charon+Aeneas-extracted Rust arithmetic (PLAN.md M2.4).

`WebfoldViewLayout.lean` models the layout fold's `combine` as a commutative,
associative monoid over `Extent` and proves the fold order-independent.
`proof/extract_layout.rs` is `combine` decomposed into its two independent
scalar components (width via max, height via wrapping add), Charon+Aeneas-
extracted into `WebfoldViewLayoutMath.lean`. `src/l1_layout.rs` (M2.4)
implements the real fold using exactly these extracted functions, so the
theorems below re-prove commutativity/associativity against the Rust
arithmetic Aeneas actually translated, not the `Nat` arithmetic
`WebfoldViewLayout.lean` uses.

A separate file, matching `WebfoldViewTokenizerProofs.lean`'s reasoning:
keeps `WebfoldViewLayout.lean` untouched by Aeneas's tactic-syntax tokens.
-/

import WebfoldViewLayoutMath

open Aeneas Std Result
open webfold_view_layout_math

namespace WebfoldViewLayoutProofs

/-- `combine_width` is commutative — the `u32` analogue of
    `WebfoldViewLayout.combine_comm`'s width component. Never fails (a
    comparison, not an arithmetic op that can overflow). -/
theorem combine_width_comm (a b : U32) : combine_width a b = combine_width b a := by
  unfold combine_width
  split <;> split <;> simp_all <;> scalar_tac

/-- `combine_height` is commutative — the `u32` analogue of
    `WebfoldViewLayout.combine_comm`'s height component. Wrapping add is
    commutative regardless of overflow, so no bound precondition is needed. -/
theorem combine_height_comm (a b : U32) :
    combine_height a b = combine_height b a := by
  unfold combine_height
  simp [core.num.U32.wrapping_add, UScalar.wrapping_add]
  ext
  simp [BitVec.add_comm]

/-- `combine_width` always succeeds, producing the max of its two `.val`s —
    the characterization associativity is proved from below, sidestepping
    repeated `if`/monadic-bind unfolding. -/
theorem combine_width_spec (a b : U32) :
    ∃ w, combine_width a b = ok w ∧ w.val = max a.val b.val := by
  unfold combine_width
  split
  · rename_i h; exact ⟨a, rfl, by scalar_tac⟩
  · rename_i h; exact ⟨b, rfl, by scalar_tac⟩

/-- `combine_width` is associative — the `u32` analogue of
    `WebfoldViewLayout.combine_assoc`'s width component. -/
theorem combine_width_assoc (a b c : U32) :
    (do let ab ← combine_width a b; combine_width ab c) =
    (do let bc ← combine_width b c; combine_width a bc) := by
  obtain ⟨wab, hwab, hvab⟩ := combine_width_spec a b
  obtain ⟨wbc, hwbc, hvbc⟩ := combine_width_spec b c
  obtain ⟨wl, hwl, hvl⟩ := combine_width_spec wab c
  obtain ⟨wr, hwr, hvr⟩ := combine_width_spec a wbc
  simp only [hwab, hwbc, hwl, hwr, bind_ok, bind_tc_ok]
  congr 1
  scalar_tac

/-- `combine_height` is associative — the `u32` analogue of
    `WebfoldViewLayout.combine_assoc`'s height component. Wrapping add on a
    fixed-width integer is associative unconditionally. -/
theorem combine_height_assoc (a b c : U32) :
    (do let ab ← combine_height a b; combine_height ab c) =
    (do let bc ← combine_height b c; combine_height a bc) := by
  unfold combine_height
  simp [core.num.U32.wrapping_add, UScalar.wrapping_add]
  ext
  simp [BitVec.add_assoc]

end WebfoldViewLayoutProofs
