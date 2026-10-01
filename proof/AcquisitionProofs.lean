import AcquisitionMath

open WebfoldModel WebfoldModel.Std Result
open webfold_acquisition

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

end AcquisitionProofs
