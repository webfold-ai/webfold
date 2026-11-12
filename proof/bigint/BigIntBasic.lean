import BigIntGen
import BigIntVal
open Aeneas Aeneas.Std Result ControlFlow

/-!
# `limb`, `trimmed_len`, `trim`, `zeros`, `concat`, `limbs_range`, `cmp_mag`

Theorems about the Aeneas-extracted `bigint.*` definitions (generated from the real
`src/cdp/pw/bigint.rs`). `Slice.val`/`Vec.val` are the limb lists; `val` is `BigIntVal.val`.
-/

namespace webfold_bigint

/-- The limb base `2^32` as the extraction sees it. -/
@[simp, scalar_tac_simps] theorem BASE_val : bigint.BASE.val = 4294967296 := by
  unfold bigint.BASE; rfl

theorem KARATSUBA_THRESHOLD_val : bigint.KARATSUBA_THRESHOLD.val = 32 := by
  unfold bigint.KARATSUBA_THRESHOLD; rfl

@[step] theorem limb_spec (a : Slice Std.U32) (i : Std.Usize) :
    bigint.limb a i ⦃ r => r.val = lm a.val i.val ⦄ := by
  unfold bigint.limb
  step*
  · have h' : i.val < a.val.length := by scalar_tac
    simp [lm, h', r_post]
  · have h' : ¬ i.val < a.val.length := by scalar_tac
    simp [lm, h']

@[step] theorem min_usize_spec (a b : Std.Usize) :
    bigint.min_usize a b ⦃ r => r.val = min a.val b.val ⦄ := by
  unfold bigint.min_usize
  step*
  all_goals (first | omega | scalar_tac)

@[step] theorem max_usize_spec (a b : Std.Usize) :
    bigint.max_usize a b ⦃ r => r.val = max a.val b.val ⦄ := by
  unfold bigint.max_usize
  step*
  all_goals (first | omega | scalar_tac)

/-! ### `trimmed_len` -/

theorem trimmed_len_loop_spec (v : Slice Std.U32) (n : Std.Usize)
    (hn : n.val ≤ v.length) (hv : val (v.val.take n.val) = val v.val) :
    bigint.trimmed_len_loop v n ⦃ r =>
      r.val ≤ v.length ∧ val (v.val.take r.val) = val v.val ∧
      (0 < r.val → lm v.val (r.val - 1) ≠ 0) ⦄ := by
  unfold bigint.trimmed_len_loop
  apply loop.spec_decr_nat
    (measure := fun m => m.val)
    (inv := fun m => m.val ≤ v.length ∧ val (v.val.take m.val) = val v.val)
  · intro m hm
    obtain ⟨h1, h2⟩ := hm
    unfold bigint.trimmed_len_loop.body
    step*
    · have hz := ‹i1 = 0#u32›
      have hlt : i.val < v.val.length := by scalar_tac
      have hl : lm v.val i.val = 0 := by
        rw [lm_of_lt _ _ hlt, ← i1_post]; simp [hz]
      have hsucc := val_take_succ v.val i.val
      have hmi : i.val + 1 = m.val := by scalar_tac
      rw [hmi, hl] at hsucc
      refine ⟨by scalar_tac, ?_, by scalar_tac⟩
      rw [← h2, hsucc]; simp
    · have hz := ‹¬ i1 = 0#u32›
      have hlt : i.val < v.val.length := by scalar_tac
      refine ⟨h1, h2, ?_⟩
      intro _
      have : lm v.val (m.val - 1) = (v.val[i.val]).val := by
        rw [show m.val - 1 = i.val by scalar_tac]; exact lm_of_lt _ _ hlt
      rw [this, ← i1_post]
      intro h0; apply hz; apply UScalar.eq_of_val_eq; simpa using h0
  · exact ⟨hn, hv⟩

/-- `trimmed_len v = r`: `v[..r]` has the value of `v` and its top limb is nonzero. -/
-- HEADLINE webfold_bigint.trimmed_len_spec
@[step] theorem trimmed_len_spec (v : Slice Std.U32) :
    bigint.trimmed_len v ⦃ r =>
      r.val ≤ v.length ∧ val (v.val.take r.val) = val v.val ∧
      (0 < r.val → lm v.val (r.val - 1) ≠ 0) ⦄ := by
  unfold bigint.trimmed_len
  step*
  apply trimmed_len_loop_spec
  · simp [Slice.len]
  · simp [Slice.len]

/-! ### `trim` -/

theorem trim_loop_spec (v : Slice Std.U32) (n : Std.Usize) (out : alloc.vec.Vec Std.U32)
    (i : Std.Usize) (hn : n.val ≤ v.length) (hi : i.val ≤ n.val)
    (hout : out.val = v.val.take i.val) :
    bigint.trim_loop v n out i ⦃ r => r.val = v.val.take n.val ⦄ := by
  unfold bigint.trim_loop
  apply loop.spec_decr_nat
    (measure := fun p => n.val - p.2.val)
    (inv := fun p => p.2.val ≤ n.val ∧ p.1.val = v.val.take p.2.val)
  · intro p hp
    obtain ⟨o, k⟩ := p
    obtain ⟨h1, h2⟩ := hp
    dsimp only at h1 h2 ⊢
    unfold bigint.trim_loop.body
    step*
    · have hlt : k.val < v.val.length := by scalar_tac
      refine ⟨by scalar_tac, ?_, by scalar_tac⟩
      rw [out1_post, h2, i1_post, i2_post, List.take_add_one, List.getElem?_eq_getElem hlt]
      simp
  · exact ⟨hi, hout⟩

/-- Spec of `trim`: a prefix of the input with the same value and no trailing zero limb. -/
-- HEADLINE webfold_bigint.trim_spec
@[step] theorem trim_spec (v : Slice Std.U32) :
    bigint.trim v ⦃ r =>
      ∃ k, k ≤ v.length ∧ r.val = v.val.take k ∧ val r.val = val v.val ∧ Trimmed r.val ⦄ := by
  unfold bigint.trim
  step*
  apply WP.spec_mono (trim_loop_spec v n _ 0#usize n_post (by simp) (by simp))
  intro r hr
  refine ⟨n.val, n_post, hr, ?_, ?_⟩
  · rw [hr]; exact n_post1
  · intro hpos
    have hlen : r.val.length = n.val := by rw [hr]; simp; omega
    rw [hlen] at hpos ⊢
    rw [hr, lm_take _ _ _ (by omega)]
    exact n_post2 hpos

/-- `trim` without the existential: same value, no longer, no trailing zero limb. -/
theorem trim_spec' (v : Slice Std.U32) :
    bigint.trim v ⦃ r => r.val.length ≤ v.length ∧ val r.val = val v.val ∧ Trimmed r.val ⦄ := by
  have := trim_spec v
  refine WP.spec_mono this ?_
  rintro r ⟨k, hk, hr, hv, hT⟩
  refine ⟨?_, hv, hT⟩
  rw [hr]; simp

/-! ### `zeros`, `concat`, `limbs_range` -/

@[step] theorem zeros_spec (n : Std.Usize) :
    bigint.zeros n ⦃ r => r.val = List.replicate n.val 0#u32 ∧ val r.val = 0 ⦄ := by
  unfold bigint.zeros
  step*
  exact ⟨r_post, by rw [r_post]; exact val_replicate_zero _⟩

theorem concat_loop_spec (out : alloc.vec.Vec Std.U32) (t : Slice Std.U32) (i : Std.Usize)
    (hi : i.val ≤ t.length) (hlen : out.val.length + (t.length - i.val) ≤ Std.Usize.max) :
    bigint.concat_loop out t i ⦃ r => r.val = out.val ++ t.val.drop i.val ⦄ := by
  unfold bigint.concat_loop
  apply loop.spec_decr_nat
    (measure := fun p => t.length - p.2.val)
    (inv := fun p => p.2.val ≤ t.length ∧ p.1.val.length + (t.length - p.2.val) ≤ Std.Usize.max ∧
       p.1.val ++ t.val.drop p.2.val = out.val ++ t.val.drop i.val)
  · intro p hp
    obtain ⟨o, k⟩ := p
    obtain ⟨h1, h2, h3⟩ := hp
    dsimp only at h1 h2 h3 ⊢
    unfold bigint.concat_loop.body
    step*
    · have hlt : k.val < t.val.length := by scalar_tac
      have hl1 : out1.val.length = o.val.length + 1 := by simp [out1_post]
      refine ⟨by scalar_tac, by scalar_tac, ?_, by scalar_tac⟩
      rw [out1_post, ← h3, i2_post, i3_post, List.drop_eq_getElem_cons hlt]
      simp
    · have : k.val = t.val.length := by scalar_tac
      rw [this] at h3; simpa using h3
  · exact ⟨hi, hlen, rfl⟩

@[step] theorem concat_spec (out : alloc.vec.Vec Std.U32) (t : Slice Std.U32)
    (hlen : out.val.length + t.length ≤ Std.Usize.max) :
    bigint.concat out t ⦃ r => r.val = out.val ++ t.val ⦄ := by
  unfold bigint.concat
  have := concat_loop_spec out t 0#usize (by simp) (by simpa using hlen)
  simpa using this

theorem limbs_range_loop_spec (a : Slice Std.U32) (hi : Std.Usize) (out : alloc.vec.Vec Std.U32)
    (i : Std.Usize) (lo : Nat) (hhi : hi.val ≤ a.length) (hi1 : i.val ≤ hi.val)
    (hout : out.val = (a.val.take i.val).drop lo) (hlo : lo ≤ i.val) :
    bigint.limbs_range_loop a hi out i ⦃ r => r.val = (a.val.take hi.val).drop lo ⦄ := by
  unfold bigint.limbs_range_loop
  apply loop.spec_decr_nat
    (measure := fun p => hi.val - p.2.val)
    (inv := fun p => p.2.val ≤ hi.val ∧ p.1.val = (a.val.take p.2.val).drop lo ∧ lo ≤ p.2.val)
  · intro p hp
    obtain ⟨o, k⟩ := p
    obtain ⟨h1, h2, h3⟩ := hp
    dsimp only at h1 h2 h3 ⊢
    unfold bigint.limbs_range_loop.body
    step*
    · have hlt : k.val < a.val.length := by scalar_tac
      have : (o.val).length ≤ k.val := by rw [h2]; simp
      scalar_tac
    · have hlt : k.val < a.val.length := by scalar_tac
      refine ⟨by scalar_tac, ?_, by scalar_tac, by scalar_tac⟩
      rw [out1_post, h2, i1_post, i2_post, List.take_add_one, List.getElem?_eq_getElem hlt]
      have hl : lo ≤ (a.val.take k.val).length := by simp; omega
      rw [Option.toList_some, List.drop_append_of_le_length hl]
  · exact ⟨hi1, hout, hlo⟩

/-- Wrapper: `limbs_range a lo hi` is `a[lo..hi]`. -/
@[step] theorem limbs_range_spec (a : Slice Std.U32) (lo hi : Std.Usize)
    (hhi : hi.val ≤ a.length) (hlo : lo.val ≤ hi.val) :
    bigint.limbs_range a lo hi ⦃ r =>
      r.val = (a.val.take hi.val).drop lo.val ∧ r.val.length = hi.val - lo.val ⦄ := by
  unfold bigint.limbs_range
  have := limbs_range_loop_spec a hi (alloc.vec.Vec.new Std.U32) lo lo.val hhi hlo
    (by simp [alloc.vec.Vec.new]) le_rfl
  refine WP.spec_mono this ?_
  intro r hr
  refine ⟨hr, ?_⟩
  have hh : hi.val ≤ a.val.length := hhi
  rw [hr]; simp; omega

/-! ### `cmp_mag` -/

theorem cmp_mag_loop_spec (a b : Slice Std.U32) (i : Std.Usize) (n : Nat)
    (hna : n ≤ a.length) (hnb : n ≤ b.length) (hi : i.val ≤ n)
    (hag : ∀ k, i.val ≤ k → k < n → lm a.val k = lm b.val k) :
    bigint.cmp_mag_loop a b i ⦃ r =>
      r.val ≤ n ∧ (∀ k, r.val ≤ k → k < n → lm a.val k = lm b.val k) ∧
      (0 < r.val → lm a.val (r.val - 1) ≠ lm b.val (r.val - 1)) ⦄ := by
  unfold bigint.cmp_mag_loop
  apply loop.spec_decr_nat
    (measure := fun m => m.val)
    (inv := fun m => m.val ≤ n ∧ ∀ k, m.val ≤ k → k < n → lm a.val k = lm b.val k)
  · intro m hm
    obtain ⟨h1, h2⟩ := hm
    unfold bigint.cmp_mag_loop.body
    step*
    · have heq := ‹i2 = i3›
      have hlta : i1.val < a.val.length := by scalar_tac
      have hltb : i1.val < b.val.length := by scalar_tac
      refine ⟨by scalar_tac, ?_, by scalar_tac⟩
      intro k hk1 hk2
      by_cases hk : k = i1.val
      · subst hk
        rw [lm_of_lt _ _ hlta, lm_of_lt _ _ hltb, ← i2_post, ← i3_post, heq]
      · exact h2 k (by scalar_tac) hk2
    · have hne := ‹¬ i2 = i3›
      have hlta : i1.val < a.val.length := by scalar_tac
      have hltb : i1.val < b.val.length := by scalar_tac
      refine ⟨h1, h2, ?_⟩
      intro _
      rw [show m.val - 1 = i1.val by scalar_tac, lm_of_lt _ _ hlta, lm_of_lt _ _ hltb,
        ← i2_post, ← i3_post]
      intro h0; apply hne; apply UScalar.eq_of_val_eq; exact h0
  · exact ⟨hi, hag⟩

theorem val_lt_of_trimmed_len_lt (a b : List Std.U32) (la lb : Nat) (hla : la ≤ a.length)
    (hlb : lb ≤ b.length) (ha1 : val (a.take la) = val a) (hb1 : val (b.take lb) = val b)
    (hb2 : 0 < lb → lm b (lb - 1) ≠ 0) (h : la < lb) : val a < val b := by
  have h1 := val_take_lt_pow a la
  have h2 := trimmed_prefix_ge b lb hlb hb2 (by omega)
  have h3 : 2 ^ (32 * la) ≤ 2 ^ (32 * (lb - 1)) := Nat.pow_le_pow_right (by norm_num) (by omega)
  rw [ha1] at h1; rw [hb1] at h2; omega

/-- `cmp_mag` returns `lt`/`eq`/`gt` exactly when `val a <`/`=`/`>` `val b`. -/
-- HEADLINE webfold_bigint.cmp_mag_spec
@[step] theorem cmp_mag_spec (a b : Slice Std.U32) :
    bigint.cmp_mag a b ⦃ r =>
      (r = Ordering.lt ↔ val a.val < val b.val) ∧
      (r = Ordering.eq ↔ val a.val = val b.val) ∧
      (r = Ordering.gt ↔ val b.val < val a.val) ⦄ := by
  unfold bigint.cmp_mag
  step*
  · have := val_lt_of_trimmed_len_lt a.val b.val la.val lb.val la_post lb_post la_post1 lb_post1
      lb_post2 (by scalar_tac)
    exact ⟨iff_of_true trivial this, iff_of_false (by decide) (by omega), iff_of_false (by decide) (by omega)⟩
  · have := val_lt_of_trimmed_len_lt b.val a.val lb.val la.val lb_post la_post lb_post1 la_post1
      la_post2 (by scalar_tac)
    exact ⟨iff_of_false (by decide) (by omega), iff_of_false (by decide) (by omega), iff_of_true trivial this⟩
  · have hlen : la.val = lb.val := by scalar_tac
    have hla' : la.val ≤ a.val.length := la_post
    have hlb' : lb.val ≤ b.val.length := lb_post
    have hxa : (a.val.take la.val).length = la.val := by simp; omega
    have hxb : (b.val.take la.val).length = la.val := by simp; omega
    have hagree_pre : ∀ k, la.val ≤ k → k < la.val → lm a.val k = lm b.val k := by
      intro k h1 h2; omega
    step with cmp_mag_loop_spec a b la la.val hla' (by omega) le_rfl hagree_pre as ⟨r, hr1, hr2, hr3⟩
    have hpre : ∀ k, r.val ≤ k → k < la.val →
        lm (a.val.take la.val) k = lm (b.val.take la.val) k := by
      intro k h1 h2
      rw [lm_take _ _ _ h2, lm_take _ _ _ h2]; exact hr2 k h1 h2
    by_cases hr0 : r = 0#usize
    · rw [if_pos hr0, WP.spec_ok]
      have hr0' : r.val = 0 := by scalar_tac
      have hv : val (a.val.take la.val) = val (b.val.take la.val) :=
        val_eq_of_lm_eq _ _ (by omega) (fun k hk => hpre k (by omega) (by omega))
      have hbeq : val b.val = val a.val := by rw [← lb_post1, ← hlen, ← hv, la_post1]
      exact ⟨iff_of_false (by decide) (by omega), iff_of_true rfl hbeq.symm,
        iff_of_false (by decide) (by omega)⟩
    · rw [if_neg hr0]
      have hr0' : 0 < r.val := by scalar_tac
      step*
      · -- a[r-1] < b[r-1]
        have hlt : lm a.val (r.val - 1) < lm b.val (r.val - 1) := by
          have hia : i1.val < a.val.length := by scalar_tac
          have hib : i1.val < b.val.length := by scalar_tac
          rw [show r.val - 1 = i1.val by scalar_tac, lm_of_lt _ _ hia, lm_of_lt _ _ hib,
            ← i2_post, ← i3_post]
          scalar_tac
        have := val_lt_of_top_diff (a.val.take la.val) (b.val.take la.val) la.val r.val hxa hxb
          hr1 hr0' hpre (by rw [lm_take _ _ _ (by omega), lm_take _ _ _ (by omega)]; exact hlt)
        rw [la_post1, hlen, lb_post1] at this
        exact ⟨iff_of_true trivial this, iff_of_false (by decide) (by omega),
          iff_of_false (by decide) (by omega)⟩
      · have hne := hr3 hr0'
        have hgt : lm b.val (r.val - 1) < lm a.val (r.val - 1) := by
          have hia : i1.val < a.val.length := by scalar_tac
          have hib : i1.val < b.val.length := by scalar_tac
          rw [show r.val - 1 = i1.val by scalar_tac] at hne ⊢
          rw [lm_of_lt _ _ hia, lm_of_lt _ _ hib, ← i2_post, ← i3_post] at hne ⊢
          have : ¬ i2 = i3 := fun h => hne (by rw [h])
          scalar_tac
        have := val_lt_of_top_diff (b.val.take la.val) (a.val.take la.val) la.val r.val hxb hxa
          hr1 hr0' (fun k h1 h2 => (hpre k h1 h2).symm)
          (by rw [lm_take _ _ _ (by omega), lm_take _ _ _ (by omega)]; exact hgt)
        rw [la_post1, hlen, lb_post1] at this
        exact ⟨iff_of_false (by decide) (by omega), iff_of_false (by decide) (by omega),
          iff_of_true trivial this⟩

end webfold_bigint
