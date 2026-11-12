import BigIntGen
import BigIntVal
import BigIntBasic
import BigIntShift
import BigIntKnuth
import BigIntQhat
open Aeneas Aeneas.Std Result ControlFlow

/-!
# Knuth algorithm D, main loop

`divrem_loop_loop_spec` / `divrem_loop_spec`: with a normalised divisor `v` (`n >= 2` limbs, top limb
`>= 2^31`) and a dividend `u` of `m+n+1` limbs with `val u < V * 2^(32 (m+1))`, the loop returns
`(q, u')` with `val u = val q * V + val u'`, `val u' < V`. Each iteration is built from the proved
`qhat_estimate_spec`, `mul_sub_spec` and `add_back_spec`; the borrow is pinned by the fact that the
limbs above the window stay zero (`val_lt_of_high_zero`).
-/

namespace webfold_bigint

theorem pow32_succ (a : Nat) : 2 ^ (32 * (a + 1)) = 2 ^ (32 * a) * 2 ^ 32 := by
  rw [Nat.mul_add, pow_add]

theorem idx_eq1 (j1 n : Nat) : j1 + n + 1 = j1 + (n + 1) := by omega
theorem idx_eq2 (j1 n : Nat) : n + (j1 + 1) = j1 + n + 1 := by omega

theorem pow32_add (a b : Nat) : 2 ^ (32 * (a + b)) = 2 ^ (32 * a) * 2 ^ (32 * b) := by
  rw [Nat.mul_add, pow_add]

/-- Arithmetic of one Knuth D iteration in the two cases (`X = V * 2^(32 j)`, `BN = 2^(32 (j+n+1))`). -/
theorem iter_nat (T X BN qs : Nat) (hqs1 : qs * X ≤ T) (hqs2 : T < (qs + 1) * X) :
    (∀ qhat u2, qs ≤ qhat → qhat ≤ qs + 1 → u2 + qhat * X = T → qhat = qs ∧ u2 + qs * X = T) ∧
    (∀ qhat u2 u3 f, qs ≤ qhat → qhat ≤ qs + 1 → u2 + qhat * X = T + BN → u2 < BN → f ≤ 1 →
      u3 + BN * f = u2 + X → u3 < BN → qhat = qs + 1 ∧ f = 1 ∧ u3 + qs * X = T) := by
  constructor
  · intro qhat u2 h1 h2 h3
    have : qhat = qs := by
      by_contra hne
      have : qhat = qs + 1 := by omega
      subst this
      nlinarith
    subst this
    exact ⟨rfl, h3⟩
  · intro qhat u2 u3 f h1 h2 h3 h4 h5 h6 h7
    have hq : qhat = qs + 1 := by
      by_contra hne
      have : qhat = qs := by omega
      subst this
      omega
    subst hq
    have hf : f = 1 := by
      by_contra hne
      have : f = 0 := by omega
      subst this
      nlinarith
    subst hf
    refine ⟨rfl, rfl, ?_⟩
    nlinarith

theorem val_eq_zero_of_lm_zero (l : List Std.U32) (h : ∀ i, lm l i = 0) : val l = 0 := by
  induction l with
  | nil => rfl
  | cons x xs ih =>
    have h0 := h 0
    have hx : x.val = 0 := by simpa [lm] using h0
    have hxs : val xs = 0 := ih (fun i => by
      have := h (i + 1)
      by_cases hi : i < xs.length
      · simpa [lm, hi] using this
      · simp [lm, hi])
    simp [hx, hxs]

/-- If every limb at position `≥ k` is zero, the value is below `2^(32 k)`. -/
theorem val_lt_of_high_zero (l : List Std.U32) (k : Nat) (h : ∀ i, k ≤ i → lm l i = 0) :
    val l < 2 ^ (32 * k) := by
  by_cases hk : k ≤ l.length
  · have hs := val_split l k hk
    have hz : val (l.drop k) = 0 := by
      apply val_eq_zero_of_lm_zero
      intro i
      rw [lm_drop]; exact h _ (by omega)
    rw [hs, hz]; simp; exact val_take_lt_pow _ _
  · have : l.take k = l := List.take_of_length_le (by omega)
    have := val_take_lt_pow l k
    rwa [List.take_of_length_le (by omega)] at this

/-- The upper part of a vector is its value divided by `2^(32 j)`. -/
theorem val_drop_eq_div (u : List Std.U32) (j : Nat) (hj : j ≤ u.length) :
    val (u.drop j) = val u / 2 ^ (32 * j) := by
  have hs := val_split u j hj
  have hlt := val_take_lt_pow u j
  have hpos : 0 < 2 ^ (32 * j) := by positivity
  rw [hs, Nat.add_mul_div_left _ _ hpos, Nat.div_eq_of_lt hlt]; simp


/-- The `if borrowed { qhat -= 1; add_back }` block of one Knuth D iteration. -/
theorem iter_core (u2 : alloc.vec.Vec Std.U32) (v : Slice Std.U32) (qhat : Std.U64)
    (borrowed : Bool) (j1 n : Std.Usize) (o : List Std.U32) (qs X V P BN : Nat)
    (hnv : n.val ≤ v.length) (hvV : val v.val = V) (hX : X = V * P) (hXP : P * V = X)
    (hlen : u2.val.length = o.length) (hjn : j1.val + n.val < o.length)
    (hnvl : v.length = n.val)
    (hpos : ∀ k, (k < j1.val ∨ j1.val + n.val < k) → lm u2.val k = lm o k)
    (hzero : ∀ k, j1.val + n.val + 1 ≤ k → lm o k = 0)
    (hBN : 2 ^ (32 * (j1.val + n.val + 1)) = BN)
    (hqs1 : qs * X ≤ val o) (hqs2 : val o < (qs + 1) * X)
    (hl : qs ≤ qhat.val) (hh : qhat.val ≤ qs + 1) (hP : 2 ^ (32 * j1.val) = P)
    (hu2eq : val u2.val + qhat.val * X = val o + BN * (if borrowed = true then 1 else 0)) :
    (if borrowed = true then do
        let qhat2 ← qhat - 1#u64
        let u3 ← bigint.add_back u2 v j1 n
        ok (u3, qhat2)
      else ok (u2, qhat)) ⦃ r =>
      r.2.val = qs ∧ r.1.val.length = o.length ∧ val r.1.val + qs * X = val o ⦄ := by
  obtain ⟨hnb, hbo⟩ := iter_nat (val o) X BN qs hqs1 hqs2
  by_cases hb : borrowed = true
  · rw [if_pos hb]
    simp only [hb, if_true, mul_one] at hu2eq
    have hu2lt : val u2.val < BN := by
      rw [← hBN]
      exact val_lt_of_high_zero _ _ (fun k hk => by
        rw [hpos k (Or.inr (by omega))]; exact hzero k hk)
    have hqpos : 1 ≤ qhat.val := by
      by_contra hcon
      have h0 : qhat.val = 0 := by omega
      have : qs = 0 := by omega
      subst this
      rw [h0] at hu2eq
      have hBNpos : 0 < BN := by rw [← hBN]; positivity
      omega
    step as ⟨qhat2, hq2⟩
    have hvtake : v.val.take n.val = v.val :=
      List.take_of_length_le (by have : v.val.length = n.val := hnvl; omega)
    have hjn2 : j1.val + n.val < u2.val.length := by omega
    step with add_back_spec u2 v j1 n hnv hjn2
    rename_i f
    have hu3lt : val u3.val < BN := by
      rw [← hBN]
      exact val_lt_of_high_zero _ _ (fun k hk => by
        rw [u3_post1 k (Or.inr (by omega)), hpos k (Or.inr (by omega))]; exact hzero k hk)
    rw [hvtake, hvV, hP, hXP] at u3_post2
    obtain ⟨hq', hf1, hres⟩ := hbo qhat.val (val u2.val) (val u3.val) f hl hh hu2eq hu2lt x_post
      (by rw [hBN] at u3_post2; exact u3_post2) hu3lt
    exact ⟨by omega, by rw [u3_post, hlen], hres⟩
  · rw [if_neg hb]
    simp only [hb, if_false, mul_zero, add_zero] at hu2eq
    obtain ⟨hq1, hq2⟩ := hnb qhat.val (val u2.val) hl hh hu2eq
    rw [WP.spec_ok]
    exact ⟨hq1, hlen, hq2⟩

theorem divrem_loop_loop_spec (u : alloc.vec.Vec Std.U32) (v : Slice Std.U32) (n : Std.Usize)
    (q : alloc.vec.Vec Std.U32) (vn1 vn2 : Std.U64) (j : Std.Usize) (u0 : List Std.U32) (m : Nat)
    (hn : 2 ≤ n.val) (hvn : v.length = n.val)
    (hv1 : vn1.val = lm v.val (n.val - 1)) (hv2 : vn2.val = lm v.val (n.val - 2))
    (hnorm : 2 ^ 31 ≤ vn1.val) (hVpos : 0 < val v.val) (hj : j.val ≤ m + 1)
    (hu : u.val.length = m + n.val + 1) (hq : q.val.length = m + 1)
    (hI1 : val u0 = val q.val * val v.val + val u.val)
    (hI2 : val u.val < val v.val * 2 ^ (32 * j.val))
    (hI3 : ∀ k, k < j.val → lm q.val k = 0) :
    bigint.divrem_loop_loop u v n q vn1 vn2 j ⦃ r =>
      r.1.val.length = m + 1 ∧ r.2.val.length = m + n.val + 1 ∧
      val u0 = val r.1.val * val v.val + val r.2.val ∧ val r.2.val < val v.val ⦄ := by
  unfold bigint.divrem_loop_loop
  apply loop.spec_decr_nat
    (measure := fun p => p.2.2.val)
    (inv := fun p => p.2.2.val ≤ m + 1 ∧ p.1.val.length = m + n.val + 1 ∧ p.2.1.val.length = m + 1 ∧
       val u0 = val p.2.1.val * val v.val + val p.1.val ∧
       val p.1.val < val v.val * 2 ^ (32 * p.2.2.val) ∧
       (∀ k, k < p.2.2.val → lm p.2.1.val k = 0))
  · intro p hp
    obtain ⟨o, qq, jj⟩ := p
    obtain ⟨h1, h2, h3, h4, h5, h6⟩ := hp
    dsimp only at h1 h2 h3 h4 h5 h6 ⊢
    unfold bigint.divrem_loop_loop.body
    step*
    have hjj : 1 ≤ jj.val := j1_post1
    have hj1 : j1.val = jj.val - 1 := j1_post
    have hvlen : v.val.length = n.val := hvn
    have hVlt : val v.val < 2 ^ (32 * n.val) := by
      have := val_lt v.val; rwa [hvlen] at this
    have hjn : j1.val + n.val < o.val.length := by omega
    have hjj' : jj.val = j1.val + 1 := by omega
    rw [hjj'] at h5
    have hP : 2 ^ (32 * (j1.val + 1)) = 2 ^ (32 * j1.val) * 2 ^ 32 := pow32_succ _
    have hPpos : 0 < 2 ^ (32 * j1.val) := by positivity
    have hTdiv : val (o.val.drop j1.val) = val o.val / 2 ^ (32 * j1.val) :=
      val_drop_eq_div _ _ (by omega)
    have hW1 : val o.val / 2 ^ (32 * j1.val) < val v.val * 2 ^ 32 := by
      rw [Nat.div_lt_iff_lt_mul hPpos]
      calc val o.val < val v.val * 2 ^ (32 * (j1.val + 1)) := h5
        _ = val v.val * 2 ^ 32 * 2 ^ (32 * j1.val) := by rw [hP]; ring
    have hVB : val v.val * 2 ^ 32 < 2 ^ (32 * (n.val + 1)) := by
      calc val v.val * 2 ^ 32 < 2 ^ (32 * n.val) * 2 ^ 32 :=
            Nat.mul_lt_mul_of_pos_right hVlt (by positivity)
        _ = 2 ^ (32 * (n.val + 1)) := by rw [pow32_add n.val 1]
    have hWtake : val ((o.val.drop j1.val).take (n.val + 1)) = val o.val / 2 ^ (32 * j1.val) := by
      rw [← hTdiv]; apply val_take_of_lt; rw [hTdiv]; omega
    have hpar : val ((o.deref.val.drop j1.val).take (n.val + 1)) < val v.val * 2 ^ 32 := by
      rw [deref_val, hWtake]; exact hW1
    step with qhat_estimate_spec o.deref vn1 vn2 j1 n v.val hn hvn hv1 hv2 hnorm
      (by rw [deref_length]; omega) hpar
    rw [deref_val, hWtake] at qhat_post qhat_post1
    step with mul_sub_spec o v qhat j1 n qhat_post2 (by omega) hjn
    -- the digit `qs` and the arithmetic facts
    obtain ⟨qs, hqs⟩ : ∃ qs, qs = val o.val / 2 ^ (32 * j1.val) / val v.val := ⟨_, rfl⟩
    rw [← hqs] at qhat_post qhat_post1
    obtain ⟨X, hX⟩ : ∃ X, X = val v.val * 2 ^ (32 * j1.val) := ⟨_, rfl⟩
    have hqs1 : qs * X ≤ val o.val := by
      have h1 : qs * val v.val ≤ val o.val / 2 ^ (32 * j1.val) := by
        rw [hqs]; exact Nat.div_mul_le_self _ _
      have h2 : val o.val / 2 ^ (32 * j1.val) * 2 ^ (32 * j1.val) ≤ val o.val :=
        Nat.div_mul_le_self _ _
      calc qs * X = qs * val v.val * 2 ^ (32 * j1.val) := by rw [hX]; ring
        _ ≤ val o.val / 2 ^ (32 * j1.val) * 2 ^ (32 * j1.val) := Nat.mul_le_mul_right _ h1
        _ ≤ val o.val := h2
    have hqs2 : val o.val < (qs + 1) * X := by
      have h1 := Nat.lt_mul_div_succ (val o.val) hPpos
      have h2 := Nat.lt_mul_div_succ (val o.val / 2 ^ (32 * j1.val)) hVpos
      rw [← hqs] at h2
      calc val o.val < 2 ^ (32 * j1.val) * (val o.val / 2 ^ (32 * j1.val) + 1) := h1
        _ ≤ 2 ^ (32 * j1.val) * (val v.val * (qs + 1)) := Nat.mul_le_mul_left _ h2
        _ = (qs + 1) * X := by rw [hX]; ring
    have hvtake : v.val.take n.val = v.val := List.take_of_length_le (by omega)
    rw [hvtake] at u2_post2
    have hBN : 2 ^ (32 * (j1.val + n.val + 1)) = 2 ^ (32 * j1.val) * 2 ^ (32 * (n.val + 1)) := by
      rw [← pow32_add, idx_eq1]
    have hTlt : val o.val < 2 ^ (32 * (j1.val + n.val + 1)) := by
      calc val o.val < val v.val * 2 ^ (32 * (j1.val + 1)) := h5
        _ ≤ 2 ^ (32 * n.val) * 2 ^ (32 * (j1.val + 1)) := Nat.mul_le_mul_right _ hVlt.le
        _ = 2 ^ (32 * (j1.val + n.val + 1)) := by
            rw [← pow32_add, idx_eq2]
    have hohigh : ∀ k, j1.val + n.val + 1 ≤ k → lm o.val k = 0 :=
      fun k hk => lm_zero_of_val_lt _ _ _ hTlt hk
    have hu2eq : val u2.val + qhat.val * X = val o.val +
        2 ^ (32 * (j1.val + n.val + 1)) * (if borrowed = true then 1 else 0) := by
      rw [← u2_post2, hX]; ring
    step with iter_core u2 v qhat borrowed j1 n o.val qs X (val v.val) (2 ^ (32 * j1.val))
      (2 ^ (32 * (j1.val + n.val + 1))) (by omega) rfl hX (by rw [hX]; ring) (by rw [u2_post])
      hjn hvn u2_post1 hohigh rfl hqs1 hqs2 qhat_post qhat_post1 rfl hu2eq
    have hqs32 : qs < 2 ^ 32 := lt_of_le_of_lt qhat_post qhat_post2
    clear hqs1 hTlt hBN hohigh hu2eq hW1 hWtake hpar hVB hTdiv qhat_post qhat_post1 u2_post2
    step*
    have hi : i.val = qs := by
      rw [i_post]; simp [UScalar.cast_val_eq, qs_post]; omega
    have hjq : j1.val < qq.val.length := by omega
    have hset : (index_mut_back i).val = qq.val.set j1.val i := by
      rw [index_mut_back_post, alloc.vec.Vec.set_val_eq]
    have hvs := val_set qq.val j1.val i hjq
    have hq0 : lm qq.val j1.val = 0 := h6 _ (by omega)
    have hq0' : (qq.val[j1.val]).val = 0 := by rw [← lm_of_lt _ _ hjq]; exact hq0
    rw [hq0', zero_mul, add_zero, hi] at hvs
    have hXP : 2 ^ (32 * j1.val) * val v.val = X := by rw [hX]; ring
    refine ⟨by omega, by omega, by rw [hset]; simp; exact h3, ?_, ?_, ?_, by omega⟩
    · rw [hset]
      have e1 : val (qq.val.set j1.val i) * val v.val = val qq.val * val v.val +
          qs * (2 ^ (32 * j1.val) * val v.val) := by
        rw [hvs]; ring
      rw [e1, hXP]
      nlinarith only [h4, u1_post1]
    · rw [← hX]
      have : (qs + 1) * X = qs * X + X := by ring
      omega
    · intro k hk
      rw [hset, lm_set_ne _ _ _ _ (by omega)]
      exact h6 k (by omega)
  · exact ⟨hj, hu, hq, hI1, hI2, hI3⟩

-- HEADLINE webfold_bigint.divrem_loop_spec
/-- The main loop of Knuth D plus its set-up (`q = 0`, top two limbs of the divisor). -/
theorem divrem_loop_spec (u : alloc.vec.Vec Std.U32) (v : Slice Std.U32) (n m : Std.Usize)
    (hn : 2 ≤ n.val) (hvn : v.length = n.val) (hnorm : 2 ^ 31 ≤ lm v.val (n.val - 1))
    (hVpos : 0 < val v.val) (hu : u.val.length = m.val + n.val + 1)
    (hI2 : val u.val < val v.val * 2 ^ (32 * (m.val + 1))) (hm : m.val < 2 ^ 31) :
    bigint.divrem_loop u v n m ⦃ r =>
      r.1.val.length = m.val + 1 ∧ r.2.val.length = m.val + n.val + 1 ∧
      val u.val = val r.1.val * val v.val + val r.2.val ∧ val r.2.val < val v.val ⦄ := by
  unfold bigint.divrem_loop
  step*
  have hi : i.val = m.val + 1 := i_post
  have hk1 : i1.val < v.val.length := by have : v.val.length = n.val := hvn; omega
  have hk2 : i3.val < v.val.length := by have : v.val.length = n.val := hvn; omega
  have hvn1 : vn1.val = lm v.val (n.val - 1) := by
    rw [vn1_post, i2_post, ← i1_post]
    simp [lm_of_lt _ _ hk1]
  have hvn2 : vn2.val = lm v.val (n.val - 2) := by
    rw [vn2_post, i4_post, ← i3_post]
    simp [lm_of_lt _ _ hk2]
  have := divrem_loop_loop_spec u v n q vn1 vn2 i u.val m.val hn hvn hvn1 hvn2 (by rw [hvn1]; exact hnorm)
    hVpos (by omega) hu (by rw [q_post]; simp; omega) (by rw [q_post1]; simp) (by rw [hi]; exact hI2)
    (by intro k hk; rw [q_post]; exact lm_replicate_zero _ _)
  exact this

end webfold_bigint
