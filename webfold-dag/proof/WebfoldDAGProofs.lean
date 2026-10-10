import WebfoldDAGMath

/-!
# webfold-dag proof status

This file intentionally contains no theorem declarations. The earlier draft
claimed end-to-end refinement, compiler, merge, and executor theorems, but
those claims were trivial `True` propositions with admitted proof holes over
an unimplemented engine. A proposition over `True` does not specify refinement,
and an admitted placeholder is not evidence.

The engine is not implemented, so these obligations cannot yet be stated
against its actual types or semantics. When implementation exists, replace
this status file with contracts over those concrete definitions and prove
them with complete proofs and no unapproved assumptions; wire the resulting
target into the authoritative proof and axiom gate before describing it as verified.

Current status: no machine-checked engine/refinement/merge/executor theorem.
-/
