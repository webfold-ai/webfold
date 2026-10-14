/-!
# Specifications for the moli-ported decision kernels

Each section states, in plain Lean over `Nat`, what the shipped Rust must do and what it
must never do. The specifications are written first and are not edited to fit the code:
`MoliProofs.lean` proves that the Aeneas extraction of `proof/extract_algebra.rs`
(which production calls through `src/html_extract.rs`) refines them.

No section imports the extraction, so a specification cannot be weakened by the code it
judges.
-/

namespace MoliSpec

/-! ## Robots exclusion (RFC 9309) -/

/-- What one robots.txt fetch produced. -/
inductive RobotsOutcome where
  /-- An HTTP response with this status code. -/
  | response (status : Nat)
  /-- No definitive answer: DNS, connect, TLS or timeout failure, or a refused destination. -/
  | unreachable
  /-- More redirects than the protocol allows. -/
  | redirectLimit
  deriving DecidableEq

/-- What the outcome permits on its origin. -/
inductive RobotsVerdict where
  /-- 2xx: the parsed rules decide. -/
  | rules
  /-- 4xx: nothing is restricted. -/
  | allowAll
  /-- Everything else: nothing may be fetched. -/
  | disallowAll
  deriving DecidableEq

/-- RFC 9309 2.3.1.1 (2xx), 2.3.1.3 (4xx), 2.3.1.4 (5xx and unreachable). A redirect
    chain past the limit is treated as unreachable, the stricter reading of 2.3.1.2. -/
def robotsVerdict : RobotsOutcome → RobotsVerdict
  | .response s =>
      if 200 ≤ s ∧ s ≤ 299 then .rules
      else if 400 ≤ s ∧ s ≤ 499 then .allowAll
      else .disallowAll
  | .unreachable => .disallowAll
  | .redirectLimit => .disallowAll

/-- A stored outcome may be reused only while the clock has not moved backwards and less
    than the lifetime has passed (RFC 9309 2.4). -/
def robotsReusable (stored now ttl : Nat) : Prop :=
  stored ≤ now ∧ now < stored + ttl

instance (stored now ttl : Nat) : Decidable (robotsReusable stored now ttl) := by
  unfold robotsReusable; exact inferInstance

/-! ### What is impossible -/

/-- A server error (or any status from 500 up) never permits a fetch. -/
theorem robots_server_error_disallows (s : Nat) (h1 : 500 ≤ s) :
    robotsVerdict (.response s) = .disallowAll := by
  have hr : ¬ (200 ≤ s ∧ s ≤ 299) := fun h => absurd (Nat.le_trans h1 h.2) (by decide)
  have ha : ¬ (400 ≤ s ∧ s ≤ 499) := fun h => absurd (Nat.le_trans h1 h.2) (by decide)
  show (if 200 ≤ s ∧ s ≤ 299 then RobotsVerdict.rules
        else if 400 ≤ s ∧ s ≤ 499 then RobotsVerdict.allowAll else RobotsVerdict.disallowAll) = _
  rw [if_neg hr, if_neg ha]

/-- No answer never permits a fetch. -/
theorem robots_unreachable_disallows :
    robotsVerdict .unreachable = .disallowAll := rfl

/-- Unrestricted access comes only from a 4xx response. -/
theorem robots_allow_all_only_from_4xx (o : RobotsOutcome) (h : robotsVerdict o = .allowAll) :
    ∃ s, o = .response s ∧ 400 ≤ s ∧ s ≤ 499 := by
  cases o with
  | response s =>
      change (if 200 ≤ s ∧ s ≤ 299 then RobotsVerdict.rules
        else if 400 ≤ s ∧ s ≤ 499 then RobotsVerdict.allowAll else RobotsVerdict.disallowAll)
        = .allowAll at h
      by_cases hr : 200 ≤ s ∧ s ≤ 299
      · rw [if_pos hr] at h; cases h
      · by_cases ha : 400 ≤ s ∧ s ≤ 499
        · exact ⟨s, rfl, ha⟩
        · rw [if_neg hr, if_neg ha] at h; cases h
  | unreachable => cases h
  | redirectLimit => cases h

/-- Rules are consulted only for a 2xx response. -/
theorem robots_rules_only_from_2xx (o : RobotsOutcome) (h : robotsVerdict o = .rules) :
    ∃ s, o = .response s ∧ 200 ≤ s ∧ s ≤ 299 := by
  cases o with
  | response s =>
      change (if 200 ≤ s ∧ s ≤ 299 then RobotsVerdict.rules
        else if 400 ≤ s ∧ s ≤ 499 then RobotsVerdict.allowAll else RobotsVerdict.disallowAll)
        = .rules at h
      by_cases hr : 200 ≤ s ∧ s ≤ 299
      · exact ⟨s, rfl, hr⟩
      · by_cases ha : 400 ≤ s ∧ s ≤ 499
        · rw [if_neg hr, if_pos ha] at h; cases h
        · rw [if_neg hr, if_neg ha] at h; cases h
  | unreachable => cases h
  | redirectLimit => cases h

/-- No stored outcome outlives its lifetime. -/
theorem robots_never_reused_past_ttl (stored now ttl : Nat) (h : stored + ttl ≤ now) :
    ¬ robotsReusable stored now ttl := by
  intro ⟨_, hlt⟩
  exact Nat.lt_irrefl now (Nat.lt_of_lt_of_le hlt h)

/-- A clock that ran backwards never revives an entry. -/
theorem robots_backwards_clock_not_reused (stored now ttl : Nat) (h : now < stored) :
    ¬ robotsReusable stored now ttl := by
  intro ⟨hle, _⟩
  exact Nat.lt_irrefl now (Nat.lt_of_lt_of_le h hle)

end MoliSpec
