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

/-! ## HTTP-date (RFC 9110 5.6.7) and freshness (RFC 9111 4.2)

An HTTP-date names an instant in one of three textual forms. The textual forms are
parsed by `src/http_cache/date.rs`; this section specifies the numeric decision the
parser makes once it has the fields: whether the fields name a real calendar instant,
which instant (Unix milliseconds), and which year an RFC 850 two-digit year denotes.
It then specifies the freshness arithmetic of RFC 9111 4.2 in milliseconds.

Scope notes, each a deliberate reading of the RFC text:
* The calendar is the proleptic Gregorian calendar (RFC 9110 5.6.7 defers to
  RFC 5322 3.3), with the Gregorian leap-year rule.
* `time-of-day` ranges over `00:00:00` to `23:59:60` (RFC 9110 5.6.7: "leap second").
  Like POSIX time, second 60 denotes the instant one second after second 59.
* Instants before 1970-01-01 are valid HTTP-dates but have no Unix-millisecond value;
  the field decision rejects them, and the freshness specification below says how a
  caller must treat such a value (an `Expires` is already expired; a `Date` must not be
  dropped, see `expiresAt`).
* Years above 9999 have no `4DIGIT` form, so no IMF-fixdate or asctime date carries
  one; an RFC 850 year is only resolved against a clock in years 1970 to 9999.
-/

/-! ### Axiom-free arithmetic

The core `Nat` division and subtraction lemmas carry `propext`; these are re-proved
from the definitions so that this file, and the refinement proofs that reuse them, stay
axiom-free. -/

namespace Arith

theorem sub_add_cancel : ∀ (n s : Nat), s ≤ n → n - s + s = n
  | _, 0, _ => rfl
  | 0, _ + 1, h => absurd h (Nat.not_succ_le_zero _)
  | n + 1, s + 1, h => by
      rw [Nat.succ_sub_succ, ← Nat.add_assoc, sub_add_cancel n s (Nat.le_of_succ_le_succ h)]

theorem add_sub_cancel : ∀ (a b : Nat), a + b - b = a
  | _, 0 => rfl
  | a, b + 1 => by rw [← Nat.add_assoc, Nat.succ_sub_succ]; exact add_sub_cancel a b

theorem sub_eq_zero_of_le : ∀ (a b : Nat), a ≤ b → a - b = 0
  | 0, b, _ => Nat.zero_sub b
  | _ + 1, 0, h => absurd h (Nat.not_succ_le_zero _)
  | a + 1, b + 1, h => by
      rw [Nat.succ_sub_succ]; exact sub_eq_zero_of_le a b (Nat.le_of_succ_le_succ h)

theorem succ_sub (a b : Nat) (h : b ≤ a) : a + 1 - b = a - b + 1 := by
  have e : a + 1 = a - b + 1 + b := by
    rw [Nat.add_right_comm, sub_add_cancel a b h]
  rw [e, add_sub_cancel]

theorem le_of_add_le_add_right : ∀ {a b : Nat} (c : Nat), a + c ≤ b + c → a ≤ b
  | _, _, 0, h => h
  | _, _, c + 1, h => le_of_add_le_add_right c (Nat.le_of_succ_le_succ h)

theorem sub_le_of_le_add {a b c : Nat} (h : a ≤ b + c) : a - c ≤ b := by
  cases Nat.le_total c a with
  | inl hca =>
      apply le_of_add_le_add_right c
      rw [sub_add_cancel a c hca]
      exact h
  | inr hac =>
      rw [sub_eq_zero_of_le a c hac]
      exact Nat.zero_le b

theorem go_div_mod (k : Nat) (hk : 0 < k) : ∀ (fuel x : Nat) (h₁ h₂ : x < fuel),
    k * Nat.div.go k hk fuel x h₁ + Nat.modCore.go k hk fuel x h₂ = x
  | 0, _, h, _ => absurd h (Nat.not_lt_zero _)
  | f + 1, x, h₁, h₂ => by
      rw [Nat.div.go.eq_def, Nat.modCore.go.eq_def]
      dsimp only
      by_cases hx : k ≤ x
      · rw [dif_pos hx, dif_pos hx, Nat.mul_succ, Nat.add_right_comm,
          go_div_mod k hk f (x - k) _ _]
        exact sub_add_cancel x k hx
      · rw [dif_neg hx, dif_neg hx, Nat.mul_zero, Nat.zero_add]

/-- Euclidean division, `Nat.div_add_mod` without `propext`. -/
theorem div_add_mod (n k : Nat) (hk : 0 < k) : k * (n / k) + n % k = n := by
  have hd : n / k = Nat.div.go k hk (n + 1) n (Nat.lt_succ_self n) := by
    show Nat.div n k = _
    rw [Nat.div.eq_def, dif_pos hk]
  cases n with
  | zero =>
      rw [hd, Nat.div.go.eq_def]
      dsimp only
      rw [dif_neg (Nat.not_le_of_gt hk), Nat.mul_zero]
      rfl
  | succ m =>
      by_cases hkn : k ≤ m + 1
      · have hm : (m + 1) % k = Nat.modCore.go k hk (m + 2) (m + 1) (Nat.lt_succ_self _) := by
          show Nat.mod (m + 1) k = _
          rw [Nat.mod.eq_def]
          show (if k ≤ m + 1 then Nat.modCore (m + 1) k else m + 1) = _
          rw [if_pos hkn, Nat.modCore.eq_def, dif_pos hk]
        rw [hd, hm]
        exact go_div_mod k hk _ _ _ _
      · have hm : (m + 1) % k = m + 1 := by
          show Nat.mod (m + 1) k = _
          rw [Nat.mod.eq_def]
          show (if k ≤ m + 1 then Nat.modCore (m + 1) k else m + 1) = _
          rw [if_neg hkn]
        rw [hd, hm, Nat.div.go.eq_def]
        dsimp only
        rw [dif_neg hkn, Nat.mul_zero, Nat.zero_add]

end Arith

/-! ### The calendar -/

/-- The Gregorian leap-year rule: every fourth year, except centuries not divisible
    by 400. -/
def isLeapYear (y : Nat) : Bool :=
  (y % 4 == 0 && y % 100 != 0) || y % 400 == 0

/-- Days in month `m` (1 = January) of year `y`; 0 when `m` names no month. -/
def monthLength (y : Nat) : Nat → Nat
  | 1 => 31
  | 2 => if isLeapYear y then 29 else 28
  | 3 => 31
  | 4 => 30
  | 5 => 31
  | 6 => 30
  | 7 => 31
  | 8 => 31
  | 9 => 30
  | 10 => 31
  | 11 => 30
  | 12 => 31
  | _ => 0

/-- Days in year `y`. -/
def yearLength (y : Nat) : Nat :=
  if isLeapYear y then 366 else 365

/-- Days from 1970-01-01 to 1 January of year `1970 + n`, one year at a time. -/
def daysToEpochYear : Nat → Nat
  | 0 => 0
  | n + 1 => daysToEpochYear n + yearLength (1970 + n)

/-- Days from 1970-01-01 to 1 January of year `y` (meaningful for `1970 ≤ y`). -/
def daysBeforeYear (y : Nat) : Nat :=
  daysToEpochYear (y - 1970)

/-- Days of year `y` before the first of month `m`, one month at a time. -/
def daysBeforeMonth (y : Nat) : Nat → Nat
  | 0 => 0
  | 1 => 0
  | m + 2 => daysBeforeMonth y (m + 1) + monthLength y (m + 1)

/-- The largest year with a `4DIGIT` form. -/
def maxYear : Nat := 9999

/-- Calendar fields naming a real day with a Unix-millisecond value. -/
def ValidDate (y m d : Nat) : Prop :=
  1970 ≤ y ∧ y ≤ maxYear ∧ 1 ≤ m ∧ m ≤ 12 ∧ 1 ≤ d ∧ d ≤ monthLength y m

instance (y m d : Nat) : Decidable (ValidDate y m d) :=
  inferInstanceAs (Decidable (1970 ≤ y ∧ y ≤ maxYear ∧ 1 ≤ m ∧ m ≤ 12 ∧ 1 ≤ d ∧
    d ≤ monthLength y m))

/-- RFC 9110 5.6.7 `time-of-day`: `00:00:00` to `23:59:60`. -/
def ValidTime (h mi s : Nat) : Prop :=
  h ≤ 23 ∧ mi ≤ 59 ∧ s ≤ 60

instance (h mi s : Nat) : Decidable (ValidTime h mi s) :=
  inferInstanceAs (Decidable (h ≤ 23 ∧ mi ≤ 59 ∧ s ≤ 60))

/-- Days from 1970-01-01 to `y`-`m`-`d`. -/
def daysFromCivil (y m d : Nat) : Nat :=
  daysBeforeYear y + daysBeforeMonth y m + (d - 1)

/-- The Unix-millisecond instant an HTTP-date's fields name, or `none` when they name
    no instant (or one before 1970 or after year 9999). -/
def httpDateMs (y m d h mi s : Nat) : Option Nat :=
  if ValidDate y m d ∧ ValidTime h mi s then
    some ((daysFromCivil y m d * 86400 + h * 3600 + mi * 60 + s) * 1000)
  else none

/-! ### The RFC 850 two-digit year

RFC 9110 5.6.7: "Recipients of a timestamp value in rfc850-date format, which uses a
two-digit year, MUST interpret a timestamp that appears to be more than 50 years in the
future as representing the most recent year in the past that had the same last two
digits." The resolved year is therefore the most recent year with those digits that is
not more than 50 years after the current year: the one year with those digits in the
window `now - 49 .. now + 50`. -/

/-- The year with last two digits `yy` in the window ending 50 years after `nowYear`. -/
def rfc850Year (nowYear yy : Nat) : Nat :=
  if yy ≤ (nowYear + 50) % 100 then 100 * ((nowYear + 50) / 100) + yy
  else 100 * ((nowYear + 50) / 100) + yy - 100

/-- `y` is the calendar year containing day `days` (days since 1970-01-01). -/
def IsCivilYear (y days : Nat) : Prop :=
  1970 ≤ y ∧ daysBeforeYear y ≤ days ∧ days < daysBeforeYear y + yearLength y

instance (y days : Nat) : Decidable (IsCivilYear y days) :=
  inferInstanceAs (Decidable (1970 ≤ y ∧ daysBeforeYear y ≤ days ∧
    days < daysBeforeYear y + yearLength y))

/-- The year an RFC 850 date with two-digit year `yy` denotes, at a clock whose day is
    `nowDays` and whose year the caller claims is `nowYear`. A claim that is not the
    civil year of `nowDays` resolves nothing. -/
def rfc850Resolve (yy nowYear nowDays : Nat) : Option Nat :=
  if yy ≤ 99 ∧ IsCivilYear nowYear nowDays ∧ nowYear ≤ maxYear then
    some (rfc850Year nowYear yy)
  else none

/-! ### Freshness (RFC 9111 4.2), in milliseconds

`now` is the instant the response was received. `date` is the parsed `Date` value
(`none` when absent or invalid: RFC 9110 6.6.1 lets the recipient use the receipt time);
`age` is the `Age` value. `maxAge` and `expires` are the first `max-age` directive and
the first `Expires` value (RFC 9111 4.2.1: with duplicates, the first occurrence is
used); an invalid `Expires` is an instant in the past (RFC 9111 5.3), represented by 0.
The request-to-response delay of 4.2.3 is not modelled: the age here is
`max(apparent_age, age_value)`. -/

/-- RFC 9111 4.2.3: the age of the response when it was received. -/
def responseAge (now : Nat) (date : Option Nat) (age : Nat) : Nat :=
  max (match date with | some d => now - d | none => 0) age

/-- RFC 9111 4.2.1: `max-age` wins; otherwise `Expires` minus `Date` (minus the receipt
    time when there is no `Date`); otherwise no explicit lifetime. -/
def freshnessLifetime (now : Nat) (maxAge expires date : Option Nat) : Option Nat :=
  match maxAge, expires with
  | some m, _ => some m
  | none, some e => some (e - date.getD now)
  | none, none => none

/-- The instant the response stops being fresh: fresh while
    `freshness_lifetime > current_age` (RFC 9111 4.2), where the current age grows from
    `responseAge` one millisecond per millisecond after `now`. -/
def expiresAt (now : Nat) (maxAge expires date : Option Nat) (age : Nat) : Option Nat :=
  (freshnessLifetime now maxAge expires date).map fun l => now + (l - responseAge now date age)

/-- A stored response must be validated unless the caller allows reuse and it has an
    expiry strictly after `now` (no heuristic freshness). -/
def isStale (expiry : Option Nat) (now : Nat) (force : Bool) : Bool :=
  force || match expiry with
    | none => true
    | some e => decide (e ≤ now)

/-! ### What is impossible: calendar -/

/-- The leap-year rule on its defining cases. -/
theorem leap_year_rule :
    isLeapYear 2000 = true ∧ isLeapYear 1900 = false ∧ isLeapYear 2024 = true ∧
      isLeapYear 2026 = false ∧ isLeapYear 2100 = false :=
  ⟨rfl, rfl, rfl, rfl, rfl⟩

theorem monthLength_le_31 (y : Nat) : ∀ m, monthLength y m ≤ 31
  | 0 => Nat.zero_le _
  | 1 => Nat.le_refl _
  | 2 => by
      show (if isLeapYear y then 29 else 28) ≤ 31
      cases isLeapYear y
      · exact (by decide : 28 ≤ 31)
      · exact (by decide : 29 ≤ 31)
  | 3 => Nat.le_refl _
  | 4 => (by decide : 30 ≤ 31)
  | 5 => Nat.le_refl _
  | 6 => (by decide : 30 ≤ 31)
  | 7 => Nat.le_refl _
  | 8 => Nat.le_refl _
  | 9 => (by decide : 30 ≤ 31)
  | 10 => Nat.le_refl _
  | 11 => (by decide : 30 ≤ 31)
  | 12 => Nat.le_refl _
  | _ + 13 => Nat.zero_le _

theorem monthLength_pos (y : Nat) : ∀ m, 1 ≤ m → m ≤ 12 → 1 ≤ monthLength y m
  | 0, h, _ => absurd h (by decide)
  | 1, _, _ => (by decide : 1 ≤ 31)
  | 2, _, _ => by
      show 1 ≤ (if isLeapYear y then 29 else 28)
      cases isLeapYear y
      · exact (by decide : 1 ≤ 28)
      · exact (by decide : 1 ≤ 29)
  | 3, _, _ => (by decide : 1 ≤ 31)
  | 4, _, _ => (by decide : 1 ≤ 30)
  | 5, _, _ => (by decide : 1 ≤ 31)
  | 6, _, _ => (by decide : 1 ≤ 30)
  | 7, _, _ => (by decide : 1 ≤ 31)
  | 8, _, _ => (by decide : 1 ≤ 31)
  | 9, _, _ => (by decide : 1 ≤ 30)
  | 10, _, _ => (by decide : 1 ≤ 31)
  | 11, _, _ => (by decide : 1 ≤ 30)
  | 12, _, _ => (by decide : 1 ≤ 31)
  | m + 13, _, h => absurd h (Nat.not_le_of_gt (Nat.lt_of_lt_of_le (by decide : 12 < 13)
      (Nat.le_add_left 13 m)))

private theorem httpDateMs_valid {y m d h mi s v : Nat} (hv : httpDateMs y m d h mi s = some v) :
    ValidDate y m d ∧ ValidTime h mi s := by
  unfold httpDateMs at hv
  by_cases c : ValidDate y m d ∧ ValidTime h mi s
  · exact c
  · rw [if_neg c] at hv; cases hv

/-- No instant comes from a month outside January to December. -/
theorem http_date_rejects_bad_month (y m d h mi s : Nat) (hm : m = 0 ∨ 12 < m) :
    httpDateMs y m d h mi s = none := by
  cases hv : httpDateMs y m d h mi s with
  | none => rfl
  | some v =>
      have ⟨⟨_, _, h1, h12, _⟩, _⟩ := httpDateMs_valid hv
      cases hm with
      | inl h0 => rw [h0] at h1; exact absurd h1 (by decide)
      | inr h13 => exact absurd h12 (Nat.not_le_of_gt h13)

/-- No instant comes from day 0 or a day past the end of its month (31 February, 31
    April, 29 February of a common year). -/
theorem http_date_rejects_bad_day (y m d h mi s : Nat) (hd : d = 0 ∨ monthLength y m < d) :
    httpDateMs y m d h mi s = none := by
  cases hv : httpDateMs y m d h mi s with
  | none => rfl
  | some v =>
      have ⟨⟨_, _, _, _, h1, hle⟩, _⟩ := httpDateMs_valid hv
      cases hd with
      | inl h0 => rw [h0] at h1; exact absurd h1 (by decide)
      | inr hgt => exact absurd hle (Nat.not_le_of_gt hgt)

/-- No instant comes from hour 24 or later, minute 60 or later, or second 61 or later. -/
theorem http_date_rejects_bad_time (y m d h mi s : Nat) (ht : 23 < h ∨ 59 < mi ∨ 60 < s) :
    httpDateMs y m d h mi s = none := by
  cases hv : httpDateMs y m d h mi s with
  | none => rfl
  | some v =>
      have ⟨_, hh, hmi, hs⟩ := httpDateMs_valid hv
      cases ht with
      | inl a => exact absurd hh (Nat.not_le_of_gt a)
      | inr b =>
          cases b with
          | inl a => exact absurd hmi (Nat.not_le_of_gt a)
          | inr a => exact absurd hs (Nat.not_le_of_gt a)

/-- No Unix-millisecond instant comes from a year before 1970. -/
theorem http_date_rejects_pre_epoch (y m d h mi s : Nat) (hy : y < 1970) :
    httpDateMs y m d h mi s = none := by
  cases hv : httpDateMs y m d h mi s with
  | none => rfl
  | some v =>
      have ⟨⟨h1970, _⟩, _⟩ := httpDateMs_valid hv
      exact absurd h1970 (Nat.not_le_of_gt hy)

/-- 29 February names an instant only in a leap year. -/
theorem http_date_feb29_needs_leap_year (y h mi s v : Nat)
    (hv : httpDateMs y 2 29 h mi s = some v) : isLeapYear y = true := by
  have ⟨⟨_, _, _, _, _, hle⟩, _⟩ := httpDateMs_valid hv
  revert hle
  show 29 ≤ (if isLeapYear y then 29 else 28) → isLeapYear y = true
  cases isLeapYear y
  · intro hle; exact absurd hle (by decide)
  · intro _; rfl

/-- Every accepted date is a real calendar day and every accepted time a real
    time-of-day, and the instant is the one the fields name. -/
theorem http_date_some_iff (y m d h mi s v : Nat) :
    httpDateMs y m d h mi s = some v ↔ ValidDate y m d ∧ ValidTime h mi s ∧
      v = (daysFromCivil y m d * 86400 + h * 3600 + mi * 60 + s) * 1000 := by
  constructor
  · intro hv
    have hval := httpDateMs_valid hv
    unfold httpDateMs at hv
    rw [if_pos hval] at hv
    exact ⟨hval.1, hval.2, (Option.some.inj hv).symm⟩
  · intro ⟨hd, ht, hv⟩
    unfold httpDateMs
    rw [if_pos ⟨hd, ht⟩, hv]

/-- RFC 9110 5.6.7's example instant, the epoch, and the calendar's edge cases. -/
theorem http_date_examples :
    httpDateMs 1994 11 6 8 49 37 = some 784111777000 ∧
    httpDateMs 1970 1 1 0 0 0 = some 0 ∧
    httpDateMs 2015 10 21 7 28 0 = some 1445412480000 ∧
    httpDateMs 2000 2 29 0 0 0 = some 951782400000 ∧
    httpDateMs 2100 2 29 0 0 0 = none ∧
    httpDateMs 1994 2 31 8 49 37 = none ∧
    httpDateMs 1969 12 31 23 59 59 = none ∧
    httpDateMs 2016 12 31 23 59 60 = some 1483228800000 :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl, rfl, rfl⟩

/-! ### What the day count is: consecutive days are consecutive integers

With `daysFromCivil 1970 1 1 = 0`, these three steps determine `daysFromCivil` on every
valid date, so the day count is the calendar's and nothing else. -/

theorem days_epoch : daysFromCivil 1970 1 1 = 0 := rfl

theorem days_next_day (y m d : Nat) (hd : 1 ≤ d) :
    daysFromCivil y m (d + 1) = daysFromCivil y m d + 1 := by
  unfold daysFromCivil
  rw [Arith.add_sub_cancel, Nat.add_assoc (daysBeforeYear y + daysBeforeMonth y m) (d - 1) 1,
    Arith.sub_add_cancel d 1 hd]

theorem days_next_month (y m : Nat) (hm1 : 1 ≤ m) (hm2 : m < 12) :
    daysFromCivil y (m + 1) 1 = daysFromCivil y m (monthLength y m) + 1 := by
  have hpos := monthLength_pos y m hm1 (Nat.le_of_lt hm2)
  cases m with
  | zero => exact absurd hm1 (by decide)
  | succ k =>
      unfold daysFromCivil
      show daysBeforeYear y + (daysBeforeMonth y (k + 1) + monthLength y (k + 1)) + 0 = _
      rw [Nat.add_zero, Nat.add_assoc, Nat.add_assoc,
        Arith.sub_add_cancel _ 1 hpos]

theorem daysBeforeMonth_dec (y : Nat) : daysBeforeMonth y 12 + 31 = yearLength y := by
  have e : daysBeforeMonth y 12 = 0 + monthLength y 1 + monthLength y 2 + monthLength y 3 +
      monthLength y 4 + monthLength y 5 + monthLength y 6 + monthLength y 7 +
      monthLength y 8 + monthLength y 9 + monthLength y 10 + monthLength y 11 := rfl
  have h2 : monthLength y 2 = if isLeapYear y then 29 else 28 := rfl
  rw [e, h2]
  unfold yearLength
  cases isLeapYear y <;> rfl

theorem daysBeforeYear_succ (y : Nat) (hy : 1970 ≤ y) :
    daysBeforeYear (y + 1) = daysBeforeYear y + yearLength y := by
  unfold daysBeforeYear
  rw [Arith.succ_sub y 1970 hy]
  show daysToEpochYear (y - 1970) + yearLength (1970 + (y - 1970)) = _
  rw [Nat.add_comm 1970 (y - 1970), Arith.sub_add_cancel y 1970 hy]

theorem days_next_year (y : Nat) (hy : 1970 ≤ y) :
    daysFromCivil (y + 1) 1 1 = daysFromCivil y 12 31 + 1 := by
  have a : daysBeforeMonth (y + 1) 1 = 0 := rfl
  have b : (1 : Nat) - 1 = 0 := rfl
  have c : (31 : Nat) - 1 + 1 = 31 := rfl
  unfold daysFromCivil
  rw [a, b, Nat.add_zero, Nat.add_zero, daysBeforeYear_succ y hy, ← daysBeforeMonth_dec y,
    Nat.add_assoc (daysBeforeYear y + daysBeforeMonth y 12) (31 - 1) 1, c, Nat.add_assoc]

theorem daysBeforeYear_mono (y : Nat) (hy : 1970 ≤ y) :
    ∀ j, daysBeforeYear y ≤ daysBeforeYear (y + j)
  | 0 => Nat.le_refl _
  | j + 1 => by
      show daysBeforeYear y ≤ daysBeforeYear (y + j + 1)
      rw [daysBeforeYear_succ (y + j) (Nat.le_trans hy (Nat.le_add_right y j))]
      exact Nat.le_trans (daysBeforeYear_mono y hy j) (Nat.le_add_right _ _)

private theorem civil_year_lt_absurd {y y' d : Nat} (h : IsCivilYear y d)
    (h' : IsCivilYear y' d) (hlt : y < y') : False := by
  have ⟨j, hj⟩ := Nat.le.dest hlt
  have hmono := daysBeforeYear_mono (y + 1) (Nat.le_succ_of_le h.1) j
  rw [hj, daysBeforeYear_succ y h.1] at hmono
  exact Nat.lt_irrefl d (Nat.lt_of_lt_of_le h.2.2 (Nat.le_trans hmono h'.2.1))

/-- A day lies in at most one calendar year, so a claimed current year is either the
    true one or rejected. -/
theorem civil_year_unique (y y' d : Nat) (h : IsCivilYear y d) (h' : IsCivilYear y' d) :
    y = y' := by
  cases Nat.lt_or_ge y y' with
  | inl hlt => exact absurd (civil_year_lt_absurd h h' hlt) id
  | inr hge =>
      cases Nat.eq_or_lt_of_le hge with
      | inl heq => exact heq.symm
      | inr hlt => exact absurd (civil_year_lt_absurd h' h hlt) id

/-! ### What is impossible: the two-digit year -/

private theorem window_shape (top q r yy : Nat) (hdm : 100 * q + r = top) (hr : r < 100)
    (hyy : yy ≤ 99) (htop : 100 ≤ top) :
    ∃ j, (if yy ≤ r then 100 * q + yy else 100 * q + yy - 100) = 100 * j + yy ∧
      100 * j + yy ≤ top ∧ top < 100 * j + yy + 100 := by
  subst hdm
  by_cases c : yy ≤ r
  · rw [if_pos c]
    refine ⟨q, rfl, Nat.add_le_add_left c _, ?_⟩
    rw [Nat.add_assoc]
    exact Nat.add_lt_add_left (Nat.lt_of_lt_of_le hr (Nat.le_add_left 100 yy)) _
  · rw [if_neg c]
    have hlt : r < yy := Nat.gt_of_not_le c
    cases q with
    | zero =>
        rw [Nat.mul_zero, Nat.zero_add] at htop
        exact absurd (Nat.lt_of_lt_of_le hr htop) (Nat.lt_irrefl _)
    | succ q =>
        have e : 100 * (q + 1) + yy - 100 = 100 * q + yy := by
          rw [Nat.mul_succ, Nat.add_right_comm, Arith.add_sub_cancel]
        refine ⟨q, e, ?_, ?_⟩
        · rw [Nat.mul_succ, Nat.add_assoc]
          exact Nat.add_le_add_left
            (Nat.le_trans (Nat.le_trans hyy (by decide)) (Nat.le_add_right 100 r)) _
        · rw [Nat.mul_succ, Nat.add_assoc, Nat.add_assoc, Nat.add_comm yy 100]
          exact Nat.add_lt_add_left (Nat.add_lt_add_left hlt 100) _

private theorem rfc850Year_shape (now yy : Nat) (hyy : yy ≤ 99) (hnow : 50 ≤ now) :
    ∃ j, rfc850Year now yy = 100 * j + yy ∧ 100 * j + yy ≤ now + 50 ∧
      now + 50 < 100 * j + yy + 100 :=
  window_shape (now + 50) ((now + 50) / 100) ((now + 50) % 100) yy
    (Arith.div_add_mod (now + 50) 100 (by decide)) (Nat.mod_lt _ (by decide)) hyy
    (Nat.add_le_add_right hnow 50)

/-- The resolved year ends in the two digits that were written. -/
theorem rfc850_year_digits (now yy : Nat) (hyy : yy ≤ 99) (hnow : 50 ≤ now) :
    ∃ k, rfc850Year now yy = 100 * k + yy :=
  let ⟨j, e, _, _⟩ := rfc850Year_shape now yy hyy hnow
  ⟨j, e⟩

/-- The resolved year is never more than 50 years in the future of now. -/
theorem rfc850_year_not_far_future (now yy : Nat) (hyy : yy ≤ 99) (hnow : 50 ≤ now) :
    rfc850Year now yy ≤ now + 50 :=
  let ⟨_, e, hle, _⟩ := rfc850Year_shape now yy hyy hnow
  e ▸ hle

/-- The resolved year is never 50 or more years in the past of now. -/
theorem rfc850_year_within_century (now yy : Nat) (hyy : yy ≤ 99) (hnow : 50 ≤ now) :
    now + 50 < rfc850Year now yy + 100 :=
  let ⟨_, e, _, hlt⟩ := rfc850Year_shape now yy hyy hnow
  e ▸ hlt

/-- The resolved year is the most recent year with those digits that is not more than
    50 years in the future: every such year is at most it. -/
theorem rfc850_year_most_recent (now yy k : Nat) (hyy : yy ≤ 99) (hnow : 50 ≤ now)
    (hk : 100 * k + yy ≤ now + 50) : 100 * k + yy ≤ rfc850Year now yy := by
  have ⟨j, e, _, hlt⟩ := rfc850Year_shape now yy hyy hnow
  rw [e]
  cases Nat.lt_or_ge j k with
  | inl hjk =>
      have h1 : 100 * (j + 1) ≤ 100 * k := Nat.mul_le_mul_left 100 hjk
      rw [Nat.mul_succ] at h1
      have h2 : 100 * j + 100 + yy ≤ 100 * k + yy := Nat.add_le_add_right h1 yy
      rw [Nat.add_right_comm] at h2
      exact absurd (Nat.lt_of_lt_of_le hlt (Nat.le_trans h2 hk)) (Nat.lt_irrefl _)
  | inr hkj => exact Nat.add_le_add_right (Nat.mul_le_mul_left 100 hkj) yy

/-- There is exactly one year with those digits in the window, and it is the resolved
    one. -/
theorem rfc850_year_unique (now yy k : Nat) (hyy : yy ≤ 99) (hnow : 50 ≤ now)
    (hle : 100 * k + yy ≤ now + 50) (hlt : now + 50 < 100 * k + yy + 100) :
    rfc850Year now yy = 100 * k + yy := by
  have ⟨j, e, hle', _⟩ := rfc850Year_shape now yy hyy hnow
  have upper := rfc850_year_most_recent now yy k hyy hnow hle
  rw [e] at upper ⊢
  apply Nat.le_antisymm _ upper
  cases Nat.lt_or_ge k j with
  | inl hkj =>
      have h1 : 100 * (k + 1) ≤ 100 * j := Nat.mul_le_mul_left 100 hkj
      rw [Nat.mul_succ] at h1
      have h2 : 100 * k + 100 + yy ≤ 100 * j + yy := Nat.add_le_add_right h1 yy
      rw [Nat.add_right_comm] at h2
      exact absurd (Nat.lt_of_lt_of_le hlt (Nat.le_trans h2 hle')) (Nat.lt_irrefl _)
  | inr hjk => exact Nat.add_le_add_right (Nat.mul_le_mul_left 100 hjk) yy

/-- The window at work. Under a 2026 clock `94` is 1994, `76` is 2076 and `77` (2077
    would be 51 years ahead) is 1977; under a 2030 clock `77` is 2077; under a 2090 clock
    `10` is 2110, not 2010, and under a 2050 clock `00` is 2100. -/
theorem rfc850_year_examples :
    rfc850Year 2026 94 = 1994 ∧ rfc850Year 2026 76 = 2076 ∧ rfc850Year 2026 77 = 1977 ∧
    rfc850Year 2030 77 = 2077 ∧ rfc850Year 2090 10 = 2110 ∧ rfc850Year 2050 0 = 2100 :=
  ⟨rfl, rfl, rfl, rfl, rfl, rfl⟩

private theorem rfc850Resolve_some {yy ny nd y : Nat} (h : rfc850Resolve yy ny nd = some y) :
    (yy ≤ 99 ∧ IsCivilYear ny nd ∧ ny ≤ maxYear) ∧ rfc850Year ny yy = y := by
  unfold rfc850Resolve at h
  by_cases c : yy ≤ 99 ∧ IsCivilYear ny nd ∧ ny ≤ maxYear
  · rw [if_pos c] at h; exact ⟨c, Option.some.inj h⟩
  · rw [if_neg c] at h; cases h

/-- A resolved RFC 850 year comes only from a true current year, ends in the written
    digits, is never more than 50 years in the future, and is the most recent such
    year. -/
theorem rfc850_resolve_window (yy ny nd y : Nat) (h : rfc850Resolve yy ny nd = some y) :
    IsCivilYear ny nd ∧ (∃ k, y = 100 * k + yy) ∧ y ≤ ny + 50 ∧
      (∀ k, 100 * k + yy ≤ ny + 50 → 100 * k + yy ≤ y) := by
  have ⟨⟨hyy, hciv, _⟩, e⟩ := rfc850Resolve_some h
  have hnow : 50 ≤ ny := Nat.le_trans (by decide) hciv.1
  rw [← e]
  exact ⟨hciv, rfc850_year_digits ny yy hyy hnow, rfc850_year_not_far_future ny yy hyy hnow,
    fun k hk => rfc850_year_most_recent ny yy k hyy hnow hk⟩

/-- Two digits that are not two digits resolve nothing. -/
theorem rfc850_resolve_rejects_bad_digits (yy ny nd : Nat) (h : 99 < yy) :
    rfc850Resolve yy ny nd = none := by
  unfold rfc850Resolve
  exact if_neg (fun c => Nat.not_le_of_gt h c.1)

/-- A claimed current year that is not the civil year of the clock resolves nothing. -/
theorem rfc850_resolve_rejects_wrong_year (yy ny nd : Nat) (h : ¬ IsCivilYear ny nd) :
    rfc850Resolve yy ny nd = none := by
  unfold rfc850Resolve
  exact if_neg (fun c => h c.2.1)

/-! ### What is impossible: freshness -/

/-- No response stays fresh for longer than its freshness lifetime after receipt. -/
theorem expiry_within_lifetime (now age : Nat) (maxAge expires date : Option Nat) (x : Nat)
    (h : expiresAt now maxAge expires date age = some x) :
    ∃ l, freshnessLifetime now maxAge expires date = some l ∧ x ≤ now + l := by
  unfold expiresAt at h
  cases hl : freshnessLifetime now maxAge expires date with
  | none => rw [hl] at h; cases h
  | some l =>
      rw [hl] at h
      refine ⟨l, rfl, ?_⟩
      rw [← Option.some.inj h]
      exact Nat.add_le_add_left (Nat.sub_le l _) now

/-- A response at least as old as its lifetime is stale on receipt. -/
theorem expiry_old_response_stale (now age : Nat) (maxAge expires date : Option Nat) (l : Nat)
    (hl : freshnessLifetime now maxAge expires date = some l)
    (hold : l ≤ responseAge now date age) :
    expiresAt now maxAge expires date age = some now := by
  unfold expiresAt
  rw [hl]
  show some (now + (l - responseAge now date age)) = some now
  rw [Arith.sub_eq_zero_of_le _ _ hold]
  rfl

/-- `max-age` overrides `Expires` (RFC 9111 5.3). -/
theorem expiry_max_age_overrides_expires (now age m : Nat) (e e' date : Option Nat) :
    expiresAt now (some m) e date age = expiresAt now (some m) e' date age := rfl

/-- An invalid `Expires` (represented as 0) is already expired (RFC 9111 5.3). -/
theorem expiry_invalid_expires_expired (now age : Nat) (date : Option Nat) :
    expiresAt now none (some 0) date age = some now := by
  show some (now + (0 - date.getD now - responseAge now date age)) = some now
  rw [Nat.zero_sub, Nat.zero_sub]
  rfl

/-- `Expires` is relative to `Date`, and `Age` counts against it: a response dated
    10 s before receipt, expiring 60 s after its `Date`, with `Age: 20`, has 40 s left
    (not the 50 s an absolute reading of `Expires` would give). -/
theorem expiry_expires_counts_age :
    expiresAt 100000 none (some 150000) (some 90000) 20000 = some 140000 := rfl

/-- Without an explicit lifetime nothing is fresh (the cache has no heuristic
    freshness), and a forced validation is always stale. -/
theorem stale_without_lifetime (now : Nat) (force : Bool) : isStale none now force = true := by
  cases force <;> rfl

theorem stale_when_forced (e : Option Nat) (now : Nat) : isStale e now true = true := rfl

end MoliSpec
