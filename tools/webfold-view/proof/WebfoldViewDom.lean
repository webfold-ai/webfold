/-
WebfoldViewDom.lean — L1 DOM structural invariant: tag containment.

Cleanroom re-derivation (SPEC.md §4.6, §3.2): L1 builds a structured DOM
from a token stream using a stack-based parser. This file models a minimal
finite tag-event stream and the stack-based construction algorithm, and
proves the containment invariant: with a well-formed containment stack, a
mismatched close tag cannot leak content outside the scope that was
currently open when the mismatch occurred. A mismatched close is refused
(a no-op on the stack), never a pop of the wrong frame.
-/

namespace WebfoldViewDom

/-- A tag identifier. Kept abstract as `Nat`; the theorems below depend
    only on decidable equality, not on any particular tag encoding. -/
abbrev Tag := Nat

/-- The token stream events the L1 parser consumes while scanning markup. -/
inductive Event where
  | open (t : Tag)
  | close (t : Tag)
  | text (c : Nat)
deriving Repr, DecidableEq

/-- A DOM node: either a text leaf, or an element with its children in
    document order. -/
inductive Node where
  | text (c : Nat)
  | elem (t : Tag) (children : List Node)
deriving Repr

/-- An open element on the containment stack: its tag, and the children
    accumulated so far, most-recent-first. -/
abbrev Frame := Tag × List Node

/-- Parser state: the containment stack of currently open elements, and
    the list of completed top-level nodes (most-recent-first). -/
abbrev State := List Frame × List Node

/-- The stack-based DOM construction step.
    - `text c`: attach a text leaf into the innermost open scope (the
      top-level output, if no scope is open).
    - `open t`: push a new open frame for `t`.
    - `close t`: if the innermost open frame's tag matches `t`, pop it and
      attach the completed element into the next scope out. If it does
      NOT match — or there is no open scope at all — the close tag is
      refused: the stack is left exactly unchanged. This refusal, not a
      pop of the wrong frame, is what gives containment: a mismatched
      close can never move subsequently-scanned content to an outer
      scope. -/
def step (s : State) : Event → State
  | .text c =>
    match s with
    | ([], out) => ([], Node.text c :: out)
    | ((t, kids) :: rest, out) => ((t, Node.text c :: kids) :: rest, out)
  | .open t => ((t, []) :: s.1, s.2)
  | .close t =>
    match s with
    | ([], out) => ([], out)
    | ((t', kids) :: rest, out) =>
      if t' = t then
        let node := Node.elem t' kids.reverse
        match rest with
        | [] => (rest, node :: out)
        | (pt, pkids) :: prest => ((pt, node :: pkids) :: prest, out)
      else
        ((t', kids) :: rest, out)

/-- Running a full event trace from an initial state. -/
def run (s : State) : List Event → State
  | [] => s
  | e :: es => run (step s e) es

/-- A close tag on an empty containment stack is refused: no scope to
    leak out of, no scope popped. -/
theorem close_on_empty_noop (out : List Node) (t : Tag) :
    step ([], out) (.close t) = ([], out) := rfl

/-- Core containment theorem: a close tag that does not match the
    innermost open scope's tag is refused — the containment stack (and
    output) is left exactly unchanged. A mismatched close never pops the
    wrong frame, so it can never attach subsequent content to a scope
    other than the one that was actually open. -/
theorem close_mismatch_noop (t' : Tag) (kids : List Node) (rest : List Frame)
    (out : List Node) (t : Tag) (h : t' ≠ t) :
    step ((t', kids) :: rest, out) (.close t) = ((t', kids) :: rest, out) := by
  simp [step, h]

/-- Consequence: a mismatched close tag followed by text attaches that
    text to the exact same scope it would have attached to had the
    mismatched close never occurred — i.e. the content does not leak
    outside the containing scope that was open when the mismatch
    happened. This is the "cannot leak content outside the containing
    scope" requirement, stated as an observation about subsequent
    content placement. -/
theorem mismatch_close_then_text (t' : Tag) (kids : List Node) (rest : List Frame)
    (out : List Node) (t : Tag) (c : Nat) (h : t' ≠ t) :
    step (step ((t', kids) :: rest, out) (.close t)) (.text c)
      = step ((t', kids) :: rest, out) (.text c) := by
  rw [close_mismatch_noop t' kids rest out t h]

/-- Concrete instance: with tag `1` open and tag `2` open inside it (`2`
    innermost), a mismatched `close 1` does not leak the following text
    out to tag `1`'s scope — it still lands inside tag `2`'s scope, the
    scope that was actually open. This is a downstream consumer of
    `mismatch_close_then_text`'s containment hypothesis (`t' ≠ t`): it
    instantiates `t' := 2`, `t := 1`, discharging `2 ≠ 1` by `decide`. -/
theorem concrete_no_leak_example (out : List Node) (c : Nat) :
    step (step ([(2, []), (1, [])], out) (.close 1)) (.text c)
      = step ([(2, []), (1, [])], out) (.text c) :=
  mismatch_close_then_text 2 [] [(1, [])] out 1 c (by decide)

/-- Matched close tags do the opposite of a mismatch: they pop exactly the
    innermost frame and attach the completed element into the next scope
    out, confirming `step`'s containment policy is "pop the matching
    frame, refuse everything else" rather than "always pop." -/
theorem close_match_pops (t : Tag) (kids : List Node) (pt : Tag)
    (pkids : List Node) (prest : List Frame) (out : List Node) :
    step ((t, kids) :: (pt, pkids) :: prest, out) (.close t)
      = ((pt, Node.elem t kids.reverse :: pkids) :: prest, out) := by
  simp [step]

end WebfoldViewDom
