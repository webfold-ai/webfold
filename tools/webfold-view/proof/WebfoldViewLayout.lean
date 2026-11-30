/-
WebfoldViewLayout.lean — L1 layout-fold determinism.

Cleanroom re-derivation (SPEC.md §4.6, §3.2): L1 computes layout by folding
a stream of blocks into an accumulated content extent. This file models
that fold's combining operation as a commutative monoid and proves the
fold is order-independent: any permutation of the same block stream
produces the same accumulated extent.

This mirrors the pattern `webfold`'s WebfoldProofs.lean uses for
`template_freq_add_comm` (commutative accumulation), generalized here to a
list fold rather than a single pairwise combine, since L1's layout pass
accumulates arbitrarily many blocks, not just two.
-/

namespace WebfoldViewLayout

/-- A laid-out block's content extent: the width it needs and the height
    it occupies, pre-fold. -/
structure Extent where
  width : Nat
  height : Nat
deriving Repr, DecidableEq

/-- The layout fold's combining operation: the union of two block extents
    is as wide as the wider of the two, and as tall as their stacked
    heights. This is the operation L1's layout pass folds over a stream of
    blocks to accumulate overall content dimensions. -/
def combine (a b : Extent) : Extent :=
  { width := max a.width b.width, height := a.height + b.height }

/-- The identity extent: an empty block stream contributes nothing. -/
def zero : Extent := { width := 0, height := 0 }

theorem combine_comm (a b : Extent) : combine a b = combine b a := by
  unfold combine
  simp [Nat.max_comm, Nat.add_comm]

theorem combine_assoc (a b c : Extent) :
    combine (combine a b) c = combine a (combine b c) := by
  unfold combine
  simp [Nat.max_assoc, Nat.add_assoc]

theorem combine_zero_left (a : Extent) : combine zero a = a := by
  unfold combine zero
  simp

theorem combine_zero_right (a : Extent) : combine a zero = a := by
  unfold combine zero
  simp

/-- The layout fold: accumulate a list of blocks left-to-right, starting
    from the identity extent. -/
def foldBlocks (blocks : List Extent) : Extent :=
  blocks.foldl combine zero

/-- A minimal, self-contained permutation relation on lists — the standard
    four-constructor definition (nil, skip, swap, trans). Defined locally
    (cleanroom: no external library dependency) so the determinism proof
    below does not rely on any particular core/Std `List.Perm` API. -/
inductive Perm : List Extent → List Extent → Prop where
  | nil : Perm [] []
  | cons (x : Extent) {l1 l2 : List Extent} : Perm l1 l2 → Perm (x :: l1) (x :: l2)
  | swap (x y : Extent) (l : List Extent) : Perm (y :: x :: l) (x :: y :: l)
  | trans {l1 l2 l3 : List Extent} : Perm l1 l2 → Perm l2 l3 → Perm l1 l3

/-- Folding with `combine` from any accumulator is invariant under swapping
    the first two elements: this is where commutativity and associativity
    of `combine` are actually used. -/
theorem foldl_combine_swap (x y : Extent) (l : List Extent) (acc : Extent) :
    (y :: x :: l).foldl combine acc = (x :: y :: l).foldl combine acc := by
  simp only [List.foldl_cons]
  have h : combine (combine acc y) x = combine (combine acc x) y := by
    rw [combine_assoc, combine_comm y x, ← combine_assoc]
  rw [h]

/-- Folding with `combine` is invariant under any permutation of the block
    list, from any starting accumulator. Proved by induction over `Perm`'s
    constructors: `nil`/`cons` carry the invariant structurally, `swap`
    reduces to `foldl_combine_swap`, and `trans` chains two equalities. -/
theorem foldl_combine_perm {l1 l2 : List Extent} (h : Perm l1 l2) :
    ∀ acc, l1.foldl combine acc = l2.foldl combine acc := by
  induction h with
  | nil => intro acc; rfl
  | cons x _ ih => intro acc; simp only [List.foldl_cons]; exact ih (combine acc x)
  | swap x y l => intro acc; exact foldl_combine_swap x y l acc
  | trans _ _ ih1 ih2 => intro acc; exact (ih1 acc).trans (ih2 acc)

/-- Core theorem: the L1 layout fold is order-independent. Any permutation
    of the same block stream accumulates to the same content extent. -/
theorem foldBlocks_perm_invariant {l1 l2 : List Extent} (h : Perm l1 l2) :
    foldBlocks l1 = foldBlocks l2 :=
  foldl_combine_perm h zero

end WebfoldViewLayout
