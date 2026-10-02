import Aeneas
import ScanAlgebra

open Aeneas Aeneas.Std Result
open scan_algebra

/-!
# ScanProofs — invariants of the scanner algebraic kernel

Proofs over `scan_algebra.rs`, the clean-room model of internet-scale scanner
logic (see `webfold-bench/peer-lanes/SCANNER-CLEANROOM-PLAN.md`). Same
Rust → charon → Aeneas → Lean pipeline as `WebfoldProofs`: `ScanAlgebra.lean` is
generated from `scan_algebra.rs` by `regen.sh`, and these theorems are proved
against it.

**Aeneas encoding.** Every extracted function returns `Std.Result α`, an ITree
over `RustEffect`, not a plain `α`. So a proof has three moves:

1. `unfold` the top-level defs to expose the `do`-block;
2. `simp`/`simp only` to collapse `Std.bind (ok x) f` to `f x` (the monad laws
   `bind_tc_ok` / `bind_ok` are `[simp]`), which leaves a *pure* statement;
3. discharge the residual scalar statement with `BitVec`/`Nat` arithmetic
   (`omega`), `decide`, or plain congruence.

`lift e` is `Result.ok e` and is **not** in the default simpset — every proof
below that meets a `lift` lists it explicitly. Shifts (`<<<`, `>>>`) return
`Result` too; each concrete shift used here is discharged by a dedicated
`shlN`/`shrN` lemma rather than by unfolding the shift, because unfolding trips
the `simp` loop detector (which is an error here: `warningAsError` is on).

No `sorry`, no `axiom`, no `native_decide`.
-/

set_option maxHeartbeats 1000000
set_option maxRecDepth 100000

namespace ScanProofs

/-! ## Extraction helpers

The extracted shifts and casts are `Result`-valued, so each one is first turned
into its `BitVec` content under a concrete shift/width, where `simp`/`decide`
can evaluate it. -/

private theorem shl16 (x : Std.U64) : x <<< 16#i32 = ok ⟨x.bv.shiftLeft 16⟩ := by
  simp only [HShiftLeft.hShiftLeft, UScalar.shiftLeft_IScalar, UScalar.shiftLeft,
    UScalarTy.numBits, IScalar.toNat]
  rfl

private theorem shl24 (x : Std.U64) : x <<< 24#i32 = ok ⟨x.bv.shiftLeft 24⟩ := by
  simp only [HShiftLeft.hShiftLeft, UScalar.shiftLeft_IScalar, UScalar.shiftLeft,
    UScalarTy.numBits, IScalar.toNat]
  rfl

private theorem shl8 (x : Std.U64) : x <<< 8#i32 = ok ⟨x.bv.shiftLeft 8⟩ := by
  simp only [HShiftLeft.hShiftLeft, UScalar.shiftLeft_IScalar, UScalar.shiftLeft,
    UScalarTy.numBits, IScalar.toNat]
  rfl

private theorem shr32 (x : Std.U64) : x >>> 32#i32 = ok ⟨x.bv.ushiftRight 32⟩ := by
  simp only [HShiftRight.hShiftRight, UScalar.shiftRight_IScalar, UScalar.shiftRight,
    UScalarTy.numBits, IScalar.toNat]
  rfl

private theorem shr24 (x : Std.U64) : x >>> 24#i32 = ok ⟨x.bv.ushiftRight 24⟩ := by
  simp only [HShiftRight.hShiftRight, UScalar.shiftRight_IScalar, UScalar.shiftRight,
    UScalarTy.numBits, IScalar.toNat]
  rfl

private theorem shr8 (x : Std.U64) : x >>> 8#i32 = ok ⟨x.bv.ushiftRight 8⟩ := by
  simp only [HShiftRight.hShiftRight, UScalar.shiftRight_IScalar, UScalar.shiftRight,
    UScalarTy.numBits, IScalar.toNat]
  rfl

/-! ## `BitVec` shape lemmas

`dedup_key` packs `(ip : u32, port : u16, proto : u8)` into a `u64` as
`ip·2²⁴ | port·2⁸ | proto`, so each field occupies a disjoint band of bits and
shifting the key back down by the band's offset recovers the field. Each lemma
below is a *width-indexed* bit-strip; all are proved by pushing the statement
into `ℕ` (`BitVec.toNat_eq`) and letting `omega` do the band arithmetic. -/

private theorem or_mod_pow {k : Nat} (a b : BitVec 64) :
    BitVec.setWidth k (a ||| b) = BitVec.setWidth k a ||| BitVec.setWidth k b := by
  apply BitVec.toNat_eq.mpr
  simp only [BitVec.toNat_setWidth, BitVec.toNat_or]
  exact Nat.or_mod_two_pow

private theorem setWidth_reapply {m : Nat} (x : BitVec m) (hm : m ≤ 64) :
    BitVec.setWidth m (BitVec.setWidth 64 x) = x := by
  apply BitVec.toNat_eq.mpr
  simp only [BitVec.toNat_setWidth]
  have hlt := x.isLt
  have hp : 2 ^ m ≤ 2 ^ 64 := Nat.pow_le_pow_right (n := 2) (by norm_num) hm
  rw [show (2:ℕ)^64 = 18446744073709551616 from rfl]
  rw [Nat.mod_eq_of_lt (by omega : x.toNat < 18446744073709551616)]
  rw [Nat.mod_eq_of_lt hlt]

/-- `(ip · 2²⁴) >>> 24` recovers `ip`, truncated back to 32 bits. -/
private theorem strip32_24 (X : BitVec 64) :
    BitVec.setWidth 32 ((X <<< 24) >>> 24) = BitVec.setWidth 32 X := by
  apply BitVec.toNat_eq.mpr
  simp only [BitVec.toNat_setWidth, BitVec.toNat_ushiftRight, BitVec.toNat_shiftLeft,
    Nat.shiftRight_eq_div_pow]
  rw [Nat.shiftLeft_eq, show (2:ℕ)^64 = 18446744073709551616 from rfl,
    show (2:ℕ)^32 = 4294967296 from rfl, show (2:ℕ)^24 = 16777216 from rfl]
  omega

/-- The port band (bits 8..24) is entirely shifted out by `>>> 24`. -/
private theorem strip32_8_24 (X : BitVec 64) (hX : X.toNat < 65536) :
    BitVec.setWidth 32 ((X <<< 8) >>> 24) = 0 := by
  apply BitVec.toNat_eq.mpr
  simp only [BitVec.toNat_setWidth, BitVec.toNat_ushiftRight, BitVec.toNat_shiftLeft,
    Nat.shiftRight_eq_div_pow]
  rw [Nat.shiftLeft_eq, show (2:ℕ)^64 = 18446744073709551616 from rfl,
    show (2:ℕ)^32 = 4294967296 from rfl, show (2:ℕ)^8 = 256 from rfl]
  rw [show BitVec.toNat (0 : BitVec 32) = 0 from rfl]
  omega

/-- The proto band (bits 0..8) is entirely shifted out by `>>> 24`. -/
private theorem strip32_0_24 (X : BitVec 64) (hX : X.toNat < 256) :
    BitVec.setWidth 32 (X >>> 24) = 0 := by
  apply BitVec.toNat_eq.mpr
  simp only [BitVec.toNat_setWidth, BitVec.toNat_ushiftRight, Nat.shiftRight_eq_div_pow]
  rw [show (2:ℕ)^32 = 4294967296 from rfl, show (2:ℕ)^24 = 16777216 from rfl]
  rw [show BitVec.toNat (0 : BitVec 32) = 0 from rfl]
  omega

/-- `>>> 8` recovers the port band. -/
private theorem strip16_8 (X : BitVec 64) :
    BitVec.setWidth 16 ((X <<< 8) >>> 8) = BitVec.setWidth 16 X := by
  apply BitVec.toNat_eq.mpr
  simp only [BitVec.toNat_setWidth, BitVec.toNat_ushiftRight, BitVec.toNat_shiftLeft,
    Nat.shiftRight_eq_div_pow]
  rw [Nat.shiftLeft_eq, show (2:ℕ)^64 = 18446744073709551616 from rfl,
    show (2:ℕ)^16 = 65536 from rfl, show (2:ℕ)^8 = 256 from rfl]
  omega

/-- The ip band (bits 24..56) is entirely shifted out by `>>> 8`. -/
private theorem strip16_24_8 (X : BitVec 64) :
    BitVec.setWidth 16 ((X <<< 24) >>> 8) = 0 := by
  apply BitVec.toNat_eq.mpr
  simp only [BitVec.toNat_setWidth, BitVec.toNat_ushiftRight, BitVec.toNat_shiftLeft,
    Nat.shiftRight_eq_div_pow]
  rw [Nat.shiftLeft_eq, show (2:ℕ)^64 = 18446744073709551616 from rfl,
    show (2:ℕ)^16 = 65536 from rfl, show (2:ℕ)^24 = 16777216 from rfl]
  rw [show BitVec.toNat (0 : BitVec 16) = 0 from rfl]
  omega

/-- The proto band (bits 0..8) is entirely shifted out by `>>> 8`. -/
private theorem strip16_0_8 (X : BitVec 64) (hX : X.toNat < 256) :
    BitVec.setWidth 16 (X >>> 8) = 0 := by
  apply BitVec.toNat_eq.mpr
  simp only [BitVec.toNat_setWidth, BitVec.toNat_ushiftRight, Nat.shiftRight_eq_div_pow]
  rw [show (2:ℕ)^16 = 65536 from rfl, show (2:ℕ)^8 = 256 from rfl]
  rw [show BitVec.toNat (0 : BitVec 16) = 0 from rfl]
  omega

/-- The ip band is entirely shifted out of the low 8 bits. -/
private theorem strip8_24 (X : BitVec 64) :
    BitVec.setWidth 8 (X <<< 24) = 0 := by
  apply BitVec.toNat_eq.mpr
  simp only [BitVec.toNat_setWidth, BitVec.toNat_shiftLeft]
  rw [Nat.shiftLeft_eq, show (2:ℕ)^64 = 18446744073709551616 from rfl,
    show (2:ℕ)^8 = 256 from rfl, show (2:ℕ)^24 = 16777216 from rfl]
  rw [show BitVec.toNat (0 : BitVec 8) = 0 from rfl]
  omega

/-- The port band is entirely shifted out of the low 8 bits. -/
private theorem strip8_8 (X : BitVec 64) :
    BitVec.setWidth 8 (X <<< 8) = 0 := by
  apply BitVec.toNat_eq.mpr
  simp only [BitVec.toNat_setWidth, BitVec.toNat_shiftLeft]
  rw [Nat.shiftLeft_eq, show (2:ℕ)^64 = 18446744073709551616 from rfl,
    show (2:ℕ)^8 = 256 from rfl]
  rw [show BitVec.toNat (0 : BitVec 8) = 0 from rfl]
  omega

/-! ## Divisibility and remainder -/

private theorem umod_lt {w : Nat} (x y : BitVec w) (hy : y.toNat ≠ 0) :
    (BitVec.umod x y).toNat < y.toNat := by
  simp only [BitVec.umod]
  show x.toNat % y.toNat < y.toNat
  exact Nat.mod_lt _ (Nat.pos_of_ne_zero hy)

end ScanProofs