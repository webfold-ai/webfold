/-
WebfoldViewArena.lean — L1 tokenizer arena, stack-depth bound.

Cleanroom re-derivation (SPEC.md §4.6, §6.2): the tokenizer's open-tag
stack is admitted to grow only while it is strictly below a fixed bound
`maxDepth`. This file models that admission policy as an inductive trace
of push/pop actions and proves the resulting stack length is bounded by
`maxDepth` at every step of any trace, from any starting stack already
within bound.

SPEC reference: SPEC.md §6.2 states `webfold`'s own L0 lexer is bounded at
D <= 64 (evidence grade: anchor — a design mapping from a sibling project).
This module gives `webfold-view` its own formal, from-first-principles bound,
independent of `webfold`'s implementation.
-/

namespace WebfoldViewArena

/-- Maximum bounded stack depth for the L1 tokenizer arena.
    SPEC.md §6.2: D <= 64 (anchor grade pending M2 re-measurement). -/
def maxDepth : Nat := 64

/-- An element pushed onto the tokenizer's open-tag stack. The bound proof
    below is independent of what a frame carries. -/
structure Frame where
  tag : Nat
deriving Repr, DecidableEq

/-- The two operations the tokenizer performs on its stack while scanning
    markup: open a new nesting level, or close the innermost one. -/
inductive Action where
  | push (f : Frame)
  | pop
deriving Repr

/-- Guarded stack transition. `push` is refused once the stack is already
    at `maxDepth` — the arena does not grow further, it does not truncate
    or overwrite. `pop` on an empty stack is a no-op. -/
def step (stack : List Frame) : Action → List Frame
  | .push f => if stack.length < maxDepth then f :: stack else stack
  | .pop => stack.tail

/-- Running a trace (sequence of tokenizer actions) from a starting stack. -/
def run (stack : List Frame) : List Action → List Frame
  | [] => stack
  | a :: as => run (step stack a) as

/-- A single guarded step preserves the bound: pushing under the bound
    grows the stack by exactly one (still within bound), pushing at the
    bound is refused (unchanged), and popping only shrinks the stack. -/
theorem step_bounded (stack : List Frame) (a : Action) (h : stack.length ≤ maxDepth) :
    (step stack a).length ≤ maxDepth := by
  cases a with
  | push f =>
    simp only [step]
    split
    · next hlt => simp only [List.length_cons]; omega
    · next => exact h
  | pop =>
    simp only [step]
    cases stack with
    | nil => simp
    | cons _ rest =>
      simp only [List.tail_cons]
      simp only [List.length_cons] at h
      omega

/-- Core theorem: from any starting stack already within bound, every
    reachable stack — after any trace of guarded pushes/pops — never
    exceeds `maxDepth`. This is the D <= 64 invariant. -/
theorem depth_never_exceeds_bound :
    ∀ (trace : List Action) (stack : List Frame),
      stack.length ≤ maxDepth → (run stack trace).length ≤ maxDepth := by
  intro trace
  induction trace with
  | nil => intro stack h; simpa [run]
  | cons a as ih =>
    intro stack h
    simp only [run]
    exact ih (step stack a) (step_bounded stack a h)

/-- Corollary at the empty starting stack — the arena starts empty, so the
    bound holds unconditionally for any trace. -/
theorem depth_never_exceeds_bound_from_empty (trace : List Action) :
    (run [] trace).length ≤ maxDepth :=
  depth_never_exceeds_bound trace [] (by simp [maxDepth])

/-- Pushing past the bound is refused, not silently truncated: `step`
    leaves the stack exactly unchanged when it is already at `maxDepth`. -/
theorem push_refused_at_bound (stack : List Frame) (f : Frame)
    (h : stack.length = maxDepth) : step stack (.push f) = stack := by
  unfold step
  simp [h]

end WebfoldViewArena
