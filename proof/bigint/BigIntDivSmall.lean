import BigIntGen
import BigIntVal
import BigIntBasic
import BigIntMul
open Aeneas Aeneas.Std Result ControlFlow

/-!
# `divrem_small`

Division of a limb vector by a single nonzero limb: `val a = val q * d + r`, `r < d`.
-/

namespace webfold_bigint

theorem divrem_small_loop_spec (a : Slice Std.U32) (dd : Std.U64) (q : alloc.vec.Vec Std.U32)
    (rem : Std.U64) (i : Std.Usize)
    (hd : 0 < dd.val) (hd32 : dd.val < 2 ^ 32) (hrem : rem.val < dd.val)
    (hi : i.val ≤ a.length) (hq : q.val.length = a.length)
    (hz : ∀ j, j < i.val → lm q.val j = 0)
    (hinv : val q.val * dd.val + 2 ^ (32 * i.val) * rem.val =
      2 ^ (32 * i.val) * val (a.val.drop i.val)) :
    bigint.divrem_small_loop a dd q rem i ⦃ r =>
      r.1.val.length = a.length ∧ r.2.val < dd.val ∧ val r.1.val * dd.val + r.2.val = val a.val ⦄ := by
  unfold bigint.divrem_small_loop
  apply loop.spec_decr_nat
    (measure := fun p => p.2.2.val)
    (inv := fun p => p.2.2.val ≤ a.length ∧ p.1.val.length = a.length ∧ p.2.1.val < dd.val ∧
       (∀ j, j < p.2.2.val → lm p.1.val j = 0) ∧
       val p.1.val * dd.val + 2 ^ (32 * p.2.2.val) * p.2.1.val =
         2 ^ (32 * p.2.2.val) * val (a.val.drop p.2.2.val))
  · intro p hp
    obtain ⟨o, r, k⟩ := p
    obtain ⟨h1, h2, h3, h4, h5⟩ := hp
    dsimp only at h1 h2 h3 h4 h5 ⊢
    unfold bigint.divrem_small_loop.body
    step*
    · have hk0 : 0 < k.val := by have := ‹k > 0#usize›; scalar_tac
      have hk1 : i1.val + 1 = k.val := by omega
      have hlt0 : i1.val < a.length := by omega
      have hlt : i1.val < a.val.length := hlt0
      have hai : i3.val = lm a.val i1.val := by rw [i3_post, lm_of_lt _ _ hlt]
      have hai32 := u32_lt i3
      have hi4 : i4.val = i3.val := by rw [i4_post]; simp
      have hcur : cur.val = r.val * 2 ^ 32 + i3.val := by
        rw [cur_post, i2_post, hi4, BASE_val]; norm_num
      have hcurlt : cur.val < dd.val * 2 ^ 32 := by
        rw [hcur]; nlinarith
      have hi5lt : i5.val < 2 ^ 32 := by
        rw [i5_post, Nat.div_lt_iff_lt_mul hd]; rw [Nat.mul_comm]; exact hcurlt
      have hi6 : i6.val = i5.val := by
        rw [i6_post]; simp [UScalar.cast_val_eq]; omega
      have hset : (index_mut_back i6).val = o.val.set i1.val i6 := by
        rw [index_mut_back_post, alloc.vec.Vec.set_val_eq]
      have hlts : i1.val < o.val.length := by omega
      have hvs := val_set o.val i1.val i6 hlts
      have ho0 : (o.val[i1.val]).val = 0 := by
        have := h4 i1.val (by omega)
        rw [lm_of_lt _ _ hlts] at this; exact this
      rw [ho0, zero_mul, add_zero] at hvs
      have hdm := Nat.div_add_mod cur.val dd.val
      have hd1 := val_drop_succ a.val i1.val
      rw [hk1] at hd1
      have hpw : 2 ^ (32 * k.val) = 2 ^ (32 * i1.val) * 2 ^ 32 := by
        rw [← hk1, show 32 * (i1.val + 1) = 32 * i1.val + 32 by ring, pow_add]
      refine ⟨by omega, by rw [hset]; simp; exact h2, by rw [rem1_post]; exact Nat.mod_lt _ hd, ?_, ?_, by omega⟩
      · intro j hj
        rw [hset, lm_set_ne _ _ _ _ (by omega)]
        exact h4 j (by omega)
      · rw [hset, hvs]
        rw [hpw] at h5
        have e1 : 2 ^ (32 * i1.val) * cur.val = 2 ^ (32 * i1.val) * (r.val * 2 ^ 32) +
            2 ^ (32 * i1.val) * i3.val := by rw [hcur]; ring
        have e2 : 2 ^ (32 * i1.val) * cur.val = 2 ^ (32 * i1.val) * (i6.val * dd.val) +
            2 ^ (32 * i1.val) * rem1.val := by
          conv_lhs => rw [← hdm]
          rw [hi6, i5_post, rem1_post]; ring
        have e3 : 2 ^ (32 * i1.val) * val (a.val.drop i1.val) =
            2 ^ (32 * i1.val) * lm a.val i1.val +
            2 ^ (32 * i1.val) * 2 ^ 32 * val (a.val.drop k.val) := by rw [hd1]; ring
        rw [← hai] at e3
        generalize 2 ^ (32 * i1.val) = P at *
        nlinarith only [h5, e1, e2, e3]
    · have hk : k.val = 0 := by
        have : ¬ k > 0#usize := ‹¬ k > 0#usize›
        scalar_tac
      refine ⟨h2, h3, ?_⟩
      rw [hk] at h5; simpa using h5
  · exact ⟨hi, hq, hrem, hz, hinv⟩

-- HEADLINE webfold_bigint.divrem_small_spec
/-- `divrem_small a d` (`d ≠ 0`): `val a = val q * d + r`, `r < d`, and `q` has no trailing zero limb. -/
@[step] theorem divrem_small_spec (a : Slice Std.U32) (d : Std.U32) (hd : 0 < d.val)
    (ha : a.length < Std.Usize.max) :
    bigint.divrem_small a d ⦃ r =>
      val a.val = val r.1.val * d.val + r.2.val ∧ r.2.val < d.val ∧ Trimmed r.1.val ⦄ := by
  unfold bigint.divrem_small
  have hdne : ¬ d = 0#u32 := fun h => by simp [h] at hd
  rw [if_neg hdne]
  step*
  step with divrem_small_loop_spec a dd q 0#u64 (Slice.len a) (by rw [dd_post]; simpa using hd)
    (by rw [dd_post]; simpa using u32_lt d) (by rw [dd_post]; simp; exact hd)
    (by simp [Slice.len]) (by simp [q_post]) (by intro j hj; rw [q_post]; exact lm_replicate_zero _ _)
    (by simp [q_post, val_replicate_zero, Slice.len])
  step*
  rename_i x
  rw [deref_val] at v_post2
  have hdd : dd.val = d.val := by rw [dd_post]; simp
  have hrd : rem.val < d.val := by rw [← hdd]; exact q1_post1
  have hi2 : i2.val = rem.val := by
    rw [i2_post]; simp [UScalar.cast_val_eq]; have := u32_lt d; omega
  rw [v_post2, hi2]
  refine ⟨?_, by omega, v_post3⟩
  rw [hdd] at q1_post2; omega

end webfold_bigint
