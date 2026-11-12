import BigIntGen
import BigIntVal
import BigIntBasic
open Aeneas Aeneas.Std Result ControlFlow

/-!
# Knuth D3: the quotient-digit estimate `qhat_estimate`

`qhat_estimate_spec`: for a divisor `vl` of `n >= 2` limbs whose top limb is `>= 2^31`, and a window
`W = u[j ..= j+n]` with `W < V * 2^32`, the extracted `qhat_estimate` returns `W / V` or `W / V + 1`,
below `2^32`. Proof layers: `qhat_loop_spec` (the D3 test loop, abstract in the true digit `qs`),
`qhat_estimate_abstract` (initial estimate and Knuth's Theorem B), `window_arith` (the window/divisor
decomposition gives the four facts the abstract spec needs), then `qhat_estimate_spec`.
-/

namespace webfold_bigint

theorem qhat_mul_aux (q v1 v2 r X B : Nat) (h1 : q * v1 + r = X) :
    X * B = q * v1 * B + r * B ∧
    q * (v1 * B + v2) = q * v1 * B + q * v2 := by
  constructor
  · rw [← h1]; ring
  · ring

theorem qhat_loop_spec (u : Slice Std.U32) (vn1 vn2 : Std.U64) (j n : Std.Usize)
    (qhat rhat : Std.U64) (qs X : Nat)
    (hn : 2 ≤ n.val) (hju : j.val + n.val < u.length)
    (hv1 : 2 ^ 31 ≤ vn1.val) (hv1' : vn1.val < 2 ^ 32) (hv2 : vn2.val < 2 ^ 32)
    (hX : X < (vn1.val + 1) * 2 ^ 32)
    (hq1 : qs < 2 ^ 32)
    (hq2 : qs * (vn1.val * 2 ^ 32 + vn2.val) ≤ X * 2 ^ 32 + lm u.val (j.val + n.val - 2))
    (hq3 : X * 2 ^ 32 + lm u.val (j.val + n.val - 2) < (qs + 2) * (vn1.val * 2 ^ 32 + vn2.val))
    (hinv : qhat.val * vn1.val + rhat.val = X) (hr : rhat.val < 2 ^ 32)
    (hl : qs ≤ qhat.val) (hh : qhat.val ≤ qs + 2) :
    bigint.qhat_estimate_loop u vn1 vn2 j n qhat rhat ⦃ r =>
      qs ≤ r.val ∧ r.val ≤ qs + 1 ∧ r.val < 2 ^ 32 ⦄ := by
  unfold bigint.qhat_estimate_loop
  apply loop.spec_decr_nat
    (measure := fun p => p.1.val)
    (inv := fun p => p.1.val * vn1.val + p.2.val = X ∧ p.2.val < 2 ^ 32 ∧ qs ≤ p.1.val ∧
       p.1.val ≤ qs + 2)
  · intro p hp
    obtain ⟨q, r⟩ := p
    obtain ⟨h1, h2, h3, h4⟩ := hp
    dsimp only at h1 h2 h3 h4 ⊢
    unfold bigint.qhat_estimate_loop.body
    step*
    · -- q ≥ B, continue
      have hge : 2 ^ 32 ≤ q.val := by have := ‹q ≥ bigint.BASE›; scalar_tac
      refine ⟨?_, by have := ‹¬ rhat1 ≥ bigint.BASE›; scalar_tac, by omega, by omega, by omega⟩
      rw [qhat1_post, rhat1_post]
      have : (q.val - 1) * vn1.val + (r.val + vn1.val) = q.val * vn1.val + r.val := by
        obtain ⟨k, hk⟩ : ∃ k, q.val = k + 1 := ⟨q.val - 1, by omega⟩
        rw [hk]; simp; ring
      omega
    · -- test true, break
      have hi3 : i3.val = j.val + n.val - 2 := by rw [i3_post, i2_post]
      have hju' : j.val + n.val < u.val.length := hju
      have hlt3 : i3.val < u.val.length := by omega
      have hi5 : i5.val = lm u.val (j.val + n.val - 2) := by
        rw [i5_post, i4_post, ← hi3]; simp [lm_of_lt _ _ hlt3]
      have hBv : bigint.BASE.val = 2 ^ 32 := by rw [BASE_val]; norm_num
      have htest : q.val * vn2.val > r.val * 2 ^ 32 + lm u.val (j.val + n.val - 2) := by
        have := ‹i > i6›; scalar_tac
      obtain ⟨hXB, hQV⟩ := qhat_mul_aux q.val vn1.val vn2.val r.val X (2 ^ 32) h1
      have hgt : X * 2 ^ 32 + lm u.val (j.val + n.val - 2) < q.val * (vn1.val * 2 ^ 32 + vn2.val) := by
        rw [hXB, hQV]; linarith only [htest]
      have hqs : qs < q.val := by
        by_contra hcon
        have hle : q.val ≤ qs := by omega
        have := Nat.mul_le_mul_right (vn1.val * 2 ^ 32 + vn2.val) hle
        omega
      have hq32 : q.val < 2 ^ 32 := by have := ‹¬ q ≥ bigint.BASE›; scalar_tac
      refine ⟨by omega, by omega, by omega⟩
    · -- test true, continue
      have hi3 : i3.val = j.val + n.val - 2 := by rw [i3_post, i2_post]
      have hju' : j.val + n.val < u.val.length := hju
      have hlt3 : i3.val < u.val.length := by omega
      have hi5 : i5.val = lm u.val (j.val + n.val - 2) := by
        rw [i5_post, i4_post, ← hi3]; simp [lm_of_lt _ _ hlt3]
      have hBv : bigint.BASE.val = 2 ^ 32 := by rw [BASE_val]; norm_num
      have htest : q.val * vn2.val > r.val * 2 ^ 32 + lm u.val (j.val + n.val - 2) := by
        have := ‹i > i6›; scalar_tac
      obtain ⟨hXB, hQV⟩ := qhat_mul_aux q.val vn1.val vn2.val r.val X (2 ^ 32) h1
      have hgt : X * 2 ^ 32 + lm u.val (j.val + n.val - 2) < q.val * (vn1.val * 2 ^ 32 + vn2.val) := by
        rw [hXB, hQV]; linarith only [htest]
      have hqs : qs < q.val := by
        by_contra hcon
        have hle : q.val ≤ qs := by omega
        have := Nat.mul_le_mul_right (vn1.val * 2 ^ 32 + vn2.val) hle
        omega
      have hq32 : q.val < 2 ^ 32 := by have := ‹¬ q ≥ bigint.BASE›; scalar_tac
      have hq1' : 1 ≤ q.val := by omega
      refine ⟨?_, by have := ‹¬ rhat1 ≥ bigint.BASE›; scalar_tac, by omega, by omega, by omega⟩
      rw [qhat1_post, rhat1_post]
      have : (q.val - 1) * vn1.val + (r.val + vn1.val) = q.val * vn1.val + r.val := by
        obtain ⟨k, hk⟩ : ∃ k, q.val = k + 1 := ⟨q.val - 1, by omega⟩
        rw [hk]; simp; ring
      omega
    · -- test false, done
      have hi3 : i3.val = j.val + n.val - 2 := by rw [i3_post, i2_post]
      have hju' : j.val + n.val < u.val.length := hju
      have hlt3 : i3.val < u.val.length := by omega
      have hi5 : i5.val = lm u.val (j.val + n.val - 2) := by
        rw [i5_post, i4_post, ← hi3]; simp [lm_of_lt _ _ hlt3]
      have hBv : bigint.BASE.val = 2 ^ 32 := by rw [BASE_val]; norm_num
      have hfalse : q.val * vn2.val ≤ r.val * 2 ^ 32 + lm u.val (j.val + n.val - 2) := by
        have := ‹¬ i > i6›; scalar_tac
      obtain ⟨hXB, hQV⟩ := qhat_mul_aux q.val vn1.val vn2.val r.val X (2 ^ 32) h1
      have hle : q.val * (vn1.val * 2 ^ 32 + vn2.val) ≤ X * 2 ^ 32 + lm u.val (j.val + n.val - 2) := by
        rw [hXB, hQV]; linarith only [hfalse]
      have hq32 : q.val < 2 ^ 32 := by have := ‹¬ q ≥ bigint.BASE›; scalar_tac
      have hlt2 : q.val < qs + 2 := by
        by_contra hcon
        have hge : qs + 2 ≤ q.val := by omega
        have := Nat.mul_le_mul_right (vn1.val * 2 ^ 32 + vn2.val) hge
        omega
      refine ⟨by omega, by omega, hq32⟩
  · exact ⟨hinv, hr, hl, hh⟩

theorem qhat_arith (qs v1 v2 u2 X B : Nat) (hB : 2 ≤ B) (hv1 : B ≤ 2 * v1) (hv1' : v1 < B)
    (hu2 : u2 < B) (hq1 : qs < B)
    (hq2 : qs * (v1 * B + v2) ≤ X * B + u2) (hq4 : X < (qs + 1) * (v1 + 1)) :
    qs ≤ X / v1 ∧ X / v1 ≤ qs + 2 := by
  have hv1pos : 0 < v1 := by omega
  constructor
  · rw [Nat.le_div_iff_mul_le hv1pos]
    have h1 : qs * v1 * B < (X + 1) * B := by
      have : qs * (v1 * B + v2) ≥ qs * v1 * B := by nlinarith [Nat.zero_le (qs * v2)]
      nlinarith
    have := Nat.lt_of_mul_lt_mul_right h1
    omega
  · by_contra hcon
    have h3 : qs + 3 ≤ X / v1 := by omega
    have h4 : (qs + 3) * v1 ≤ X := by
      calc (qs + 3) * v1 ≤ (X / v1) * v1 := Nat.mul_le_mul_right _ h3
        _ ≤ X := Nat.div_mul_le_self X v1
    nlinarith

/-- Knuth D3, abstract form: the estimate is `qs` or `qs + 1` whenever `qs` has the three-limb
window properties. -/
theorem qhat_estimate_abstract (u : Slice Std.U32) (vn1 vn2 : Std.U64) (j n : Std.Usize) (qs : Nat)
    (hn : 2 ≤ n.val) (hju : j.val + n.val < u.length)
    (hv1 : 2 ^ 31 ≤ vn1.val) (hv1' : vn1.val < 2 ^ 32) (hv2 : vn2.val < 2 ^ 32)
    (hux : lm u.val (j.val + n.val) ≤ vn1.val)
    (hq1 : qs < 2 ^ 32)
    (hq2 : qs * (vn1.val * 2 ^ 32 + vn2.val) ≤
      (lm u.val (j.val + n.val) * 2 ^ 32 + lm u.val (j.val + n.val - 1)) * 2 ^ 32 +
        lm u.val (j.val + n.val - 2))
    (hq3 : (lm u.val (j.val + n.val) * 2 ^ 32 + lm u.val (j.val + n.val - 1)) * 2 ^ 32 +
        lm u.val (j.val + n.val - 2) < (qs + 2) * (vn1.val * 2 ^ 32 + vn2.val))
    (hq4 : lm u.val (j.val + n.val) * 2 ^ 32 + lm u.val (j.val + n.val - 1) <
      (qs + 1) * (vn1.val + 1)) :
    bigint.qhat_estimate u vn1 vn2 j n ⦃ r => qs ≤ r.val ∧ r.val ≤ qs + 1 ∧ r.val < 2 ^ 32 ⦄ := by
  unfold bigint.qhat_estimate
  step*
  have hju' : j.val + n.val < u.val.length := hju
  have hi : i.val = j.val + n.val := i_post
  have hi4 : i4.val = j.val + n.val - 1 := by rw [i4_post, hi]
  have hlt1 : i.val < u.val.length := by omega
  have hlt4 : i4.val < u.val.length := by omega
  have hi2 : i2.val = lm u.val (j.val + n.val) := by
    rw [i2_post, i1_post, ← hi, lm_of_lt _ _ hlt1]; simp
  have hi6 : i6.val = lm u.val (j.val + n.val - 1) := by
    rw [i6_post, i5_post, ← hi4, lm_of_lt _ _ hlt4]; simp
  have hnum : num.val = lm u.val (j.val + n.val) * 2 ^ 32 + lm u.val (j.val + n.val - 1) := by
    rw [num_post, i3_post, hi2, hi6, BASE_val]; norm_num
  have hu2 := lm_lt u.val (j.val + n.val - 2)
  have hu1 := lm_lt u.val (j.val + n.val - 1)
  rw [← hnum] at hq2 hq3 hq4
  have hv1pos : 0 < vn1.val := by omega
  have hX : num.val < (vn1.val + 1) * 2 ^ 32 := by
    rw [hnum]
    have : lm u.val (j.val + n.val) * 2 ^ 32 ≤ vn1.val * 2 ^ 32 := Nat.mul_le_mul_right _ hux
    nlinarith
  have hab := qhat_arith qs vn1.val vn2.val (lm u.val (j.val + n.val - 2)) num.val (2 ^ 32)
    (by norm_num) (by omega) hv1' hu2 hq1 hq2 hq4
  have hdm := Nat.div_add_mod num.val vn1.val
  have hrlt : rhat.val < vn1.val := by rw [rhat_post]; exact Nat.mod_lt _ hv1pos
  exact qhat_loop_spec u vn1 vn2 j n qhat rhat qs num.val hn hju hv1 hv1' hv2 hX hq1 hq2 hq3
    (by rw [qhat_post, rhat_post]; exact Nat.div_add_mod' num.val vn1.val)
    (by omega) (by rw [qhat_post]; exact hab.1)
    (by rw [qhat_post]; exact hab.2)



/-- Pure arithmetic of Knuth D3: from the divisor/window decomposition to the four facts used by
`qhat_estimate_abstract`. `V = RV + K*(v1*B+v2)`, `W = RW + K*((x2*B+x1)*B+x0)`, `q = W / V`. -/
theorem window_arith (K B RV RW v1 v2 x2 x1 x0 q : Nat) (hK : 0 < K) (hB : 2 ≤ B)
    (hBv : B ≤ 2 * v1) (hv1 : v1 < B) (hv2 : v2 < B) (hRV : RV < K) (hRW : RW < K)
    (hx1 : x1 < B) (hx0 : x0 < B)
    (hq : q = (RW + K * ((x2 * B + x1) * B + x0)) / (RV + K * (v1 * B + v2)))
    (hW : RW + K * ((x2 * B + x1) * B + x0) < (RV + K * (v1 * B + v2)) * B) :
    x2 ≤ v1 ∧ q < B ∧ q * (v1 * B + v2) ≤ (x2 * B + x1) * B + x0 ∧
    (x2 * B + x1) * B + x0 < (q + 2) * (v1 * B + v2) ∧ x2 * B + x1 < (q + 1) * (v1 + 1) := by
  set V3 := v1 * B + v2 with hV3
  set W3 := (x2 * B + x1) * B + x0 with hW3
  set V := RV + K * V3 with hV
  set W := RW + K * W3 with hWd
  have hV3B : B ≤ V3 := by
    have : B * 1 ≤ B * v1 := Nat.mul_le_mul_left _ (by omega)
    rw [hV3]; nlinarith only [this]
  have hVpos : 0 < V := by
    have : 0 < K * V3 := Nat.mul_pos hK (by omega)
    omega
  have hVlt : V < K * (V3 + 1) := by rw [hV]; linarith only [hRV, mul_add K V3 1]
  have hqV : q * V ≤ W := by rw [hq]; exact Nat.div_mul_le_self _ _
  have hWq : W < (q + 1) * V := by
    rw [hq]; have := Nat.lt_mul_div_succ W hVpos
    rw [Nat.mul_comm]; exact this
  have hKW3 : K * W3 ≤ W := by rw [hWd]; omega
  have hWK : W < K * (W3 + 1) := by rw [hWd]; linarith only [hRW, mul_add K W3 1]
  have hV3B1 : V3 + 1 ≤ (v1 + 1) * B := by
    rw [hV3, add_mul, one_mul]; omega
  -- q < B
  have hqB : q < B := by
    by_contra hcon
    have h1 : B ≤ q := by omega
    have : B * V ≤ q * V := Nat.mul_le_mul_right _ h1
    rw [Nat.mul_comm B V] at this
    omega
  -- q * V3 ≤ W3
  have hq3 : q * V3 ≤ W3 := by
    have h1 : q * (K * V3) ≤ q * V := Nat.mul_le_mul_left _ (by rw [hV]; omega)
    have h2 : K * (q * V3) < K * (W3 + 1) := by
      calc K * (q * V3) = q * (K * V3) := by ring
        _ ≤ q * V := h1
        _ ≤ W := hqV
        _ < K * (W3 + 1) := hWK
    have := Nat.lt_of_mul_lt_mul_left h2
    omega
  -- W3 < (q+2) * V3
  have hq4 : W3 < (q + 2) * V3 := by
    have h1 : K * W3 < K * ((q + 1) * (V3 + 1)) := by
      calc K * W3 ≤ W := hKW3
        _ < (q + 1) * V := hWq
        _ ≤ (q + 1) * (K * (V3 + 1)) := Nat.mul_le_mul_left _ hVlt.le
        _ = K * ((q + 1) * (V3 + 1)) := by ring
    have h2 := Nat.lt_of_mul_lt_mul_left h1
    have h3 : (q + 1) * (V3 + 1) = (q + 1) * V3 + (q + 1) := by ring
    have h4 : (q + 2) * V3 = (q + 1) * V3 + V3 := by ring
    omega
  -- x2*B + x1 < (q+1)*(v1+1)
  have hq5 : x2 * B + x1 < (q + 1) * (v1 + 1) := by
    have hX : (x2 * B + x1) * B ≤ W3 := by rw [hW3]; omega
    have h1 : K * ((x2 * B + x1) * B) < K * (((q + 1) * (v1 + 1)) * B) := by
      calc K * ((x2 * B + x1) * B) ≤ K * W3 := Nat.mul_le_mul_left _ hX
        _ ≤ W := hKW3
        _ < (q + 1) * V := hWq
        _ ≤ (q + 1) * (K * (V3 + 1)) := Nat.mul_le_mul_left _ hVlt.le
        _ ≤ (q + 1) * (K * ((v1 + 1) * B)) := by
            apply Nat.mul_le_mul_left; exact Nat.mul_le_mul_left _ hV3B1
        _ = K * (((q + 1) * (v1 + 1)) * B) := by ring
    have h2 := Nat.lt_of_mul_lt_mul_left h1
    exact Nat.lt_of_mul_lt_mul_right h2
  -- x2 ≤ v1
  have hx2 : x2 ≤ v1 := by
    by_contra hcon
    have h1 : v1 + 1 ≤ x2 := by omega
    have h2 : K * ((v1 + 1) * B * B) ≤ K * (x2 * B * B) := by
      apply Nat.mul_le_mul_left; exact Nat.mul_le_mul_right _ (Nat.mul_le_mul_right _ h1)
    have h3 : K * (x2 * B * B) ≤ K * W3 := by
      apply Nat.mul_le_mul_left; rw [hW3]; nlinarith only [Nat.zero_le (x1 * B), Nat.zero_le x0]
    have h5 : V * B < K * ((v1 + 1) * B) * B := by
      calc V * B < K * (V3 + 1) * B := Nat.mul_lt_mul_of_pos_right hVlt (by omega)
        _ ≤ K * ((v1 + 1) * B) * B := Nat.mul_le_mul_right _ (Nat.mul_le_mul_left _ hV3B1)
    have h6 : K * ((v1 + 1) * B * B) = K * ((v1 + 1) * B) * B := by ring
    omega
  exact ⟨hx2, hqB, hq3, hq4, hq5⟩

theorem lm_drop (u : List Std.U32) (j i : Nat) : lm (u.drop j) i = lm u (j + i) := by
  by_cases h : j + i < u.length
  · have h' : i < (u.drop j).length := by simp; omega
    rw [lm_of_lt _ _ h', lm_of_lt _ _ h]; simp
  · have h' : ¬ i < (u.drop j).length := by simp; omega
    rw [lm_of_ge _ _ (by omega), lm_of_ge _ _ (by omega)]

/-- Top three limbs of a list of length `k + 3`. -/
theorem val_top3 (L : List Std.U32) (k : Nat) (hk : L.length = k + 3) :
    val L = val (L.take k) + 2 ^ (32 * k) *
      (lm L k + 2 ^ 32 * (lm L (k + 1) + 2 ^ 32 * lm L (k + 2))) := by
  have h0 := val_split L k (by omega)
  have h1 := val_drop_succ L k
  have h2 := val_drop_succ L (k + 1)
  have h3 := val_drop_succ L (k + 2)
  have h4 : val (L.drop (k + 2 + 1)) = 0 := by
    rw [List.drop_of_length_le (by omega)]; rfl
  rw [h4] at h3
  rw [h0, h1, h2, h3]; ring

/-- Top two limbs of a list of length `k + 2`. -/
theorem val_top2 (L : List Std.U32) (k : Nat) (hk : L.length = k + 2) :
    val L = val (L.take k) + 2 ^ (32 * k) * (lm L k + 2 ^ 32 * lm L (k + 1)) := by
  have h0 := val_split L k (by omega)
  have h1 := val_drop_succ L k
  have h2 := val_drop_succ L (k + 1)
  have h4 : val (L.drop (k + 1 + 1)) = 0 := by
    rw [List.drop_of_length_le (by omega)]; rfl
  rw [h4] at h2
  rw [h0, h1, h2]; ring


/-- STATED AND PROVED. Knuth D3: the estimate is the true digit or one more. -/
-- HEADLINE webfold_bigint.qhat_estimate_spec
theorem qhat_estimate_spec (u : Slice Std.U32) (vn1 vn2 : Std.U64) (j n : Std.Usize)
    (vl : List Std.U32) (hn : 2 ≤ n.val) (hvl : vl.length = n.val)
    (hv1 : vn1.val = lm vl (n.val - 1)) (hv2 : vn2.val = lm vl (n.val - 2))
    (hnorm : 2 ^ 31 ≤ vn1.val) (hju : j.val + n.val < u.length)
    (hW : val ((u.val.drop j.val).take (n.val + 1)) < val vl * 2 ^ 32) :
    bigint.qhat_estimate u vn1 vn2 j n ⦃ r =>
      val ((u.val.drop j.val).take (n.val + 1)) / val vl ≤ r.val ∧
      r.val ≤ val ((u.val.drop j.val).take (n.val + 1)) / val vl + 1 ∧ r.val < 2 ^ 32 ⦄ := by
  obtain ⟨k, hk⟩ : ∃ k, n.val = k + 2 := ⟨n.val - 2, by omega⟩
  have hju' : j.val + n.val < u.val.length := hju
  set L := (u.val.drop j.val).take (n.val + 1) with hL
  have hLlen : L.length = k + 3 := by rw [hL]; simp; omega
  have hLm : ∀ i, i < n.val + 1 → lm L i = lm u.val (j.val + i) := by
    intro i hi
    rw [hL, lm_take _ _ _ hi, lm_drop]
  have hvl2 : vl.length = k + 2 := by omega
  have hWd := val_top3 L k hLlen
  have hVd := val_top2 vl k hvl2
  have hRW : val (L.take k) < 2 ^ (32 * k) := val_take_lt_pow _ _
  have hRV : val (vl.take k) < 2 ^ (32 * k) := val_take_lt_pow _ _
  have e1 : lm vl (k + 1) = vn1.val := by rw [hv1]; congr 1; omega
  have e2 : lm vl k = vn2.val := by rw [hv2]; congr 1; omega
  have f0 : lm L k = lm u.val (j.val + n.val - 2) := by
    rw [hLm k (by omega)]; congr 1; omega
  have f1 : lm L (k + 1) = lm u.val (j.val + n.val - 1) := by
    rw [hLm (k + 1) (by omega)]; congr 1; omega
  have f2 : lm L (k + 2) = lm u.val (j.val + n.val) := by
    rw [hLm (k + 2) (by omega)]; congr 1; omega
  have hv1' : vn1.val < 2 ^ 32 := by rw [← e1]; exact lm_lt _ _
  have hv2' : vn2.val < 2 ^ 32 := by rw [← e2]; exact lm_lt _ _
  have hx1 := lm_lt L (k + 1)
  have hx0 := lm_lt L k
  have hK : 0 < 2 ^ (32 * k) := by positivity
  have hVform : val vl = val (vl.take k) + 2 ^ (32 * k) * (vn1.val * 2 ^ 32 + vn2.val) := by
    rw [hVd, e1, e2]; ring
  have hWform : val L = val (L.take k) + 2 ^ (32 * k) *
      ((lm u.val (j.val + n.val) * 2 ^ 32 + lm u.val (j.val + n.val - 1)) * 2 ^ 32 +
        lm u.val (j.val + n.val - 2)) := by
    rw [hWd, f0, f1, f2]; ring
  have hwa := window_arith (2 ^ (32 * k)) (2 ^ 32) (val (vl.take k)) (val (L.take k)) vn1.val vn2.val
    (lm u.val (j.val + n.val)) (lm u.val (j.val + n.val - 1)) (lm u.val (j.val + n.val - 2))
    (val L / val vl) hK (by norm_num) (by omega) hv1' hv2' hRV hRW
    (by rw [← f1]; exact hx1) (by rw [← f0]; exact hx0)
    (by rw [← hVform, ← hWform]) (by rw [← hVform, ← hWform]; exact hW)
  obtain ⟨hux, hq1, hq2, hq3, hq4⟩ := hwa
  have habs := qhat_estimate_abstract u vn1 vn2 j n (val L / val vl) hn hju hnorm hv1' hv2' hux hq1
    hq2 hq3 hq4
  exact habs

end webfold_bigint
