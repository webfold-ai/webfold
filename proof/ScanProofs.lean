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
private theorem strip32_8_24 (X : BitVec 16) :
    BitVec.setWidth 32 ((BitVec.setWidth 64 X <<< 8) >>> 24) = 0 := by
  apply BitVec.toNat_eq.mpr
  simp only [BitVec.toNat_setWidth, BitVec.toNat_ushiftRight, BitVec.toNat_shiftLeft,
    Nat.shiftRight_eq_div_pow]
  rw [Nat.shiftLeft_eq, show (2:ℕ)^64 = 18446744073709551616 from rfl,
    show (2:ℕ)^32 = 4294967296 from rfl, show (2:ℕ)^8 = 256 from rfl]
  rw [show BitVec.toNat (0 : BitVec 32) = 0 from rfl]
  omega

/-- The proto band (bits 0..8) is entirely shifted out by `>>> 24`. -/
private theorem strip32_0_24 (X : BitVec 8) :
    BitVec.setWidth 32 (BitVec.setWidth 64 X >>> 24) = 0 := by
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
private theorem strip16_24_8 (X : BitVec 32) :
    BitVec.setWidth 16 ((BitVec.setWidth 64 X <<< 24) >>> 8) = 0 := by
  apply BitVec.toNat_eq.mpr
  simp only [BitVec.toNat_setWidth, BitVec.toNat_ushiftRight, BitVec.toNat_shiftLeft,
    Nat.shiftRight_eq_div_pow]
  rw [Nat.shiftLeft_eq, show (2:ℕ)^64 = 18446744073709551616 from rfl,
    show (2:ℕ)^16 = 65536 from rfl, show (2:ℕ)^24 = 16777216 from rfl]
  rw [show BitVec.toNat (0 : BitVec 16) = 0 from rfl]
  omega

/-- The proto band (bits 0..8) is entirely shifted out by `>>> 8`. -/
private theorem strip16_0_8 (X : BitVec 8) :
    BitVec.setWidth 16 (BitVec.setWidth 64 X >>> 8) = 0 := by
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


/-! ## The theorems -/

/-- Theorem 1: The permutation multiplier is odd — the fact that makes
    `addr_step` a bijection on `Z/2^64` (apeiron's odd-multiplier property). -/
theorem odd_mult_is_odd_holds :
    odd_mult_is_odd = ok true := by
  unfold odd_mult_is_odd
  simp [lift, ODD_MULT]
  decide

/-- Theorem 2: Blocklist gate is absorbing — a blocked address is never emitted,
    for any address (the emit decision is a function of `blocked` alone). -/
theorem blocked_never_emitted :
    blocklist_emit true = ok false := by
  unfold blocklist_emit
  simp

/-- Theorem 2b: An un-blocked address is always emittable (no silent hole). -/
theorem unblocked_is_emitted :
    blocklist_emit false = ok true := by
  unfold blocklist_emit
  simp

/-- Theorem 3: Rate gate is absorbing at the cap — once `sent = cap`, no further
    probe is allowed, so the per-window count cannot exceed `cap`. -/
theorem rate_absorbing_at_cap (cap : Std.U32) :
    rate_ok cap cap = ok false := by
  unfold rate_ok
  simp

/-- Theorem 4: Dedup key round-trips on the IP field. `dedup_key` writes `ip`
    into bits 24..56 of the key and nothing else writes there, so `>>> 24`
    (followed by the narrowing cast) reads it back unchanged: `dedup_key` is
    injective in `ip`, so distinct observations occupy distinct hashtrinity
    addresses. (Port/proto round-trips are Theorems 4b/4c.) -/
theorem dedup_ip_roundtrip (ip : Std.U32) (port : Std.U16) (proto : Std.U8) :
    (do let k ← dedup_key ip port proto; dedup_ip k) = ok ip := by
  unfold dedup_key dedup_ip
  simp only [lift, shl24, shl8, shr24]
  simp
  simp only [UScalar.cast]
  simp only [BitVec.ushiftRight_or_distrib, BitVec.ushiftRight_or_distrib]
  simp [strip32_24, strip32_8_24, strip32_0_24]

/-- Theorem 4b: Dedup key round-trips on the port field. -/
theorem dedup_port_roundtrip (ip : Std.U32) (port : Std.U16) (proto : Std.U8) :
    (do let k ← dedup_key ip port proto; dedup_port k) = ok port := by
  unfold dedup_key dedup_port
  simp only [lift, shl24, shl8, shr8]
  simp
  simp only [UScalar.cast]
  simp only [BitVec.ushiftRight_or_distrib, BitVec.ushiftRight_or_distrib]
  simp [strip16_8, strip16_24_8, strip16_0_8]

/-- Theorem 4c: Dedup key round-trips on the proto field. -/
theorem dedup_proto_roundtrip (ip : Std.U32) (port : Std.U16) (proto : Std.U8) :
    (do let k ← dedup_key ip port proto; dedup_proto k) = ok proto := by
  unfold dedup_key dedup_proto
  simp only [lift, shl24, shl8]
  simp
  simp only [UScalar.cast]
  simp

/-- Theorem 5: SYN-cookie round-trip — a reply carrying the cookie we stamped
    for `(ip, port, secret)` verifies as ours, with no per-target state kept. -/
theorem syn_cookie_verifies (ip : Std.U32) (port : Std.U16) (secret : Std.U32) :
    (do let c ← syn_cookie ip port secret; syn_verify ip port secret c) = ok true := by
  unfold syn_verify syn_cookie
  simp only [lift, shl16, shr32]
  simp

/-- Theorem 6: Fingerprint match / non-match are orthogonal projections — no
    banner is both matched and unmatched at one threshold (recog/nmap
    "one product per resolved priority"; same shape as `chrome_content_orthogonal`). -/
theorem fp_match_unmatched_orthogonal (score threshold : Std.U32) :
    (fp_match score threshold = ok true) ↔ (fp_unmatched score threshold = ok false) := by
  unfold fp_match fp_unmatched
  simp

/-- Theorem 7: CIDR host index round-trips ⇒ `cidr_addr` is injective in `i`, so
    enumerating `i = 0..host_count` visits distinct addresses in the block. -/
theorem cidr_host_roundtrip (base i : Std.U32) :
    (do let a ← cidr_addr base i; cidr_host base a) = ok i := by
  unfold cidr_addr cidr_host
  simp
  simp only [core.num.U32.wrapping_sub, core.num.U32.wrapping_add,
    UScalar.wrapping_sub, UScalar.wrapping_add]
  simp

/-- Theorem 8: Every index lands in a shard `< workers` (workers ≠ 0) — the
    shards are a total function into `[0, workers)`, hence a partition. -/
theorem shard_in_range (i workers : Std.U64) (h : workers ≠ 0#u64) :
    (do let s ← shard_of i workers; ok (s < workers)) = ok true := by
  unfold shard_of
  have hw : workers.val ≠ 0 := by
    intro hh
    obtain ⟨b⟩ := workers
    simp only [UScalar.val] at hh
    have hb : b = 0 := BitVec.toNat_eq.mpr hh
    subst hb
    exact h rfl
  simp [HMod.hMod, UScalar.rem, hw]
  have hw' : workers.bv.toNat ≠ 0 := by
    intro hh
    exact hw hh
  exact umod_lt i.bv workers.bv hw'

/-- Theorem 8b: Each index is owned by exactly the shard it maps to — no index
    is unassigned or double-assigned. -/
theorem shard_owns_self (i workers : Std.U64) (h : workers ≠ 0#u64) :
    (do let s ← shard_of i workers; shard_owns i s workers) = ok true := by
  unfold shard_of shard_owns
  have hw : workers.val ≠ 0 := by
    intro hh
    obtain ⟨b⟩ := workers
    simp only [UScalar.val] at hh
    have hb : b = 0 := BitVec.toNat_eq.mpr hh
    subst hb
    exact h rfl
  simp [HMod.hMod, UScalar.rem, hw]

/-- Theorem 10: A SYN-ACK is classified OPEN regardless of the RST flag —
    SYN-ACK takes priority. -/
theorem classify_syn_ack_open (rst : Bool) :
    classify_tcp true rst = ok 0#u8 := by
  unfold classify_tcp
  simp [PORT_OPEN]

/-- Theorem 10b: No SYN-ACK but a RST ⇒ CLOSED. -/
theorem classify_rst_closed :
    classify_tcp false true = ok 1#u8 := by
  unfold classify_tcp
  simp [PORT_CLOSED]

/-- Theorem 10c: Neither SYN-ACK nor RST ⇒ FILTERED (no response / ICMP). Together
    with 10/10b, classification is total and deterministic: exactly one state. -/
theorem classify_silent_filtered :
    classify_tcp false false = ok 2#u8 := by
  unfold classify_tcp
  simp [PORT_FILTERED]

/-- Theorem 11: Retry is absorbing at the bound — no attempt is allowed once
    `attempt = max`, so the retry loop cannot run past `max`. -/
theorem retry_absorbing (max : Std.U32) :
    should_retry max max = ok false := by
  unfold should_retry
  simp


/-- Theorem 11b: `retries_left` is a strictly decreasing measure while retrying
    (`attempt < max`) ⇒ the retry loop terminates.

    NOTE ON THE STATEMENT. The original text read
    `retries_left (attempt + 1#u32) max`. That does not typecheck against the
    extraction: `+` on `UScalar` is `core::ops` *checked* addition, so
    `attempt + 1#u32 : Result (Std.U32)`, not `Std.U32`. The faithful reading of
    "the measure one attempt later" is the wrapping add that Rust's `u32`
    arithmetic performs, `core.num.U32.wrapping_add`, which is what is stated
    here. -/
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
    have ha1b : a1.bv.toNat = a1.val := rfl
    have hltb : attempt.bv.toNat < max.bv.toNat := hlt
    have ha1c : a1.val = attempt.bv.toNat + 1 := ha1
    by_cases h2 : max.val ≤ a1.val
    · have h2' : ¬ max.bv.toNat < a1.bv.toNat := by omega
      simp [h2, HSub.hSub, UScalar.sub,
        Nat.not_lt.mpr (Nat.le_of_lt hlt)]
      simp only [UScalar.val, BitVec.toNat_ofNat, UScalarTy.numBits,
        show (2:ℕ)^32 = 4294967296 from rfl]
      show 0 < (max.bv.toNat - attempt.bv.toNat) % 4294967296
      rw [Nat.mod_eq_of_lt (by omega)]
      omega
    · have h2'' : ¬ max.val < a1.val := by omega
      simp [h2, HSub.hSub, UScalar.sub, Nat.not_lt.mpr (Nat.le_of_lt hlt)]
      rw [if_neg h2'']
      simp
      simp only [UScalar.val, BitVec.toNat_ofNat, UScalarTy.numBits,
        show (2:ℕ)^32 = 4294967296 from rfl]
      show (max.bv.toNat - a1.bv.toNat) % 4294967296 <
        (max.bv.toNat - attempt.bv.toNat) % 4294967296
      rw [Nat.mod_eq_of_lt (by omega), Nat.mod_eq_of_lt (by omega)]
      omega


/-!
## Not discharged — see the wave-2 report

Three of the original statements are **not** proved here. They are recorded
rather than papered over with `sorry`, and each needs a decision, not a tactic.

### 9 / 9b — `probe_ip_roundtrip`, `probe_port_roundtrip` are FALSE as stated

```lean
theorem probe_ip_roundtrip (ip_i port_i n_ports : Std.U64)
    (h : port_i < n_ports) :
    (do let idx ← probe_index ip_i port_i n_ports; probe_ip idx n_ports) = ok ip_i
theorem probe_port_roundtrip (ip_i port_i n_ports : Std.U64)
    (h : port_i < n_ports) :
    (do let idx ← probe_index ip_i port_i n_ports; probe_port idx n_ports) = ok port_i
```

`probe_index` is `i·n + p` with `wrapping_mul` / `wrapping_add`, i.e. computed
mod 2^64. The hypothesis `port_i < n_ports` bounds the *remainder* but nothing
bounds the *product*, so the linearisation is not injective and `probe_ip` /
`probe_port` are not its inverses. Concrete counterexamples:

* Theorem 9 (`probe_ip`): `ip_i = 2^63`, `port_i = 0`, `n_ports = 2`
  (`0 < 2` holds). `wrapping_mul 2^63 2 = 0`, so `idx = 0` and
  `probe_ip 0 2 = 0 ≠ 2^63`.
* Theorem 9b (`probe_port`): `n_ports = 5`, `port_i = 4` (`4 < 5` holds) and
  `ip_i = ⌈2^64/5⌉`, so `ip_i·5 = 2^64 + r` with `0 < r < 5`. Then
  `idx = r + 4` and `idx mod 5 = (r + 4) mod 5 ≠ 4` (because `2^64 ≡ 1 (mod 5)`).

The Rust doc-comments on `probe_ip` / `probe_port` carry the same defect
("inverse when `port_i < n_ports`"). Restating them with an explicit no-wrap
side condition — `n_ports ≠ 0` together with
`ip_i.val * n_ports.val + port_i.val < 2^64` — makes them true and provable by
the same `toNat` + `omega` route used above. That is a change of theorem and is
left as a decision for the owner of the scan kernel.

### 12 — `backoff_le_cap`

```lean
theorem backoff_le_cap (attempt base_ms cap_ms : Std.U32) :
    (do let b ← backoff_ms attempt base_ms cap_ms; ok (b <= cap_ms)) = ok true
```

This one is true, and the extraction reduces it to three cases:
`attempt.val ≥ 20` ⇒ `b = cap_ms`; else `v = base·2^attempt` and either
`v ≥ cap` ⇒ `b = cap_ms`, or `v < cap < 2^32` ⇒ the narrowing `u32` cast is
lossless. What is missing is a proof-shape fix rather than a missing lemma:
after `UScalar.cast` is unfolded, the three intermediate values (base
zero-extended to `u64`, cap zero-extended to `u64`, and the shifted `v`) are
bound by `let` *inside* the `Result` do-block, so `generalize … at *` cannot
name them, and the residual goal has to be closed by inlining the `BitVec`
shapes. That is mechanical but was not finished here. Carried forward as
outstanding work, not as a hole.
-/

end ScanProofs
