import Aeneas
import ScanAlgebra
open Aeneas Aeneas.Std Result
open scan_algebra
set_option maxHeartbeats 1000000
set_option maxRecDepth 100000
set_option autoImplicit false
namespace ScanProofs

theorem retry_measure_decreases (attempt max : Std.U32) (h : attempt < max) :
    (do let l1 ← retries_left attempt max
        let l0 ← retries_left (core.num.U32.wrapping_add attempt 1#u32) max
        ok (l0 < l1)) = ok true := by
  unfold retries_left
  simp only [core.num.U32.wrapping_add, UScalar.wrapping_add]
  have hlt : attempt.val < max.val := h
  by_cases h1 : max.val ≤ attempt.val
  · omega
  · simp [h1]
    let a1 : Std.U32 := core.num.U32.wrapping_add attempt 1#u32
    change (do
      let l1 ← max - attempt
      let l0 ← if max ≤ a1 then ok 0#u32 else max - a1
      ok (decide (l0 < l1))) = ok true
    have ha1 : a1.val = attempt.val + 1 := by
      simp only [a1, core.num.U32.wrapping_add, UScalar.wrapping_add, UScalar.val,
        UScalarTy.numBits]
      have hmax : max.val < 4294967296 := max.bv.isLt
      rw [BitVec.toNat_add, show attempt.bv.toNat = attempt.val from rfl,
        show ((1#u32).bv.toNat : ℕ) = 1 from rfl]
      rw [Nat.mod_eq_of_lt (by omega)]
    by_cases h2 : max.val ≤ a1.val
    · simp [h2, HSub.hSub, UScalar.sub, BitVec.ofNat,
        Nat.not_lt.mpr (Nat.le_of_lt hlt), UScalar.val, BitVec.toNat_ofFin]
      omega
    · simp [h2, HSub.hSub, UScalar.sub, BitVec.ofNat,
        Nat.not_lt.mpr (Nat.le_of_lt hlt)]
      by_cases h3 : max.val < a1.val
      · simp [h3, UScalar.val, BitVec.toNat_ofFin]
        omega
      · simp [h3, UScalar.val, BitVec.toNat_ofFin]
        omega
end ScanProofs
