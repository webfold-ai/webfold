import BigIntParse
import BigIntDivSmall
import BigIntBasic
open Aeneas Aeneas.Std Result ControlFlow

namespace webfold_bigint

/-- Little-endian value of a digit string: `valLE radix [b0, b1, ..] = d0 + radix * (d1 + ...)`. -/
def valLE (radix : Nat) : List Std.U8 → Nat
  | [] => 0
  | b :: bs => (digr radix b.val).getD 0 + radix * valLE radix bs

/-- Every byte is a lowercase digit character `chr36 d` with `d < radix`. -/
def Chars (radix : Nat) (l : List Std.U8) : Prop := ∀ b ∈ l, ∃ d, d < radix ∧ b.val = chr36 d

/-- Little-endian base-`c` value of a list of groups. -/
def gvle (c : Nat) : List Std.U32 → Nat
  | [] => 0
  | g :: gs => g.val + c * gvle c gs

theorem gvle_snoc (c : Nat) (gs : List Std.U32) (g : Std.U32) :
    gvle c (gs ++ [g]) = gvle c gs + c ^ gs.length * g.val := by
  induction gs with
  | nil => simp [gvle]
  | cons h t ih => simp only [List.cons_append, gvle, ih, List.length_cons, pow_succ]; ring

theorem valLE_append (radix : Nat) (l1 l2 : List Std.U8) :
    valLE radix (l1 ++ l2) = valLE radix l1 + radix ^ l1.length * valLE radix l2 := by
  induction l1 with
  | nil => simp [valLE]
  | cons b t ih => simp only [List.cons_append, valLE, ih, List.length_cons, pow_succ]; ring

theorem digr_chr36 {radix d : Nat} (h36 : radix ≤ 36) (hd : d < radix) :
    digr radix (chr36 d) = some d := by
  unfold chr36 digr
  split_ifs <;> first | omega | (simp only [Option.some.injEq]; omega)

theorem Chars.valid {radix : Nat} {l : List Std.U8} (h36 : radix ≤ 36) (h : Chars radix l) :
    Valid radix l := by
  intro b hb
  obtain ⟨d, hd, hb'⟩ := h b hb
  rw [hb', digr_chr36 h36 hd]; rfl

theorem valLE_lt {radix : Nat} (hr : 2 ≤ radix) (l : List Std.U8) (hv : Valid radix l) :
    valLE radix l < radix ^ l.length := by
  induction l with
  | nil => simp [valLE]
  | cons b t ih =>
    have hb : (digr radix b.val).isSome := hv b (by simp)
    have ht : Valid radix t := fun x hx => hv x (by simp [hx])
    have h1 := ih ht
    obtain ⟨d, hd⟩ := Option.isSome_iff_exists.1 hb
    have hdl := digr_lt hd
    simp only [valLE, hd, Option.getD_some, List.length_cons, pow_succ]
    nlinarith

theorem to_groups_loop_spec (chunk : Std.U32) (m groups : alloc.vec.Vec Std.U32) (N : Nat)
    (h2 : 2 ≤ chunk.val) (hT : Trimmed m.val) (hg : ∀ g ∈ groups.val, g.val < chunk.val)
    (hN : N + 1 < Std.Usize.max) (hP : chunk.val ^ groups.val.length * val m.val ≤ 2 ^ N)
    (hgl0 : groups.val.length ≤ N + 1) :
    bigint.to_groups_loop chunk m groups ⦃ r =>
      (∀ g ∈ r.val, g.val < chunk.val) ∧ r.val.length ≤ N + 1 ∧
      gvle chunk.val r.val = gvle chunk.val groups.val + chunk.val ^ groups.val.length * val m.val ⦄ := by
  unfold bigint.to_groups_loop
  apply loop.spec_decr_nat
    (measure := fun q => val q.1.val)
    (inv := fun q => Trimmed q.1.val ∧ (∀ g ∈ q.2.val, g.val < chunk.val) ∧
      chunk.val ^ q.2.val.length * val q.1.val ≤ 2 ^ N ∧ q.2.val.length ≤ N + 1 ∧
      gvle chunk.val groups.val + chunk.val ^ groups.val.length * val m.val =
        gvle chunk.val q.2.val + chunk.val ^ q.2.val.length * val q.1.val)
  · intro q hq
    obtain ⟨m0, g0⟩ := q
    obtain ⟨h1, h3, h4, h4', h5⟩ := hq
    dsimp only at h1 h3 h4 h4' h5 ⊢
    unfold bigint.to_groups_loop.body
    have hlen : m0.len.val = m0.val.length := by simp
    by_cases hz : m0.val.length = 0
    · have hne : ¬ ((m0.len != 0#usize) = true) := by
        simp only [bne_iff_ne, ne_eq, not_not]
        exact UScalar.eq_of_val_eq (by simpa [hlen] using hz)
      simp only [hne]
      have hm0 : m0.val = [] := List.length_eq_zero_iff.1 hz
      rw [hm0] at h5
      simp only [val_nil, mul_zero, add_zero] at h5
      exact ⟨h3, h4', h5.symm⟩
    · have hne : (m0.len != 0#usize) = true := by
        simp only [bne_iff_ne, ne_eq]
        intro h; apply hz; rw [← hlen, h]; simp
      simp only [hne, if_true]
      have hpos : 0 < m0.val.length := Nat.pos_of_ne_zero hz
      have hge := trimmed_ge m0.val h1 hpos
      have hvpos : 0 < val m0.val := lt_of_lt_of_le (Nat.two_pow_pos _) hge
      have hcp : 1 ≤ chunk.val ^ g0.val.length := Nat.one_le_pow _ _ (by omega)
      have hvle : val m0.val ≤ 2 ^ N := le_trans (Nat.le_mul_of_pos_left _ hcp) h4
      have hlt : 32 * (m0.val.length - 1) ≤ N := by
        have := le_trans hge hvle
        exact (Nat.pow_le_pow_iff_right (by norm_num)).1 this
      have hdl : m0.deref.length < Usize.max := by
        have : m0.deref.length = m0.val.length := by simp [alloc.vec.Vec.deref, Slice.length]
        omega
      have hgl : g0.val.length ≤ N := by
        have h6 : chunk.val ^ g0.val.length ≤ 2 ^ N :=
          le_trans (Nat.le_mul_of_pos_right _ hvpos) h4
        have h7 : 2 ^ g0.val.length ≤ chunk.val ^ g0.val.length :=
          Nat.pow_le_pow_left h2 _
        exact (Nat.pow_le_pow_iff_right (by norm_num)).1 (le_trans h7 h6)
      step with divrem_small_spec m0.deref chunk (by omega) hdl
      step*
      have hd0 : m0.deref.val = m0.val := by simp [alloc.vec.Vec.deref]
      rw [hd0] at q_post
      have hgl1 : groups1.val.length = g0.val.length + 1 := by rw [groups1_post]; simp
      have hqm : val q.val < val m0.val := by
        have : val q.val * 2 ≤ val q.val * chunk.val := Nat.mul_le_mul_left _ h2
        omega
      have hq1 : chunk.val * val q.val ≤ val m0.val := by
        rw [q_post]; nlinarith [Nat.zero_le r.val]
      refine ⟨q_post2, ?_, ?_, ?_, ?_, hqm⟩
      · intro g hg'; rw [groups1_post] at hg'
        rcases List.mem_append.1 hg' with h | h
        · exact h3 g h
        · simp at h; rw [h]; exact q_post1
      · rw [hgl1, pow_succ]
        calc chunk.val ^ g0.val.length * chunk.val * val q.val
            = chunk.val ^ g0.val.length * (chunk.val * val q.val) := by ring
          _ ≤ chunk.val ^ g0.val.length * val m0.val := Nat.mul_le_mul_left _ hq1
          _ ≤ 2 ^ N := h4
      · rw [hgl1]; omega
      · rw [h5, groups1_post, gvle_snoc]
        simp only [List.length_append, List.length_singleton, pow_succ]
        rw [q_post]; ring
  · exact ⟨hT, hg, hP, hgl0, rfl⟩

/-- `to_groups mag chunk`: little-endian base-`chunk` groups of `mag`, each below `chunk`. -/
-- HEADLINE webfold_bigint.to_groups_spec
theorem to_groups_spec (mag : Slice Std.U32) (chunk : Std.U32) (h2 : 2 ≤ chunk.val)
    (hl : mag.length ≤ 2 ^ 20) :
    bigint.to_groups mag chunk ⦃ r =>
      (∀ g ∈ r.val, g.val < chunk.val) ∧ r.val.length ≤ 32 * mag.length + 1 ∧
      gvle chunk.val r.val = val mag.val ⦄ := by
  unfold bigint.to_groups
  step with trim_spec' mag
  have hmax : (2 : Nat) ^ 25 + 1 < Usize.max := by scalar_tac
  have hvl : val m.val < 2 ^ (32 * mag.length) := by
    refine lt_of_lt_of_le (val_lt _) (Nat.pow_le_pow_right (by norm_num) ?_)
    have := m_post; omega
  have := to_groups_loop_spec chunk m (alloc.vec.Vec.new Std.U32) (32 * mag.length) h2 m_post2
    (by simp [alloc.vec.Vec.new]) (by omega) (by simpa [alloc.vec.Vec.new] using hvl.le)
    (by simp [alloc.vec.Vec.new])
  refine WP.spec_mono this ?_
  intro r hr
  refine ⟨hr.1, hr.2.1, ?_⟩
  rw [hr.2.2]; simp [alloc.vec.Vec.new, gvle, m_post1]

/-- `push_group_digits out g radix k` appends the `k` low digits of `g` (little-endian, lowercase,
zero padded). -/
-- HEADLINE webfold_bigint.push_group_digits_spec
theorem push_group_digits_spec (out : alloc.vec.Vec Std.U8) (g radix : Std.U32) (k : Std.Usize)
    (h2 : 2 ≤ radix.val) (h36 : radix.val ≤ 36) (hsz : out.val.length + k.val < Std.Usize.max) :
    bigint.push_group_digits out g radix k ⦃ r =>
      ∃ cs, r.val = out.val ++ cs ∧ cs.length = k.val ∧ Chars radix.val cs ∧
        valLE radix.val cs = g.val % radix.val ^ k.val ⦄ := by
  unfold bigint.push_group_digits bigint.push_group_digits_loop
  apply loop.spec_decr_nat
    (measure := fun q => k.val - q.2.2.val)
    (inv := fun q => q.2.2.val ≤ k.val ∧ ∃ cs, q.1.val = out.val ++ cs ∧ cs.length = q.2.2.val ∧
      Chars radix.val cs ∧ g.val = valLE radix.val cs + radix.val ^ q.2.2.val * q.2.1.val)
  · intro q hq
    obtain ⟨o0, x0, i0⟩ := q
    obtain ⟨h1, cs, h3, h4, h5, h6⟩ := hq
    dsimp only at h1 h3 h4 h5 h6 ⊢
    unfold bigint.push_group_digits_loop.body
    by_cases hi : i0 < k
    · have hi' : i0.val < k.val := by scalar_tac
      rw [if_pos hi]
      have hrne : radix.val ≠ 0 := by omega
      have hmod : x0.val % radix.val < radix.val := Nat.mod_lt _ (by omega)
      step*
      have hi1 : i1.val < radix.val := by rw [i1_post]; exact hmod
      have hdig := digr_chr36 h36 hi1
      refine ⟨by omega, ⟨cs ++ [i2], ?_, ?_, ?_, ?_⟩, by omega⟩
      · rw [out1_post, h3]; simp
      · simp [h4, i3_post]
      · intro b hb
        rcases List.mem_append.1 hb with h | h
        · exact h5 b h
        · simp at h; subst h; exact ⟨i1.val, hi1, i2_post⟩
      · rw [valLE_append, h4, i3_post, x1_post]
        have : valLE radix.val [i2] = i1.val := by
          simp [valLE, i2_post, hdig]
        rw [this, i1_post, h6, pow_succ]
        have := Nat.mod_add_div x0.val radix.val
        calc valLE radix.val cs + radix.val ^ i0.val * x0.val
            = valLE radix.val cs + radix.val ^ i0.val * (x0.val % radix.val + radix.val * (x0.val / radix.val)) := by rw [this]
          _ = _ := by ring
    · have hi' : ¬ i0.val < k.val := by scalar_tac
      rw [if_neg hi]
      step*
      have hik : i0.val = k.val := by omega
      refine ⟨cs, h3, by omega, h5, ?_⟩
      have hv := valLE_lt (by omega) cs (Chars.valid h36 h5)
      rw [h4] at hv
      rw [hik] at hv h6
      rw [h6, Nat.add_mul_mod_self_left, Nat.mod_eq_of_lt hv]
  · exact ⟨by simp, [], by simp, by simp, fun b hb => by simp at hb, by simp [valLE]⟩

theorem gvle_take_succ (c : Nat) (gs : List Std.U32) (i : Nat) (h : i < gs.length) :
    gvle c (gs.take (i + 1)) = gvle c (gs.take i) + c ^ i * gs[i].val := by
  have : gs.take (i + 1) = gs.take i ++ [gs[i]] := by
    rw [List.take_add_one]; simp [List.getElem?_eq_getElem h]
  rw [this, gvle_snoc]; simp [List.length_take, Nat.min_eq_left h.le]

/-- `groups_digits_le groups radix k`: the zero-padded little-endian digits of every group. -/
-- HEADLINE webfold_bigint.groups_digits_le_spec
theorem groups_digits_le_spec (groups : Slice Std.U32) (radix : Std.U32) (k : Std.Usize)
    (h2 : 2 ≤ radix.val) (h36 : radix.val ≤ 36)
    (hg : ∀ g ∈ groups.val, g.val < radix.val ^ k.val)
    (hsz : groups.length * k.val < Std.Usize.max) :
    bigint.groups_digits_le groups radix k ⦃ r =>
      Chars radix.val r.val ∧ r.val.length = groups.length * k.val ∧
      valLE radix.val r.val = gvle (radix.val ^ k.val) groups.val ⦄ := by
  unfold bigint.groups_digits_le bigint.groups_digits_le_loop
  apply loop.spec_decr_nat
    (measure := fun q => groups.length - q.2.val)
    (inv := fun q => q.2.val ≤ groups.length ∧ Chars radix.val q.1.val ∧
      q.1.val.length = q.2.val * k.val ∧
      valLE radix.val q.1.val = gvle (radix.val ^ k.val) (groups.val.take q.2.val))
  · intro q hq
    obtain ⟨o0, i0⟩ := q
    obtain ⟨h1, h3, h4, h5⟩ := hq
    dsimp only at h1 h3 h4 h5 ⊢
    unfold bigint.groups_digits_le_loop.body
    have hlen : (Slice.len groups).val = groups.length := by simp
    by_cases hi : i0 < Slice.len groups
    · have hi' : i0.val < groups.length := by scalar_tac
      simp only [hi, if_true]
      have hmul : (i0.val + 1) * k.val ≤ groups.length * k.val := Nat.mul_le_mul_right _ hi'
      have hgi : groups.val[i0.val].val < radix.val ^ k.val := hg _ (List.getElem_mem hi')
      step*
      have hroom : o0.val.length + k.val < Std.Usize.max := by
        rw [h4]; have : (i0.val + 1) * k.val = i0.val * k.val + k.val := by ring
        omega
      step with push_group_digits_spec o0 i2 radix k h2 h36 hroom as ⟨ov, cs, hcs1, hcs2, hcs3, hcs4⟩
      step*
      have hgi2 : i2.val < radix.val ^ k.val := by rw [i2_post]; exact hgi
      have hcsv : valLE radix.val ov = i2.val := by rw [hcs4, Nat.mod_eq_of_lt hgi2]
      refine ⟨by omega, ?_, ?_, ?_, by omega⟩
      · rw [hcs1]; intro b hb
        rcases List.mem_append.1 hb with h | h
        · exact h3 b h
        · exact hcs3 b h
      · rw [hcs1]; simp [h4, hcs2, i3_post]; ring
      · rw [i3_post, hcs1, valLE_append, h4, hcsv, h5, gvle_take_succ _ _ _ hi', i2_post, pow_mul']
    · have hi' : ¬ i0.val < groups.length := by scalar_tac
      simp only [hi, if_false]
      step*
      have : i0.val = groups.length := by omega
      rw [this] at h4 h5
      refine ⟨h3, h4, ?_⟩
      rw [h5]; simp
  · exact ⟨by simp, fun b hb => by simp [alloc.vec.Vec.new] at hb, by simp [alloc.vec.Vec.new],
      by simp [alloc.vec.Vec.new, valLE, gvle]⟩

/-! ### `format_digits`: strip the most significant zero digits, then reverse -/

theorem format_loop0_spec (le : alloc.vec.Vec Std.U8) (n : Std.Usize)
    (hn : n.val ≤ le.val.length) :
    bigint.format_digits_loop0 le n ⦃ r =>
      r.val ≤ n.val ∧ (∀ b ∈ (le.val.take n.val).drop r.val, b.val = 48) ∧
      (r.val = 0 ∨ ∃ h : r.val - 1 < le.val.length, (le.val[r.val - 1]).val ≠ 48) ⦄ := by
  unfold bigint.format_digits_loop0
  apply loop.spec_decr_nat
    (measure := fun q => q.val)
    (inv := fun q => q.val ≤ n.val ∧ (∀ b ∈ (le.val.take n.val).drop q.val, b.val = 48))
  · intro j hj
    obtain ⟨h1, h2⟩ := hj
    unfold bigint.format_digits_loop0.body
    by_cases hp : j > 0#usize
    · have hp' : 0 < j.val := by scalar_tac
      rw [if_pos hp]
      step*
      have hij : i.val + 1 = j.val := by omega
      have hL : i.val < (le.val.take n.val).length := by simp; omega
      refine ⟨by omega, ?_, by omega⟩
      rw [List.drop_eq_getElem_cons hL]
      intro b hb
      rcases List.mem_cons.1 hb with h | h
      · rw [h]; simp only [List.getElem_take]
        have : (le.val[i.val]).val = 48 := by rw [← i1_post]; simp [‹i1 = 48#u8›]
        exact this
      · rw [hij] at h; exact h2 b h
    · have hp' : j.val = 0 := by scalar_tac
      rw [if_neg hp]
      step*
  · exact ⟨le_refl _, fun b hb => by simp at hb⟩

theorem format_loop1_spec (le : alloc.vec.Vec Std.U8) (n0 : Std.Usize) (n : Std.Usize)
    (out : alloc.vec.Vec Std.U8) (hn : n0.val ≤ le.val.length) (hnn : n.val ≤ n0.val)
    (hout : out.val = ((le.val.take n0.val).drop n.val).reverse)
    (hsz : n0.val < Std.Usize.max) :
    bigint.format_digits_loop1 le n out ⦃ r => r.val = (le.val.take n0.val).reverse ⦄ := by
  unfold bigint.format_digits_loop1
  apply loop.spec_decr_nat
    (measure := fun q => q.1.val)
    (inv := fun q => q.1.val ≤ n0.val ∧ q.2.val = ((le.val.take n0.val).drop q.1.val).reverse)
  · intro q hq
    obtain ⟨j, o0⟩ := q
    obtain ⟨h1, h2⟩ := hq
    dsimp only at h1 h2 ⊢
    unfold bigint.format_digits_loop1.body
    by_cases hp : j > 0#usize
    · have hp' : 0 < j.val := by scalar_tac
      rw [if_pos hp]
      have hlen : (le.val.take n0.val).length = n0.val := by simp; omega
      have hL : j.val - 1 < (le.val.take n0.val).length := by omega
      have hol : o0.val.length ≤ n0.val := by
        rw [h2]; simp [List.length_drop, hlen]
      step*
      refine ⟨by omega, ?_, by omega⟩
      rw [out1_post, h2]
      have hij : n1.val + 1 = j.val := by omega
      rw [List.drop_eq_getElem_cons (by omega : n1.val < (le.val.take n0.val).length)]
      simp only [List.reverse_cons, List.getElem_take]
      rw [hij, i_post]
    · have hp' : j.val = 0 := by scalar_tac
      rw [if_neg hp]
      step*
      rw [h2, hp']; simp
  · exact ⟨hnn, hout⟩

theorem valB_eq_valLE_reverse (radix : Nat) (l : List Std.U8) :
    valB radix l = valLE radix l.reverse := by
  induction l using List.reverseRecOn with
  | nil => simp [valB, foldv, valLE]
  | append_singleton l b ih =>
    rw [valB_snoc, ih]; simp [valLE]; ring

theorem valLE_zeros {radix : Nat} (h1 : 1 ≤ radix) (l : List Std.U8) (h : ∀ b ∈ l, b.val = 48) :
    valLE radix l = 0 := by
  induction l with
  | nil => simp [valLE]
  | cons b t ih =>
    have hb := h b (by simp)
    have ht := ih (fun x hx => h x (by simp [hx]))
    have : digr radix b.val = some 0 := by
      unfold digr; rw [hb]; simp; omega
    simp [valLE, this, ht]

theorem valLE_take_zeros {radix : Nat} (h1 : 1 ≤ radix) (l : List Std.U8) (r n : Nat) (hrn : r ≤ n)
    (hz : ∀ b ∈ (l.take n).drop r, b.val = 48) :
    valLE radix (l.take n) = valLE radix (l.take r) := by
  have e : l.take n = l.take r ++ (l.take n).drop r := by
    conv_lhs => rw [← List.take_append_drop r (l.take n)]
    rw [List.take_take, Nat.min_eq_left hrn]
  have hlen : (l.take r).length ≤ r := by simp
  conv_lhs => rw [e]
  rw [valLE_append, valLE_zeros h1 _ hz]; simp

-- HEADLINE webfold_bigint.format_digits_spec
theorem format_digits_spec (mag : Slice Std.U32) (radix : Std.U32) (h2 : 2 ≤ radix.val)
    (h36 : radix.val ≤ 36) (hl : mag.length ≤ 2 ^ 20) :
    bigint.format_digits mag radix ⦃ r =>
      Chars radix.val r.val ∧ valB radix.val r.val = val mag.val ∧
      (∀ b, r.val.head? = some b → b.val ≠ 48) ∧ (val mag.val = 0 → r.val = []) ⦄ := by
  unfold bigint.format_digits
  step with chunk_for_spec radix h2
  have hk1 : 1 ≤ k.val := by
    by_contra hk0
    have : k.val = 0 := by omega
    rw [this] at chunk_post; simp at chunk_post
    rw [chunk_post] at chunk_post2; omega
  have hchunk2 : 2 ≤ chunk.val := by
    rw [chunk_post]
    calc 2 ≤ radix.val := h2
      _ = radix.val ^ 1 := by simp
      _ ≤ radix.val ^ k.val := Nat.pow_le_pow_right (by omega) hk1
  have hk31 : k.val ≤ 31 := by
    by_contra hk
    have h1 : 2 ^ 32 ≤ 2 ^ k.val := Nat.pow_le_pow_right (by norm_num) (by omega)
    have h3 : 2 ^ k.val ≤ radix.val ^ k.val := Nat.pow_le_pow_left h2 _
    omega
  step with to_groups_spec mag chunk hchunk2 hl as ⟨groups, hg1, hg2, hg3⟩
  have hgd : groups.deref.val = groups.val := by simp [alloc.vec.Vec.deref]
  have hgl : groups.deref.length = groups.val.length := by simp [alloc.vec.Vec.deref, Slice.length]
  have hprod : groups.deref.length * k.val ≤ (2 ^ 25 + 1) * 31 := by
    rw [hgl]; exact Nat.mul_le_mul (by omega) hk31
  have hmax : (2 ^ 25 + 1) * 31 < Std.Usize.max := by scalar_tac
  step with groups_digits_le_spec groups.deref radix k h2 h36
    (by rw [hgd, ← chunk_post]; exact hg1) (by omega) as ⟨le, hle1, hle2, hle3⟩
  have hlen : (le.len : Std.Usize).val = le.val.length := by simp
  have hlel : le.val.length < Std.Usize.max := by omega
  step with format_loop0_spec le le.len (by omega) as ⟨n1, hn1, hn2, hn3⟩
  have hn1' : n1.val ≤ le.val.length := by omega
  step with format_loop1_spec le n1 n1 (alloc.vec.Vec.new Std.U8) hn1' (le_refl _)
    (by simp [alloc.vec.Vec.new]) (by omega) as ⟨out, hout⟩
  have hv : valLE radix.val le.val = val mag.val := by
    rw [hle3, hgd, ← chunk_post, ← hg3]
  have htk : le.val.take le.val.length = le.val := List.take_length
  have hvt : valLE radix.val (le.val.take n1.val) = val mag.val := by
    have := valLE_take_zeros (radix := radix.val) (by omega) le.val n1.val le.len.val hn1 hn2
    rw [hlen, htk] at this
    exact this.symm.trans hv
  refine ⟨?_, ?_, ?_, ?_⟩
  · intro b hb; rw [hout] at hb
    exact hle1 b (List.mem_of_mem_take (List.mem_reverse.1 hb))
  · rw [hout, valB_eq_valLE_reverse, List.reverse_reverse]; exact hvt
  · intro b hb
    rw [hout] at hb
    rcases Nat.eq_zero_or_pos n1.val with h0 | hpos
    · rw [h0] at hb; simp at hb
    · obtain ⟨hh, hne⟩ : ∃ h : n1.val - 1 < le.val.length, (le.val[n1.val - 1]).val ≠ 48 := by
        rcases hn3 with h | h
        · omega
        · exact h
      rw [List.head?_reverse, List.getLast?_eq_getElem?] at hb
      have hlen1 : (le.val.take n1.val).length = n1.val := by simp [Nat.min_eq_left hn1']
      rw [hlen1, List.getElem?_take_of_lt (by omega), List.getElem?_eq_getElem hh] at hb
      have hb' : le.val[n1.val - 1] = b := by simpa using hb
      rw [← hb']; exact hne
  · intro hz
    rw [hout]
    rcases Nat.eq_zero_or_pos n1.val with h0 | hpos
    · rw [h0]; simp
    · exfalso
      obtain ⟨hh, hne⟩ : ∃ h : n1.val - 1 < le.val.length, (le.val[n1.val - 1]).val ≠ 48 := by
        rcases hn3 with h | h
        · omega
        · exact h
      have h1 : le.val.take n1.val = le.val.take (n1.val - 1) ++ [le.val[n1.val - 1]] := by
        have := List.take_add_one (l := le.val) (i := n1.val - 1)
        rw [show n1.val - 1 + 1 = n1.val by omega] at this
        simpa [List.getElem?_eq_getElem hh] using this
      obtain ⟨d, hdlt, hdc⟩ := hle1 _ (List.getElem_mem hh)
      have hd0 : d ≠ 0 := by
        intro h; rw [h] at hdc; simp [chr36] at hdc; exact hne hdc
      have hdig : digr radix.val (le.val[n1.val - 1]).val = some d := by
        rw [hdc]; exact digr_chr36 h36 hdlt
      have hlt1 : (le.val.take (n1.val - 1)).length = n1.val - 1 := by
        simp [Nat.min_eq_left (by omega : n1.val - 1 ≤ le.val.length)]
      have : valLE radix.val (le.val.take n1.val) ≥ radix.val ^ (n1.val - 1) * d := by
        rw [h1, valLE_append, hlt1]
        simp [valLE, hdig]
      have hpow : 0 < radix.val ^ (n1.val - 1) := Nat.pow_pos (by omega)
      have : 0 < radix.val ^ (n1.val - 1) * d := Nat.mul_pos hpow (Nat.pos_of_ne_zero hd0)
      omega

end webfold_bigint
