import BigIntGen
import BigIntVal
import BigIntBasic
import BigIntShift
import BigIntDivSmall
import BigIntDivrem
import BigIntSign
import Mathlib.Data.Nat.Log
open Aeneas Aeneas.Std Result ControlFlow

namespace webfold_bigint

theorem lz_val (x : Std.U32) (hx : x.val ≠ 0) :
    (core.num.U32.leading_zeros x).val < 32 ∧
    2 ^ 31 ≤ x.val * 2 ^ (core.num.U32.leading_zeros x).val ∧
    x.val < 2 ^ (32 - (core.num.U32.leading_zeros x).val) := by
  have hx32 := u32_lt x
  have hne : x.bv ≠ 0 := by
    intro h; apply hx; simp [UScalar.val, h]
  have hlz : (core.num.U32.leading_zeros x).val = 32 - Nat.log 2 x.val - 1 := by
    have e : (core.num.U32.leading_zeros x).val = BitVec.leadingZeros x.bv % 2 ^ 32 := by
      unfold core.num.U32.leading_zeros; simp only [UScalar.val]; simp [BitVec.toNat_ofNat]
    have hx' : x.bv.toNat = x.val := by simp [UScalar.bv_toNat]
    have hlt : Nat.log 2 x.val < 32 := Nat.log_lt_of_lt_pow hx hx32
    rw [e, BitVec.leadingZeros, if_neg hne, hx']
    apply Nat.mod_eq_of_lt; omega
  have hL : Nat.log 2 x.val < 32 := by
    apply Nat.log_lt_of_lt_pow hx; exact hx32
  have h1 : 2 ^ Nat.log 2 x.val ≤ x.val := Nat.pow_log_le_self 2 hx
  have h2 : x.val < 2 ^ (Nat.log 2 x.val + 1) := Nat.lt_pow_succ_log_self (by norm_num) _
  rw [hlz]
  refine ⟨by omega, ?_, ?_⟩
  · calc 2 ^ 31 = 2 ^ Nat.log 2 x.val * 2 ^ (32 - Nat.log 2 x.val - 1) := by
          rw [← pow_add]; congr 1; omega
      _ ≤ x.val * 2 ^ (32 - Nat.log 2 x.val - 1) := Nat.mul_le_mul_right _ h1
  · have : 32 - (32 - Nat.log 2 x.val - 1) = Nat.log 2 x.val + 1 := by omega
    rw [this]; exact h2


@[step] theorem norm_shift_spec (top : Std.U32) (hx : top.val ≠ 0) :
    bigint.norm_shift top ⦃ s =>
      s.val < 32 ∧ 2 ^ 31 ≤ top.val * 2 ^ s.val ∧ top.val < 2 ^ (32 - s.val) ⦄ := by
  unfold bigint.norm_shift
  step*
  exact lz_val top hx

theorem val_top1 (L : List Std.U32) (k : Nat) (hk : L.length = k + 1) :
    val L = val (L.take k) + 2 ^ (32 * k) * lm L k := by
  have h0 := val_split L k (by omega)
  have h1 := val_drop_succ L k
  have h4 : val (L.drop (k + 1)) = 0 := by
    rw [List.drop_of_length_le (by omega)]; rfl
  rw [h4] at h1
  rw [h0, h1]; ring

theorem len_le_of_val_le (a b : List Std.U32) (hta : Trimmed a) (htb : Trimmed b)
    (hle : val b ≤ val a) : b.length ≤ a.length := by
  by_contra hcon
  have hlt : a.length + 1 ≤ b.length := by omega
  have h1 : 2 ^ (32 * (b.length - 1)) ≤ val b := trimmed_ge b htb (by omega)
  have h2 := val_lt a
  have h3 : 2 ^ (32 * a.length) ≤ 2 ^ (32 * (b.length - 1)) :=
    Nat.pow_le_pow_right (by norm_num) (by omega)
  omega

/-- Facts about the normalised divisor `V1 = trim (b << s)` (`b` trimmed, `n >= 1` limbs). -/
theorem norm_div_facts (b V1 : List Std.U32) (s : Nat) (htb : Trimmed b) (hb1 : 1 ≤ b.length)
    (hs : s < 32) (hs1 : 2 ^ 31 ≤ lm b (b.length - 1) * 2 ^ s)
    (hs2 : lm b (b.length - 1) < 2 ^ (32 - s)) (hV1 : val V1 = val b * 2 ^ s) (htV : Trimmed V1) :
    V1.length = b.length ∧ 2 ^ 31 ≤ lm V1 (V1.length - 1) := by
  obtain ⟨k, hk⟩ : ∃ k, b.length = k + 1 := ⟨b.length - 1, by omega⟩
  have hbk : b.length - 1 = k := by omega
  rw [hbk] at hs1 hs2
  have hv := val_top1 b k hk
  have hlt := val_take_lt_pow b k
  have htop : lm b k ≠ 0 := by
    have := htb (by omega); rwa [hbk] at this
  have hKpos : 0 < 2 ^ (32 * k) := by positivity
  have hs32 : 2 ^ (32 - s) * 2 ^ s = 2 ^ 32 := by rw [← pow_add]; congr 1; omega
  have hup : val V1 < 2 ^ (32 * (k + 1)) := by
    have h1 : val b < 2 ^ (32 * k) * (lm b k + 1) := by rw [hv]; nlinarith
    have h2 : (lm b k + 1) * 2 ^ s ≤ 2 ^ 32 := by
      calc (lm b k + 1) * 2 ^ s ≤ 2 ^ (32 - s) * 2 ^ s := Nat.mul_le_mul_right _ hs2
        _ = 2 ^ 32 := hs32
    rw [hV1, Nat.mul_succ, pow_add]
    calc val b * 2 ^ s < 2 ^ (32 * k) * (lm b k + 1) * 2 ^ s :=
          Nat.mul_lt_mul_of_pos_right h1 (by positivity)
      _ = 2 ^ (32 * k) * ((lm b k + 1) * 2 ^ s) := by ring
      _ ≤ 2 ^ (32 * k) * 2 ^ 32 := Nat.mul_le_mul_left _ h2
      _ = 2 ^ (32 * k) * 2 ^ (32 * 1) := by norm_num
  have hlo : 2 ^ (32 * k) * 2 ^ 31 ≤ val V1 := by
    rw [hV1, hv]
    calc 2 ^ (32 * k) * 2 ^ 31 ≤ 2 ^ (32 * k) * (lm b k * 2 ^ s) := Nat.mul_le_mul_left _ hs1
      _ = 2 ^ (32 * k) * lm b k * 2 ^ s := by ring
      _ ≤ (val (b.take k) + 2 ^ (32 * k) * lm b k) * 2 ^ s :=
          Nat.mul_le_mul_right _ (by omega)
  have hlen_le : V1.length ≤ k + 1 := len_le_of_trimmed V1 (k + 1) htV hup
  have hlen_ge : k + 1 ≤ V1.length := by
    by_contra hcon
    have h3 := val_lt V1
    have h4 : 2 ^ (32 * V1.length) ≤ 2 ^ (32 * k) :=
      Nat.pow_le_pow_right (by norm_num) (by omega)
    have h5 : 2 ^ (32 * k) * 1 ≤ 2 ^ (32 * k) * 2 ^ 31 :=
      Nat.mul_le_mul_left _ (Nat.one_le_two_pow)
    omega
  have hlen : V1.length = k + 1 := by omega
  refine ⟨by omega, ?_⟩
  have hv1 := val_top1 V1 k hlen
  have hlt1 := val_take_lt_pow V1 k
  rw [hlen, Nat.add_sub_cancel]
  by_contra hcon
  have : lm V1 k + 1 ≤ 2 ^ 31 := by omega
  have h6 : 2 ^ (32 * k) * (lm V1 k + 1) ≤ 2 ^ (32 * k) * 2 ^ 31 := Nat.mul_le_mul_left _ this
  have h7 : val V1 < 2 ^ (32 * k) * (lm V1 k + 1) := by rw [hv1]; nlinarith
  omega

theorem knuth_arith (A B Q U1 P : Nat) (hP : 0 < P) (h1 : A * P = Q * (B * P) + U1)
    (h2 : U1 < B * P) : ∃ D, A = Q * B + D ∧ U1 = D * P ∧ D < B := by
  have hQB : Q * B ≤ A := by
    have : Q * B * P ≤ A * P := by
      calc Q * B * P = Q * (B * P) := by ring
        _ ≤ A * P := by omega
    exact Nat.le_of_mul_le_mul_right this hP
  obtain ⟨D, hD⟩ : ∃ D, A = Q * B + D := ⟨_, (Nat.add_sub_of_le hQB).symm⟩
  have hU1 : U1 = D * P := by
    subst hD
    nlinarith [h1]
  refine ⟨D, hD, hU1, ?_⟩
  have : D * P < B * P := by rw [← hU1]; exact h2
  exact Nat.lt_of_mul_lt_mul_right this

theorem usize_big : 2 ^ 32 - 1 ≤ Std.Usize.max := by scalar_tac

-- HEADLINE webfold_bigint.divrem_knuth_spec
theorem divrem_knuth_spec (a b : Slice Std.U32) (hta : Trimmed a.val) (htb : Trimmed b.val)
    (hb2 : 2 ≤ b.val.length) (hle : val b.val ≤ val a.val) (hab : a.length + b.length ≤ 2 ^ 30) :
    bigint.divrem_knuth a b ⦃ r =>
      val a.val = val r.1.val * val b.val + val r.2.val ∧ val r.2.val < val b.val ∧
      Trimmed r.1.val ∧ Trimmed r.2.val ⦄ := by
  have hlb1 : 1 ≤ b.val.length := by omega
  have hla_ge : b.val.length ≤ a.val.length := len_le_of_val_le _ _ hta htb hle
  have htop : lm b.val (b.val.length - 1) ≠ 0 := htb (by omega)
  unfold bigint.divrem_knuth
  step as ⟨i1, hi1, hi1'⟩
  have hi1v : i1.val = b.val.length - 1 := by simpa [Slice.len, Slice.length] using hi1
  have hbi : i1.val < b.val.length := by omega
  step as ⟨i2, hi2⟩
  have hi2v : i2.val = lm b.val (b.val.length - 1) := by
    rw [hi2, ← hi1v]; simp [lm_of_lt _ _ hbi]
  step with norm_shift_spec i2 (by rw [hi2v]; exact htop) as ⟨s, hs, hs1, hs2⟩
  rw [hi2v] at hs1 hs2
  step with shl_limbs_spec b s hs (by scalar_tac) as ⟨v, hv, hvl⟩
  step with trim_spec' v.deref as ⟨V1, hV1l, hV1v, hV1t⟩
  simp only [deref_val] at hV1v
  obtain ⟨hn, hnorm⟩ := norm_div_facts b.val V1.val s.val htb hlb1 hs hs1 hs2 (by rw [hV1v, hv]) hV1t
  step with shl_limbs_spec a s hs (by scalar_tac) as ⟨u, hu, hul⟩
  have hVpos : 0 < val V1.val := by
    rw [hV1v, hv]; have : 0 < 2 ^ (32 * (b.val.length - 1)) := by positivity
    have : 0 < val b.val := lt_of_lt_of_le (by positivity) (trimmed_ge _ htb (by omega))
    positivity
  step as ⟨m, hm, hm1⟩
  have hmv : m.val = a.val.length - V1.val.length := by simpa [Slice.len, Slice.length] using hm
  have hnV : V1.len.val = V1.val.length := by simp
  have hbpos : 2 ^ (32 * (b.val.length - 1)) ≤ val b.val := trimmed_ge _ htb (by omega)
  have hI2 : val u.val < val V1.val * 2 ^ (32 * (m.val + 1)) := by
    rw [hu, hV1v, hv]
    have h1 := val_lt a.val
    have h2 : 2 ^ (32 * a.val.length) ≤ 2 ^ (32 * (m.val + 1)) * 2 ^ (32 * (b.val.length - 1)) := by
      rw [← pow32_add]; apply Nat.pow_le_pow_right (by norm_num); omega
    have h3 : val a.val < val b.val * 2 ^ (32 * (m.val + 1)) := by
      calc val a.val < 2 ^ (32 * a.val.length) := h1
        _ ≤ 2 ^ (32 * (m.val + 1)) * 2 ^ (32 * (b.val.length - 1)) := h2
        _ ≤ 2 ^ (32 * (m.val + 1)) * val b.val := Nat.mul_le_mul_left _ hbpos
        _ = val b.val * 2 ^ (32 * (m.val + 1)) := by ring
    calc val a.val * 2 ^ s.val < val b.val * 2 ^ (32 * (m.val + 1)) * 2 ^ s.val :=
          Nat.mul_lt_mul_of_pos_right h3 (by positivity)
      _ = val b.val * 2 ^ s.val * 2 ^ (32 * (m.val + 1)) := by ring
  have hal : a.length = a.val.length := rfl
  have hbl : b.length = b.val.length := rfl
  step with divrem_loop_spec u V1.deref V1.len m (by omega) (by simp [Slice.length])
    (by rw [deref_val]; simp; omega) (by rw [deref_val]; exact hVpos)
    (by rw [hul]; omega) (by rw [deref_val]; exact hI2) (by omega)
  simp only [deref_val] at q_post2 q_post3
  have hVlt : val V1.val < 2 ^ (32 * V1.val.length) := val_lt _
  have hu1lt : val u1.val < 2 ^ (32 * V1.val.length) := lt_trans q_post3 hVlt
  step with limbs_range_spec u1.deref 0#usize V1.len (by simp [Slice.length]; omega) (by simp) as ⟨v2, hv2, hv2l⟩
  have hv2v : val v2.val = val u1.val := by
    rw [hv2]; simp only [deref_val, List.drop_zero]
    simpa [hnV] using val_take_of_lt u1.val V1.val.length hu1lt
  have hv2len : v2.val.length = V1.val.length := by rw [hv2l]; simp [hnV]
  have hUmax : (1073741824:Nat) < Std.Usize.max := by have := usize_big; omega
  have hdl : v2.deref.length = v2.val.length := by simp [Slice.length]
  have hshx : v2.deref.length < Std.Usize.max := by rw [hdl, hv2len]; omega
  step with shr_limbs_spec v2.deref 0#usize s hs hshx (by simp) as ⟨r, hr, hrl⟩
  simp only [deref_val, List.drop_zero] at hr
  rw [hv2v] at hr
  step with trim_spec' q.deref as ⟨v3, hv3l, hv3v, hv3t⟩
  step with trim_spec' r.deref as ⟨v4, hv4l, hv4v, hv4t⟩
  simp only [deref_val] at hv3v hv4v
  rw [hu, hV1v, hv] at q_post2
  rw [hV1v, hv] at q_post3
  -- arithmetic: A * 2^s = Q * (B * 2^s) + U1, U1 < B * 2^s
  have hp : 0 < 2 ^ s.val := by positivity
  obtain ⟨D, hD, hU1, hDlt⟩ := knuth_arith (val a.val) (val b.val) (val q.val) (val u1.val)
    (2 ^ s.val) hp q_post2 q_post3
  have hrD : val r.val = D := by rw [hr, hU1]; exact Nat.mul_div_cancel _ hp
  refine ⟨?_, ?_, hv3t, hv4t⟩
  · rw [hv3v, hv4v, hrD]; exact hD
  · rw [hv4v, hrD]; exact hDlt

/-- `divrem_one`: a single-limb divisor. -/
theorem divrem_one_spec (a : Slice Std.U32) (d : Std.U32) (hd : 0 < d.val) (ha : a.length < Std.Usize.max) :
    bigint.divrem_one a d ⦃ r =>
      val a.val = val r.1.val * d.val + val r.2.val ∧ val r.2.val < d.val ∧
      Trimmed r.1.val ∧ Trimmed r.2.val ⦄ := by
  unfold bigint.divrem_one
  step with divrem_small_spec a d hd ha as ⟨q, r, hq, hr, hqt⟩
  by_cases h0 : r = 0#u32
  · have hcond : ¬ ((r != 0#u32) = true) := by simp [h0]
    rw [if_neg hcond]
    rw [WP.spec_ok]
    have hr0 : r.val = 0 := by simp [h0]
    have hnew : val (alloc.vec.Vec.new Std.U32).val = 0 := by simp [alloc.vec.Vec.new]
    refine ⟨?_, ?_, hqt, ?_⟩
    · show val a.val = val q.val * d.val + val (alloc.vec.Vec.new Std.U32).val
      rw [hnew]; omega
    · show val (alloc.vec.Vec.new Std.U32).val < d.val
      rw [hnew]; exact hd
    · intro h; simp [alloc.vec.Vec.new] at h
  · have hcond : (r != 0#u32) = true := by simpa using h0
    rw [if_pos hcond]
    have hr0 : r.val ≠ 0 := fun h => h0 (by scalar_tac)
    step*
    have hv : val rv.val = r.val := by rw [rv_post]; simp [alloc.vec.Vec.new]
    refine ⟨by rw [hv]; exact hq, by rw [hv]; exact hr, hqt, ?_⟩
    intro h
    rw [rv_post] at h ⊢
    simp [alloc.vec.Vec.new, lm]
    exact hr0

/-- `divrem_ge`: `a >= b > 0`, both trimmed. -/
theorem divrem_ge_spec (a b : Slice Std.U32) (hta : Trimmed a.val) (htb : Trimmed b.val)
    (hb : 0 < val b.val) (hle : val b.val ≤ val a.val) (hab : a.length + b.length ≤ 2 ^ 30) :
    bigint.divrem_ge a b ⦃ r =>
      val a.val = val r.1.val * val b.val + val r.2.val ∧ val r.2.val < val b.val ∧
      Trimmed r.1.val ∧ Trimmed r.2.val ⦄ := by
  unfold bigint.divrem_ge
  have hbl : b.length = b.val.length := rfl
  have hal : a.length = a.val.length := rfl
  by_cases h1 : b.len = 1#usize
  · rw [if_pos h1]
    have hlen : b.val.length = 1 := by
      have : b.len.val = 1 := by simp [h1]
      simpa [Slice.len, Slice.length] using this
    step as ⟨i1, hi1⟩
    have hbv : val b.val = i1.val := by
      obtain ⟨x, hx⟩ : ∃ x, b.val = [x] := by
        match hh : b.val, hlen with
        | [x], _ => exact ⟨x, rfl⟩
      have e : i1 = x := by rw [hi1]; exact List.getElem_of_eq hx _
      rw [hx, e]; simp [val]
    have hUmax := usize_big
    have := divrem_one_spec a i1 (by omega) (by omega)
    refine WP.spec_mono this ?_
    intro r hr
    rw [hbv]; exact hr
  · rw [if_neg h1]
    have hlen : b.val.length ≠ 1 := by
      intro h; apply h1; apply UScalar.eq_of_val_eq; simpa [Slice.len, Slice.length] using h
    have hb2 : 2 ≤ b.val.length := by
      have : b.val.length ≠ 0 := by
        intro h0; rw [List.length_eq_zero_iff.mp h0] at hb; simp [val] at hb
      omega
    exact divrem_knuth_spec a b hta htb hb2 hle hab

/-- `divrem_mag`, Knuth algorithm D end to end. -/
-- HEADLINE webfold_bigint.divrem_mag_spec
theorem divrem_mag_spec (a b : Slice Std.U32) (hb : 0 < val b.val)
    (hab : a.length + b.length ≤ 2 ^ 30) :
    bigint.divrem_mag a b ⦃ r =>
      val a.val = val r.1.val * val b.val + val r.2.val ∧ val r.2.val < val b.val ∧
      Trimmed r.1.val ∧ Trimmed r.2.val ⦄ := by
  unfold bigint.divrem_mag
  step with trim_spec' a as ⟨a', ha1, ha2, ha3⟩
  step with trim_spec' b as ⟨b', hb1, hb2, hb3⟩
  have hbl : 0 < b'.val.length := by
    by_contra h0
    have : b'.val = [] := List.length_eq_zero_iff.mp (by omega)
    rw [this] at hb2; simp [val] at hb2; omega
  have hlen0 : ¬ b'.len = 0#usize := by
    intro h; have h' : b'.len.val = 0 := by simp [h]
    have h'' : b'.len.val = b'.val.length := by simp
    omega
  rw [if_neg hlen0]
  have hal' : a'.deref.length = a'.val.length := by simp [Slice.length]
  have hbl' : b'.deref.length = b'.val.length := by simp [Slice.length]
  step with cmp_mag_spec a'.deref b'.deref as ⟨o, hlt, heq, hgt⟩
  simp only [deref_val] at hlt heq hgt
  have hlen_ab : a'.deref.length + b'.deref.length ≤ 2 ^ 30 := by
    have ha1' : a'.val.length ≤ a.length := ha1
    have hb1' : b'.val.length ≤ b.length := hb1
    rw [hal', hbl']; omega
  have hb'pos : 0 < val b'.val := by rw [hb2]; exact hb
  cases o
  · have hl := hlt.mp rfl
    show (ok (alloc.vec.Vec.new Std.U32, a') : Result _) ⦃ _ ⦄
    rw [WP.spec_ok]
    have hnew : val (alloc.vec.Vec.new Std.U32).val = 0 := by simp [alloc.vec.Vec.new]
    refine ⟨?_, ?_, ?_, ha3⟩
    · show val a.val = val (alloc.vec.Vec.new Std.U32).val * val b.val + val a'.val
      rw [hnew]; omega
    · show val a'.val < val b.val; omega
    · intro h; simp [alloc.vec.Vec.new] at h
  all_goals
    have hle : val b'.val ≤ val a'.val := by
      first
        | (have := heq.mp rfl; omega)
        | (have := hgt.mp rfl; omega)
    have := divrem_ge_spec a'.deref b'.deref (by rw [deref_val]; exact ha3) (by rw [deref_val]; exact hb3) (by rw [deref_val]; exact hb'pos) (by rw [deref_val, deref_val]; exact hle) hlen_ab
    refine WP.spec_mono this ?_
    intro r hr
    simp only [deref_val] at hr
    rw [ha2, hb2] at hr
    exact hr

/-- Signed truncating division, unconditional: `div`/`rem` of sign-magnitude pairs are
`Int.tdiv` / `Int.tmod` of the denoted integers, normalised. -/
-- HEADLINE webfold_bigint.divrem_signed_parts_spec
theorem divrem_signed_parts_spec (an : Bool) (am : Slice Std.U32) (bn : Bool)
    (bm : Slice Std.U32) (hb : 0 < val bm.val) (hab : am.length + bm.length ≤ 2 ^ 30) :
    bigint.divrem_signed_parts an am bn bm ⦃ r =>
      sval r.1 r.2.1.val = Int.tdiv (sval an am.val) (sval bn bm.val) ∧
      sval r.2.2.1 r.2.2.2.val = Int.tmod (sval an am.val) (sval bn bm.val) ∧
      Trimmed r.2.1.val ∧ Trimmed r.2.2.2.val ∧
      (r.1 = true → r.2.1.val ≠ []) ∧ (r.2.2.1 = true → r.2.2.2.val ≠ []) ⦄ := by
  apply divrem_signed_parts_of_divrem_mag an am bn bm hb
  refine WP.spec_mono (divrem_mag_spec am bm hb hab) ?_
  intro r hr
  exact ⟨hr.1, hr.2.1⟩

end webfold_bigint
