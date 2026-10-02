import AcquisitionMath
import AcquisitionStateMath

open WebfoldModel WebfoldModel.Std Result
open webfold_acquisition
open webfold_extraction_state

namespace AcquisitionProofs

private theorem mod_of_lt {a b : Nat} (h : a < b) : a % b = a := by
  cases a with
  | zero => rfl
  | succ a => exact if_neg (Nat.not_le_of_gt h)

private theorem sub_add_constructive {a b : Nat} (h : b ≤ a) : a - b + b = a := by
  induction b generalizing a with
  | zero => rfl
  | succ b ih =>
    cases a with
    | zero => exact False.elim (Nat.not_succ_le_zero b h)
    | succ a =>
      have lower : b ≤ a := Nat.le_of_succ_le_succ h
      rw [Nat.succ_sub_succ, Nat.add_succ]
      exact congrArg Nat.succ (ih lower)

private theorem checked_sub_one (remaining : Std.U32) (positive : 1 ≤ remaining.toNat) :
    WebfoldModel.Std.checkedSub remaining 1#u32 =
      ok (BitVec.ofNat 32 (remaining.toNat - 1) : Std.U32) := by
  change (if (1#u32 : Std.U32).toNat ≤ remaining.toNat
    then ok (BitVec.ofNat 32 (remaining.toNat - (1#u32 : Std.U32).toNat))
    else fail Error.integerOverflow) = _
  have one_nat : (1#u32 : Std.U32).toNat = 1 := rfl
  rw [one_nat, if_pos positive]

private theorem sub_one_toNat_add (remaining : Std.U32) (positive : 0 < remaining.toNat) :
    (BitVec.ofNat 32 (remaining.toNat - 1) : Std.U32).toNat + 1 = remaining.toNat := by
  change (remaining.toNat - 1) % (2 ^ 32) + 1 = remaining.toNat
  have less : remaining.toNat - 1 < remaining.toNat := Nat.sub_lt positive (by decide)
  have bounded : remaining.toNat - 1 < 2 ^ 32 := Nat.lt_trans less remaining.isLt
  rw [mod_of_lt bounded]
  exact sub_add_constructive (Nat.succ_le_of_lt positive)

theorem action_eligible_iff (remaining : Std.U32) (authorized : Bool) :
    core.action_eligible remaining authorized = ok true ↔
      remaining.toNat > 0 ∧ authorized = true := by
  constructor
  · intro h
    change (if (0#u32 : Std.U32) < remaining then ok authorized else ok false) = ok true at h
    by_cases positive : (0#u32 : Std.U32) < remaining
    · rw [if_pos positive] at h
      have positive_nat : remaining.toNat > 0 := by
        change 0 < remaining.toNat at positive
        exact positive
      exact ⟨positive_nat, Result.ok.inj h⟩
    · rw [if_neg positive] at h
      cases h
  · intro admissible
    rcases admissible with ⟨positive, authorized_true⟩
    have positive_bitvec : (0#u32 : Std.U32) < remaining := by
      change 0 < remaining.toNat
      exact positive
    change (if (0#u32 : Std.U32) < remaining then ok authorized else ok false) = ok true
    rw [if_pos positive_bitvec, authorized_true]

theorem reserve_unauthorized_identity (remaining : Std.U32) :
    core.reserve_action remaining false = ok remaining := by
  change (do
    let b ← (if (0#u32 : Std.U32) < remaining then ok false else ok false)
    if b then remaining - 1#u32 else ok remaining) = ok remaining
  by_cases positive : (0#u32 : Std.U32) < remaining
  · rw [if_pos positive]
    rfl
  · rw [if_neg positive]
    rfl

theorem reserve_zero_identity :
    core.reserve_action 0#u32 true = ok 0#u32 := by
  change (do
    let b ← (if (0#u32 : Std.U32) < 0#u32 then ok true else ok false)
    if b then 0#u32 - 1#u32 else ok 0#u32) = ok 0#u32
  have zero_not_positive : ¬ (0#u32 : Std.U32) < 0#u32 := by
    change ¬ (0#u32 : Std.U32).toNat < (0#u32 : Std.U32).toNat
    exact Nat.lt_irrefl _
  rw [if_neg zero_not_positive]
  rfl

private theorem reserve_ineligible_identity (remaining : Std.U32) (authorized : Bool)
    (ineligible : core.action_eligible remaining authorized = ok false) :
    core.reserve_action remaining authorized = ok remaining := by
  change (do
    let b ← core.action_eligible remaining authorized
    if b then remaining - 1#u32 else ok remaining) = ok remaining
  rw [ineligible]
  rfl

theorem reserve_eligible_decrements (remaining : Std.U32) (authorized : Bool)
    (eligible : core.action_eligible remaining authorized = ok true) :
    ∃ reserved,
      core.reserve_action remaining authorized = ok reserved ∧
      reserved.toNat + 1 = remaining.toNat := by
  have positive : remaining.toNat > 0 := (action_eligible_iff remaining authorized).1 eligible |>.1
  have authorized_true : authorized = true := (action_eligible_iff remaining authorized).1 eligible |>.2
  subst authorized
  have positive_bitvec : (0#u32 : Std.U32) < remaining := by
    change 0 < remaining.toNat
    exact positive
  have lower : 1 ≤ remaining.toNat := Nat.succ_le_of_lt positive
  refine ⟨BitVec.ofNat 32 (remaining.toNat - 1), ?_, sub_one_toNat_add remaining positive⟩
  change (do
    let b ← (if (0#u32 : Std.U32) < remaining then ok true else ok false)
    if b then remaining - 1#u32 else ok remaining) = _
  rw [if_pos positive_bitvec]
  change WebfoldModel.Std.checkedSub remaining 1#u32 = _
  exact checked_sub_one remaining lower

theorem reserve_never_exceeds (remaining : Std.U32) (authorized : Bool) :
    ∃ reserved,
      core.reserve_action remaining authorized = ok reserved ∧
      reserved.toNat ≤ remaining.toNat := by
  by_cases positive : (0#u32 : Std.U32) < remaining
  · cases authorized with
    | false => exact ⟨remaining, reserve_unauthorized_identity remaining, Nat.le_refl _⟩
    | true =>
      have eligible : core.action_eligible remaining true = ok true := by
        change (if (0#u32 : Std.U32) < remaining then ok true else ok false) = ok true
        rw [if_pos positive]
      obtain ⟨reserved, result_eq, plus_one⟩ :=
        reserve_eligible_decrements remaining true eligible
      have smaller : reserved.toNat < remaining.toNat := by
        have step : reserved.toNat < reserved.toNat + 1 := Nat.lt_succ_self _
        rw [plus_one] at step
        exact step
      exact ⟨reserved, result_eq, Nat.le_of_lt smaller⟩
  · have ineligible : core.action_eligible remaining authorized = ok false := by
      change (if (0#u32 : Std.U32) < remaining then ok authorized else ok false) = ok false
      rw [if_neg positive]
    exact ⟨remaining, reserve_ineligible_identity remaining authorized ineligible, Nat.le_refl _⟩

theorem reserve_strictly_decreases_when_eligible (remaining : Std.U32) (authorized : Bool)
    (eligible : core.action_eligible remaining authorized = ok true) :
    ∃ reserved,
      core.reserve_action remaining authorized = ok reserved ∧
      reserved.toNat < remaining.toNat := by
  obtain ⟨reserved, result_eq, plus_one⟩ := reserve_eligible_decrements remaining authorized eligible
  have smaller : reserved.toNat < remaining.toNat := by
    have step : reserved.toNat < reserved.toNat + 1 := Nat.lt_succ_self _
    rw [plus_one] at step
    exact step
  exact ⟨reserved, result_eq, smaller⟩

theorem acquisition_success_witness :
    ∃ remaining authorized,
      core.action_eligible remaining authorized = ok true := by
  exact ⟨1#u32, true, by rfl⟩

theorem acquisition_refusal_witness :
    ∃ remaining authorized,
      core.action_eligible remaining authorized = ok false := by
  exact ⟨0#u32, true, by rfl⟩

theorem select_strategy_total (kind : coordinator.ResponseKind)
    (capability : coordinator.RuntimeCapability) :
    ∃ selected, coordinator.select_strategy kind capability = ok selected := by
  cases kind <;> cases capability <;> exact ⟨_, rfl⟩

theorem select_clean_returns_markdown (capability : coordinator.RuntimeCapability) :
    coordinator.select_strategy coordinator.ResponseKind.Clean capability =
      ok coordinator.Strategy.ReturnMarkdown := by
  cases capability <;> rfl

theorem select_blocked_dom_navigation :
    coordinator.select_strategy coordinator.ResponseKind.Blocked
      coordinator.RuntimeCapability.DomNavigation = ok coordinator.Strategy.DomNavigation := by
  rfl

theorem select_empty_openapi_before_dom_navigation :
    coordinator.select_strategy coordinator.ResponseKind.Empty
      coordinator.RuntimeCapability.DomNavigation =
        ok coordinator.Strategy.OpenApiThenDomNavigation := by
  rfl

theorem select_blocked_conversion_refuses :
    coordinator.select_strategy coordinator.ResponseKind.Blocked
      coordinator.RuntimeCapability.ConversionOnly = ok coordinator.Strategy.RefuseBlocked := by
  rfl

theorem select_empty_conversion_preserves :
    coordinator.select_strategy coordinator.ResponseKind.Empty
      coordinator.RuntimeCapability.ConversionOnly = ok coordinator.Strategy.PreserveEmpty := by
  rfl

theorem select_conversion_only_blocks_navigation (kind : coordinator.ResponseKind) :
    coordinator.select_strategy kind coordinator.RuntimeCapability.ConversionOnly ≠
        ok coordinator.Strategy.DomNavigation ∧
      coordinator.select_strategy kind coordinator.RuntimeCapability.ConversionOnly ≠
        ok coordinator.Strategy.OpenApiThenDomNavigation := by
  cases kind with
  | Clean =>
    constructor
    · change ok coordinator.Strategy.ReturnMarkdown ≠ ok coordinator.Strategy.DomNavigation
      intro impossible
      cases impossible
    · change ok coordinator.Strategy.ReturnMarkdown ≠ ok coordinator.Strategy.OpenApiThenDomNavigation
      intro impossible
      cases impossible
  | Blocked =>
    constructor
    · change ok coordinator.Strategy.RefuseBlocked ≠ ok coordinator.Strategy.DomNavigation
      intro impossible
      cases impossible
    · change ok coordinator.Strategy.RefuseBlocked ≠ ok coordinator.Strategy.OpenApiThenDomNavigation
      intro impossible
      cases impossible
  | Empty =>
    constructor
    · change ok coordinator.Strategy.PreserveEmpty ≠ ok coordinator.Strategy.DomNavigation
      intro impossible
      cases impossible
    · change ok coordinator.Strategy.PreserveEmpty ≠ ok coordinator.Strategy.OpenApiThenDomNavigation
      intro impossible
      cases impossible

theorem selector_recovery_witness :
    ∃ kind capability,
      coordinator.select_strategy kind capability =
        ok coordinator.Strategy.OpenApiThenDomNavigation := by
  exact ⟨coordinator.ResponseKind.Empty, coordinator.RuntimeCapability.DomNavigation, rfl⟩

theorem selector_refusal_witness :
    ∃ kind capability,
      coordinator.select_strategy kind capability = ok coordinator.Strategy.RefuseBlocked := by
  exact ⟨coordinator.ResponseKind.Blocked, coordinator.RuntimeCapability.ConversionOnly, rfl⟩

/-!
The scalar frame-edge decision.

`frames::decide_edge_bounds` in `src/acquisition/frames.rs` is the whole depth and
loop decision the frame-edge guard makes. `proof/regen_extraction_state.sh`
extracts that function into `proof/AcquisitionStateMath.lean`, whose committed
body is the executing function's own translation, and closes its axiom cone. The
statements below are the contract of that body: which arm each input selects, that
the depth bound is read before the loop flags, that one arm is always selected, and
that every arm is reachable.

Unfolding the body is `rfl`, and its shape is the reading order of the generated
decision: the depth bound is the outer test and the two loop flags are the inner
ones. Every statement here unfolds the body with `simp only
[frames.decide_edge_bounds]` rather than through one shared equation, so a body
whose tests are reordered or dropped fails each statement by name instead of
failing a single private helper and leaving the rest to Lean's error recovery.
-/

/-- `Std.U64` is `BitVec 64` and its `LE`/`LT`/`GT` instances read `toNat`, so the
comparison the decision performs is the natural order on the represented depths.
This converts a depth-refused edge into the policy's stated bound. -/
private theorem depth_le_of_not_exceeded {depth max_depth : Std.U64}
    (not_exceeded : ¬ (depth > max_depth)) : depth ≤ max_depth := by
  change depth.toNat ≤ max_depth.toNat
  apply Nat.le_of_not_gt
  intro strict
  apply not_exceeded
  change max_depth.toNat < depth.toNat
  exact strict

/-- The converse: an edge at or under the policy's bound is not refused for depth. -/
private theorem not_exceeded_of_depth_le {depth max_depth : Std.U64}
    (within : depth ≤ max_depth) : ¬ (depth > max_depth) := by
  change max_depth.toNat < depth.toNat → False
  exact Nat.not_lt_of_ge within

/-- The depth bound of the contract, read as the comparison the decision performs. -/
private theorem exceeded_of_not_depth_le {depth max_depth : Std.U64}
    (over_bound : ¬ (depth ≤ max_depth)) : depth > max_depth := by
  change depth.toNat ≤ max_depth.toNat → False at over_bound
  change max_depth.toNat < depth.toNat
  exact Nat.lt_of_not_ge over_bound

/-- A refused edge is over the bound, stated as the negation of the contract's
`depth ≤ max_depth`. -/
private theorem not_depth_le_of_exceeded {depth max_depth : Std.U64}
    (exceeded : depth > max_depth) : ¬ (depth ≤ max_depth) := by
  change max_depth.toNat < depth.toNat at exceeded
  change depth.toNat ≤ max_depth.toNat → False
  exact Nat.not_le_of_gt exceeded

/-- **Admissible arm.** An edge is admitted exactly when it is within the policy's
depth bound and is neither its own parent nor already traversed. The right side is
the conjunction of the three conditions the extracted body tests, so this
equivalence is the guard's contract rather than a restatement of one branch. -/
theorem edge_admissible_iff (depth max_depth : Std.U64)
    (own_parent repeated : Bool) :
    frames.decide_edge_bounds depth max_depth own_parent repeated =
        ok frames.EdgeBound.Admissible ↔
      depth ≤ max_depth ∧ ¬ own_parent ∧ ¬ repeated := by
  constructor
  · intro admissible
    simp only [frames.decide_edge_bounds] at admissible
    by_cases exceeded : depth > max_depth
    · rw [if_pos exceeded] at admissible
      cases admissible
    · rw [if_neg exceeded] at admissible
      by_cases parent : own_parent
      · rw [if_pos parent] at admissible
        cases admissible
      · rw [if_neg parent] at admissible
        by_cases traversed : repeated
        · rw [if_pos traversed] at admissible
          cases admissible
        · rw [if_neg traversed] at admissible
          exact ⟨depth_le_of_not_exceeded exceeded, parent, traversed⟩
  · intro admissible
    obtain ⟨within, not_parent, not_traversed⟩ := admissible
    simp only [frames.decide_edge_bounds]
    rw [if_neg (not_exceeded_of_depth_le within), if_neg not_parent, if_neg not_traversed]

/-- **Depth refusal mapping.** The over-deep arm is selected exactly when the edge
nests deeper than the policy's bound; neither loop flag enters the selection. -/
theorem edge_depth_exceeded_iff (depth max_depth : Std.U64)
    (own_parent repeated : Bool) :
    frames.decide_edge_bounds depth max_depth own_parent repeated =
        ok frames.EdgeBound.DepthExceeded ↔
      ¬ (depth ≤ max_depth) := by
  constructor
  · intro exceeded
    simp only [frames.decide_edge_bounds] at exceeded
    by_cases deep : depth > max_depth
    · exact not_depth_le_of_exceeded deep
    · rw [if_neg deep] at exceeded
      by_cases parent : own_parent
      · rw [if_pos parent] at exceeded
        cases exceeded
      · rw [if_neg parent] at exceeded
        by_cases traversed : repeated
        · rw [if_pos traversed] at exceeded
          cases exceeded
        · rw [if_neg traversed] at exceeded
          cases exceeded
  · intro over_bound
    simp only [frames.decide_edge_bounds]
    rw [if_pos (exceeded_of_not_depth_le over_bound)]

/-- **Loop refusal mapping.** The loop arm is selected exactly when the edge is
within the depth bound and either forbidden-edge condition holds: its frame id is
its own parent, or that id was already traversed in this walk. -/
theorem edge_loop_iff (depth max_depth : Std.U64) (own_parent repeated : Bool) :
    frames.decide_edge_bounds depth max_depth own_parent repeated =
        ok frames.EdgeBound.Loop ↔
      depth ≤ max_depth ∧ (own_parent = true ∨ repeated = true) := by
  constructor
  · intro refused
    simp only [frames.decide_edge_bounds] at refused
    by_cases exceeded : depth > max_depth
    · rw [if_pos exceeded] at refused
      cases refused
    · rw [if_neg exceeded] at refused
      by_cases parent : own_parent
      · rw [if_pos parent] at refused
        exact ⟨depth_le_of_not_exceeded exceeded, Or.inl parent⟩
      · rw [if_neg parent] at refused
        by_cases traversed : repeated
        · rw [if_pos traversed] at refused
          exact ⟨depth_le_of_not_exceeded exceeded, Or.inr traversed⟩
        · rw [if_neg traversed] at refused
          cases refused
  · intro refused
    obtain ⟨within, condition⟩ := refused
    simp only [frames.decide_edge_bounds]
    rw [if_neg (not_exceeded_of_depth_le within)]
    cases condition with
    | inl parent => rw [if_pos parent]
    | inr traversed =>
      by_cases parent : own_parent
      · rw [if_pos parent]
      · rw [if_neg parent, if_pos traversed]

/-- Each forbidden-edge condition refuses on its own once the depth bound holds, so
neither refusal is shadowed by the other; these are the two arms of the mapping
above, in the direction the guard applies them. `own_parent` alone needs nothing
else, and `repeated` alone needs nothing else either, although the body reads
`own_parent` first. -/
theorem edge_loop_on_own_parent (depth max_depth : Std.U64) (own_parent repeated : Bool)
    (within : depth ≤ max_depth) (parent : own_parent = true) :
    frames.decide_edge_bounds depth max_depth own_parent repeated =
      ok frames.EdgeBound.Loop :=
  (edge_loop_iff depth max_depth own_parent repeated).2 ⟨within, Or.inl parent⟩

theorem edge_loop_on_repeated (depth max_depth : Std.U64) (own_parent repeated : Bool)
    (within : depth ≤ max_depth) (traversed : repeated = true) :
    frames.decide_edge_bounds depth max_depth own_parent repeated =
      ok frames.EdgeBound.Loop :=
  (edge_loop_iff depth max_depth own_parent repeated).2 ⟨within, Or.inr traversed⟩

/-- **Comparison order.** The depth bound is read before the loop flags: for every
pair of flag values an over-deep edge is refused as `DepthExceeded`, which is the
order `edge_admissible` applies to its `FrameRefusal`. An edge that is both over-deep
and cyclic therefore never reports a loop. -/
theorem edge_depth_bound_precedes_loop (depth max_depth : Std.U64)
    (own_parent repeated : Bool) (deep : depth > max_depth) :
    frames.decide_edge_bounds depth max_depth own_parent repeated =
      ok frames.EdgeBound.DepthExceeded := by
  simp only [frames.decide_edge_bounds]
  rw [if_pos deep]

/-- The complementary half of the order: a `Loop` report certifies that the depth
bound was read and held. -/
theorem edge_loop_reports_within_depth (depth max_depth : Std.U64)
    (own_parent repeated : Bool)
    (refused : frames.decide_edge_bounds depth max_depth own_parent repeated =
      ok frames.EdgeBound.Loop) :
    depth ≤ max_depth :=
  (edge_loop_iff depth max_depth own_parent repeated).1 refused |>.1

/-- The bound is inclusive: an edge whose depth equals the policy's bound is never
refused for depth, whatever its flags say. This is the statement a strict `>=`
comparison would fail. -/
theorem edge_depth_exceeded_at_bound_false (max_depth : Std.U64)
    (own_parent repeated : Bool) :
    frames.decide_edge_bounds max_depth max_depth own_parent repeated ≠
      ok frames.EdgeBound.DepthExceeded := by
  intro exceeded
  have not_le : ¬ (max_depth ≤ max_depth) :=
    (edge_depth_exceeded_iff max_depth max_depth own_parent repeated).1 exceeded
  exact not_le (Nat.le_refl _)

/-- **Totality.** The decision always selects exactly one of the three arms; it never
fails, and the selection is a named `EdgeBound`. -/
theorem edge_total (depth max_depth : Std.U64) (own_parent repeated : Bool) :
    frames.decide_edge_bounds depth max_depth own_parent repeated =
        ok frames.EdgeBound.Admissible ∨
      frames.decide_edge_bounds depth max_depth own_parent repeated =
        ok frames.EdgeBound.DepthExceeded ∨
      frames.decide_edge_bounds depth max_depth own_parent repeated =
        ok frames.EdgeBound.Loop := by
  simp only [frames.decide_edge_bounds]
  by_cases exceeded : depth > max_depth
  · rw [if_pos exceeded]
    exact Or.inr (Or.inl rfl)
  · rw [if_neg exceeded]
    by_cases parent : own_parent
    · rw [if_pos parent]
      exact Or.inr (Or.inr rfl)
    · rw [if_neg parent]
      by_cases traversed : repeated
      · rw [if_pos traversed]
        exact Or.inr (Or.inr rfl)
      · rw [if_neg traversed]
        exact Or.inl rfl

/-- **Reachable arms.** Every arm is inhabited, so the equivalences above are not
about unreachable branches: an admitted interior edge, an admitted edge exactly at
the bound, an over-deep edge, a self-parented edge, an already-traversed edge and an
edge that is both over-deep and cyclic all exist. -/
theorem edge_admissible_witness :
    ∃ depth max_depth own_parent repeated,
      frames.decide_edge_bounds depth max_depth own_parent repeated =
        ok frames.EdgeBound.Admissible :=
  ⟨3#u64, 8#u64, false, false, rfl⟩

theorem edge_admissible_at_bound_witness :
    ∃ max_depth own_parent repeated,
      frames.decide_edge_bounds max_depth max_depth own_parent repeated =
        ok frames.EdgeBound.Admissible :=
  ⟨8#u64, false, false, rfl⟩

theorem edge_depth_exceeded_witness :
    ∃ depth max_depth own_parent repeated,
      frames.decide_edge_bounds depth max_depth own_parent repeated =
        ok frames.EdgeBound.DepthExceeded :=
  ⟨9#u64, 8#u64, false, false, rfl⟩

theorem edge_loop_own_parent_witness :
    ∃ depth max_depth own_parent repeated,
      frames.decide_edge_bounds depth max_depth own_parent repeated =
        ok frames.EdgeBound.Loop :=
  ⟨1#u64, 8#u64, true, false, rfl⟩

theorem edge_loop_repeated_witness :
    ∃ depth max_depth own_parent repeated,
      frames.decide_edge_bounds depth max_depth own_parent repeated =
        ok frames.EdgeBound.Loop :=
  ⟨1#u64, 8#u64, false, true, rfl⟩

/-- Both forbidden-edge conditions hold on one edge and the arm it selects is the
depth refusal, so the two bounds are not merely separable. -/
theorem edge_over_depth_and_loop_witness :
    ∃ depth max_depth,
      frames.decide_edge_bounds depth max_depth true true =
        ok frames.EdgeBound.DepthExceeded :=
  ⟨9#u64, 8#u64, rfl⟩
end AcquisitionProofs
