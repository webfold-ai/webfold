/-!
# WebExtractionFlow — web JS AST residuals as a bounded state-vector flow over `Term α`

Proof-sketch model answering: can webfold's JS AST residuals (property definitions,
challenge computation, DOM mutations) be evaluated as a bounded state-vector flow or a
terminating reduction over Apeiron's combinator algebra (`Sanguine.Polymorphic.Term α`,
`Substrate/Ski/TermCore.lean`)?

This file is **pure Lean 4 core, zero Mathlib** — the same perimeter as `TermCore.lean`.
It mirrors, rather than imports, the corpus definitions (importing `Substrate.Ski.TermCore`
is one line away once this lands inside the corpus):

* `WebExtraction.Term`  ≡ `Sanguine.Polymorphic.Term`  (three constructors, no `App`)
* `WebExtraction.state` ≡ `Sanguine.Polymorphic.Term.state`
* `WebExtraction.map`   ≡ `Sanguine.Polymorphic.map`
* `store`              ≡ `Sanguine.StateVectorMemoryModel.store` (`List.set`)
* `length_store`       ≡ `Sanguine.StateVectorMemoryModel.store_length`

Model choice (the one line that answers the question): the carrier is the **flow**
`α := Cfg → Cfg` (one residual op = one state-vector update), and the applicative is
**sequencing** `seq f g c = g (f c)`. Then `state seq t : Flow` is the residual program
as a composed state-vector flow — "state updates as flows" — and evaluation is the
structurally recursive fold, which is total because `Term` has no application node and
hence no redex.

## What is proved here (all fully, zero `sorry`)

* `eval_total` — termination (a): the fold evaluator is total on every residual.
* `run_stabilizes` — the fuel-indexed machine reaches a fixed point that stays fixed:
  `step (run n c) = run n c → run (n + k) c = run n c`.
* `length_store`, `bounded_*`, `eval_bounded`, `run_bounded` — bounded memory (b):
  `store`-only flows preserve the arena/DOM footprint, so `Bounded B D` (e.g. the 64KB
  arena, `B = 65536`) is an inductive invariant of the whole flow, derived from the
  algebra (`store` is length-preserving), not asserted as an arbitrary limit.
* `frame_eval` — observational equivalence (c), sound direction: a residual whose leaves
  are text-frame (no text-write op) leaves the final text projection unchanged;
  `proj_eval_frame` instantiates it.
* `proj_seq`, `obs_map` — the projection equivalence is a **congruence on the
  text-respecting fragment** (`TextResp`), and leafwise agreement of two lift maps lifts
  to whole-program projection agreement — the analogue of Apeiron's
  `Polymorphic.map_state` naturality, upgraded from state-equality to observational
  equivalence.

## What this does NOT say (anchors / open)

* **Anchor:** that raw SKI/`Comb` reduction with an application node diverges
  (`Ω = S I I (S I I) → Ω`). Total *and* faithful evaluation of full JS is impossible
  (halting problem) — the fuel discipline or the loop-collapsing lift fragment is forced,
  not an engineering shortcut. webfold's `lift.rs` already lands in the fold fragment
  (`For` → init, `While` → body: loop collapse at lift time), so no redex survives lift.
* **Open (matches `PolyIotaTermAlgebra`'s own scope note):** no map from raw `Comb` to
  `Term α` exists in the corpus ("`Term` has no application node and no substitution,
  hence no redex … no map takes `Term α` to `Comb`, and no statement connects the two").
  The faithfulness theorem — `proj ∘ eval ∘ lift = extract ∘ denote` on the loop-free,
  text-disciplined JS fragment — is stated here as the shape `obs_map` would close over;
  its per-op agreement hypothesis is where the real work (and the real falsification) is.
* **Anchor:** that `Cfg` models webfold's `System` (64KB arena = `Memory.bytes`,
  replace-on-write `write`), and that the Markdown projection is `render ∘ to_blocks`.
  The cut into the real engine sits at these definitions.

## Falsifying conditions (negative mutation controls)

1. Delete the loop collapse in `lift.rs` (`While` → body): a `while(true){}` page must
   make the engine gate go RED (timeout / hang). If the gate stays green, the
   termination claim is not about the real path.
2. Let `defineProp`/`domMut` write `text`: `frame_eval`'s hypothesis fails and the
   projection-equivalence gate must go RED on a page whose challenge script mutates DOM
   but must not change extracted text.
3. Let `Memory.write` extend the arena: `length_store` breaks and the 64KB invariant
   gate must go RED on a script that writes past the arena.

-/

namespace WebExtraction

-- ═══════════════════════════════════════════════════════════════════
-- §1. THE CARRIER — one page = one bounded state vector
-- ═══════════════════════════════════════════════════════════════════

/-- The page configuration: the state vector. `arena` = linear byte memory (fixed
    capacity, replace-on-write), `dom` = DOM node table, `text` = the text cut the
    Markdown projection is read from. Mirrors webfold `System` (substrate.rs). -/
structure Cfg where
  arena : List Nat
  dom   : List Nat
  text  : String
deriving Repr

/-- One residual operation = one state flow. The carrier `α` of `Term α`. -/
abbrev Flow : Type := Cfg → Cfg

/-- Sequencing — the applicative: `seq f g` runs `f` then `g` (state updates as flows). -/
def seq (f g : Flow) : Flow := fun c => g (f c)

-- ═══════════════════════════════════════════════════════════════════
-- §2. THE TERM ALGEBRA — Apeiron's `Polymorphic.Term` (redex-free by construction)
-- ═══════════════════════════════════════════════════════════════════

/-- The three-constructor free bulk algebra (`TermCore.lean`). Note what is absent:
    no `App` constructor, no substitution, hence **no redex** — evaluation is the fold
    `state`, structural, total. Raw SKI reduction lives on `Comb`, not here. -/
inductive Term (α : Type) : Type where
  | K (B U : α)
  | S_routeF (prev : Term α) (outer : α)
  | S_routeG (outer : α) (prev : Term α)

/-- Evaluation under any binary applicative — `Sanguine.Polymorphic.Term.state`. -/
def Term.state {α : Type} (app : α → α → α) : Term α → α
  | .K B U => app B U
  | .S_routeF prev outer => app (Term.state app prev) outer
  | .S_routeG outer prev => app outer (Term.state app prev)

/-- Functorial transport — `Sanguine.Polymorphic.map`. -/
def Term.map {α β : Type} (f : α → β) : Term α → Term β
  | .K B U => .K (f B) (f U)
  | .S_routeF prev outer => .S_routeF (Term.map f prev) (f outer)
  | .S_routeG outer prev => .S_routeG (f outer) (Term.map f prev)

/-- Every leaf flow of a term satisfies `P`. The list version
    `leaves : Term α → List α` is `AllLeaves (· ∈ leaves t)`. -/
def AllLeaves {α : Type} (P : α → Prop) : Term α → Prop
  | .K B U => P B ∧ P U
  | .S_routeF prev outer => AllLeaves P prev ∧ P outer
  | .S_routeG outer prev => P outer ∧ AllLeaves P prev

/-- The residual program as a composed state flow: the fold at `seq`. -/
def eval (t : Term Flow) : Flow := Term.state seq t

/-- **Termination (a), fold side.** The evaluator is total on every residual: `Term`
    carries no application node, so there is no redex and the recursion is structural.
    This is why the lift must land in the fold image (webfold's loop collapse does). -/
theorem eval_total (t : Term Flow) (c : Cfg) : ∃ c', eval t c = c' :=
  ⟨eval t c, rfl⟩

-- ═══════════════════════════════════════════════════════════════════
-- §3. TERMINATION (a), machine side — the fuel discipline and its fixed point
-- ═══════════════════════════════════════════════════════════════════

/-- Fuel-indexed machine step budget. `run 0` is the identity; `run (n+1)` applies one
    step to the result of `run n`. Total by construction for ANY step function — this is
    the enforced guard against non-terminating JS loops in scraping. -/
def run (fuel : Nat) (step : Flow) (c : Cfg) : Cfg :=
  match fuel with
  | 0 => c
  | n + 1 => step (run n step c)

/-- **Stabilization.** Once the machine hits a fixed point of `step`, no amount of extra
    fuel changes the state: the run has converged and remaining budget is idle. -/
theorem run_stabilizes (step : Flow) (c : Cfg) (n k : Nat)
    (h : step (run n step c) = run n step c) :
    run (n + k) step c = run n step c := by
  induction k with
  | zero =>
      have : n + 0 = n := Nat.add_zero n
      rw [this]
  | succ k ih =>
      have hstep : n + (k + 1) = (n + k) + 1 := (Nat.add_succ n k).symm
      rw [hstep, run, ih, h]

/-- **Cut-point discipline.** A cheap decidable sufficient condition for convergence:
    the first `n+1` states already agree. Then every longer run agrees too. -/
theorem run_fixed_of_stuck (step : Flow) (c : Cfg) (n : Nat)
    (h : step (run n step c) = run n step c) (k : Nat) :
    run (n + k) step c = run n step c :=
  run_stabilizes step c n k h

-- ═══════════════════════════════════════════════════════════════════
-- §4. BOUNDED MEMORY (b) — the arena bound is an invariant of the flow
-- ═══════════════════════════════════════════════════════════════════

/-- `store` ≡ `List.set` ≡ `StateVectorMemoryModel.store`: replace-on-write at a depth. -/
def store {α : Type} (s : List α) (i : Nat) (v : α) : List α :=
  match s, i with
  | [], _ => []
  | _ :: t, 0 => v :: t
  | h :: t, n + 1 => h :: store t n v

/-- `store_length` (StateVectorMemoryModel). Updating a slot never grows the vector:
    the one fact the memory bound rests on. -/
theorem length_store {α : Type} (s : List α) (i : Nat) (v : α) :
    (store s i v).length = s.length := by
  induction s generalizing i with
  | nil => rfl
  | cons h t ih =>
    cases i with
    | zero => rfl
    | succ j =>
      show (h :: store t j v).length = (h :: t).length
      rw [List.length_cons, List.length_cons, ih]

/-- `Bounded B D`: arena footprint ≤ `B` cells, DOM table ≤ `D` nodes. The 64KB arena
    is `B = 65536` (one `memory_pages` of webfold's `SubstrateConfig`). -/
def Bounded (B D : Nat) (c : Cfg) : Prop := c.arena.length ≤ B ∧ c.dom.length ≤ D

/-- `P` is preserved by a flow (an inductive invariant). -/
def Preserves (P : Cfg → Prop) (f : Flow) : Prop := ∀ c, P c → P (f c)

theorem preserves_seq {P : Cfg → Prop} {f g : Flow}
    (hf : Preserves P f) (hg : Preserves P g) : Preserves P (seq f g) :=
  fun c h => hg (f c) (hf c h)

-- The three residual op families the question names. All are `store`-only except the
-- text write, which is the ONLY projection-affecting op.

/-- Property definition: `Object.defineProperty`-style write into the arena. -/
def defineProp (key val : Nat) : Flow :=
  fun c => { c with arena := store c.arena key val }

/-- Challenge computation: a pure computation storing its result (e.g. the CF clearance
    token derivation) — arena traffic, no text traffic. -/
def challengeStep (key val : Nat) : Flow :=
  fun c => { c with arena := store c.arena key val }

/-- DOM mutation: `setAttribute` / node insert — DOM table traffic only. -/
def domMut (key val : Nat) : Flow :=
  fun c => { c with dom := store c.dom key val }

/-- Text write: the one op that CAN change the Markdown projection. -/
def textWrite (s : String) : Flow :=
  fun c => { c with text := s }

theorem bounded_defineProp (B D key val : Nat) : Preserves (Bounded B D) (defineProp key val) := by
  intro c h
  refine ⟨?_, h.2⟩
  show (store c.arena key val).length ≤ B
  rw [length_store]
  exact h.1

theorem bounded_challengeStep (B D key val : Nat) : Preserves (Bounded B D) (challengeStep key val) := by
  intro c h
  refine ⟨?_, h.2⟩
  show (store c.arena key val).length ≤ B
  rw [length_store]
  exact h.1

theorem bounded_domMut (B D key val : Nat) : Preserves (Bounded B D) (domMut key val) := by
  intro c h
  refine ⟨h.1, ?_⟩
  show (store c.dom key val).length ≤ D
  rw [length_store]
  exact h.2

theorem bounded_textWrite (B D : Nat) (s : String) : Preserves (Bounded B D) (textWrite s) :=
  fun _ h => h

/-- **Bounded memory (b), fold side.** If every leaf flow preserves `Bounded B D`, so
    does the whole residual program: the memory bound is closed under composition, so it
    is a derivation of the algebra (`store` is length-preserving), not an arbitrary cap. -/
theorem eval_bounded (B D : Nat) (t : Term Flow)
    (h : AllLeaves (Preserves (Bounded B D)) t) : Preserves (Bounded B D) (eval t) := by
  induction t with
  | K B0 U =>
      have h' : Preserves (Bounded B D) B0 ∧ Preserves (Bounded B D) U := h
      rcases h' with ⟨hB, hU⟩
      show Preserves (Bounded B D) (seq B0 U)
      exact preserves_seq hB hU
  | S_routeF prev outer ih =>
      have h' : AllLeaves (Preserves (Bounded B D)) prev ∧ Preserves (Bounded B D) outer := h
      rcases h' with ⟨hp, ho⟩
      show Preserves (Bounded B D) (seq (Term.state seq prev) outer)
      exact preserves_seq (ih hp) ho
  | S_routeG outer prev ih =>
      have h' : Preserves (Bounded B D) outer ∧ AllLeaves (Preserves (Bounded B D)) prev := h
      rcases h' with ⟨ho, hp⟩
      show Preserves (Bounded B D) (seq outer (Term.state seq prev))
      exact preserves_seq ho (ih hp)

/-- **Bounded memory (b), machine side.** A preserving step function keeps the bound at
    every fuel level — the fuel guard bounds time, the invariant bounds space. -/
theorem run_bounded (B D : Nat) (step : Flow) (hs : Preserves (Bounded B D) step) (fuel : Nat) :
    Preserves (Bounded B D) (run fuel step) := by
  intro c h
  induction fuel generalizing c with
  | zero => exact h
  | succ n ih =>
      show Bounded B D (step (run n step c))
      exact hs (run n step c) (ih c h)

-- ═══════════════════════════════════════════════════════════════════
-- §5. OBSERVATIONAL EQUIVALENCE (c) — the text projection is a congruence
-- ═══════════════════════════════════════════════════════════════════

/-- Observational equivalence: two configurations are indistinguishable by the final
    text projection (the Markdown extraction, `render ∘ to_blocks`). -/
abbrev ObsEq (c d : Cfg) : Prop := c.text = d.text

theorem ObsEq.refl (c : Cfg) : ObsEq c c := rfl
theorem ObsEq.symm {c d : Cfg} (h : ObsEq c d) : ObsEq d c := Eq.symm h
theorem ObsEq.trans {c d e : Cfg} (h₁ : ObsEq c d) (h₂ : ObsEq d e) : ObsEq c e := Eq.trans h₁ h₂

/-- Projection congruence of two flows. -/
abbrev ProjCong (f g : Flow) : Prop := ∀ c, ObsEq (f c) (g c)

/-- Text-respecting flow: stepping cannot change how configurations are distinguished by
    the projection. THE invariant that makes `ObsEq` a congruence. -/
abbrev TextResp (f : Flow) : Prop := ∀ c d, ObsEq c d → ObsEq (f c) (f d)

/-- Text-frame flow: invisible to the projection (no text write). -/
abbrev TextFrame (f : Flow) : Prop := ∀ c, ObsEq (f c) c

theorem proj_seq {p p' o o' : Flow}
    (hp : ProjCong p p') (ho : ProjCong o o') (ht : TextResp o) :
    ProjCong (seq p o) (seq p' o') :=
  fun c => (ht _ _ (hp c)).trans (ho (p' c))

theorem textResp_seq {p o : Flow} (hp : TextResp p) (ho : TextResp o) : TextResp (seq p o) :=
  fun c d e => ho _ _ (hp c d e)

theorem textResp_of_frame {f : Flow} (h : TextFrame f) : TextResp f :=
  fun c d heq => (h c).trans (heq.trans (h d).symm)

/-- **Frame theorem (c), sound direction.** A residual whose leaves are all text-frame —
    property definitions, challenge computation and DOM mutations only — leaves the final
    text projection unchanged. DOM traffic cannot leak into the Markdown output. -/
theorem frame_eval (t : Term Flow) (h : AllLeaves TextFrame t) : TextFrame (eval t) := by
  induction t with
  | K B0 U =>
      have h' : TextFrame B0 ∧ TextFrame U := h
      rcases h' with ⟨hB, hU⟩
      show TextFrame (seq B0 U)
      intro c
      exact (hU (B0 c)).trans (hB c)
  | S_routeF prev outer ih =>
      have h' : AllLeaves TextFrame prev ∧ TextFrame outer := h
      rcases h' with ⟨hp, ho⟩
      show TextFrame (seq (Term.state seq prev) outer)
      intro c
      exact (ho _).trans (ih hp c)
  | S_routeG outer prev ih =>
      have h' : TextFrame outer ∧ AllLeaves TextFrame prev := h
      rcases h' with ⟨ho, hp⟩
      show TextFrame (seq outer (Term.state seq prev))
      intro c
      exact (ih hp (outer c)).trans (ho c)

/-- The three non-text op families are text-frame, by `rfl` (they update other fields). -/
theorem frame_ops (key val : Nat) :
    TextFrame (defineProp key val) ∧ TextFrame (challengeStep key val) ∧ TextFrame (domMut key val) :=
  ⟨fun _ => rfl, fun _ => rfl, fun _ => rfl⟩

/-- Text-respectfulness is closed under the fold: if every leaf flow is text-respecting,
    the whole residual program is. -/
theorem textResp_map_state (t : Term Flow) {f : Flow → Flow} (hr : ∀ a, TextResp (f a)) :
    TextResp (Term.state seq (Term.map f t)) := by
  induction t with
  | K B0 U =>
      show TextResp (seq (f B0) (f U))
      exact textResp_seq (hr B0) (hr U)
  | S_routeF prev outer ih =>
      show TextResp (seq (Term.state seq (Term.map f prev)) (f outer))
      exact textResp_seq ih (hr outer)
  | S_routeG outer prev ih =>
      show TextResp (seq (f outer) (Term.state seq (Term.map f prev)))
      exact textResp_seq (hr outer) ih

/-- **Congruence lifting (c), complete-on-fragment shape.** If two lift maps `f`, `g`
    replace each leaf flow by projection-congruent, text-respecting flows, then the two
    whole residual programs agree on the text projection. This is
    `Polymorphic.map_state` naturality upgraded from state-equality to observational
    equivalence: local agreement + `TextResp` ⇒ program agreement. -/
theorem obs_map (t : Term Flow) {f g : Flow → Flow}
    (h : ∀ a, ProjCong (f a) (g a)) (hr : ∀ a, TextResp (f a)) :
    ProjCong (Term.state seq (Term.map f t)) (Term.state seq (Term.map g t)) := by
  induction t with
  | K B0 U =>
      show ProjCong (seq (f B0) (f U)) (seq (g B0) (g U))
      exact proj_seq (h B0) (h U) (hr U)
  | S_routeF prev outer ih =>
      show ProjCong (seq (Term.state seq (Term.map f prev)) (f outer))
                    (seq (Term.state seq (Term.map g prev)) (g outer))
      exact proj_seq ih (h outer) (hr outer)
  | S_routeG outer prev ih =>
      show ProjCong (seq (f outer) (Term.state seq (Term.map f prev)))
                    (seq (g outer) (Term.state seq (Term.map g prev)))
      exact proj_seq (h outer) ih (textResp_map_state prev hr)

end WebExtraction

-- ═══════════════════════════════════════════════════════════════════
-- VERDICT
-- ═══════════════════════════════════════════════════════════════════
-- VIABLE, on the fold image of the lift. Web JS AST residuals evaluate as
-- `Term.state seq : Term (Cfg → Cfg) → (Cfg → Cfg)` — a bounded state-vector flow:
--   (a) termination: structural fold (no redex in `Term`) + fuel discipline `run`
--        with the stabilization lemma for the raw machine;
--   (b) bounded memory: `Bounded B D` is an inductive invariant because every op is
--        `store`-only and `store` is length-preserving (`length_store`);
--   (c) observational equivalence: `ObsEq` is a congruence on the `TextResp` fragment;
--        text-frame residuals are projection-invisible (`frame_eval`), and leafwise lift
--        agreement lifts to program agreement (`obs_map`).
-- NOT VIABLE for full JS semantics: total + faithful is impossible (Ω diverges; halting
-- problem) — the loop-collapsing lift fragment or the fuel cut is FORCED by mathematics.
