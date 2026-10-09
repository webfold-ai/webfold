import Aeneas
import ScanMath

open Aeneas Aeneas.Std Result
open scan_algebra

-- Aeneas keeps its interaction-tree carrier opaque to downstream modules by
-- default. These extracted functions are loop-free, so expose the carrier
-- locally while reducing their finite Result computations in the proofs.
unseal Result

/-!
# ScanProofs — invariants of the scanner algebraic kernel

Proofs over `scan_algebra.rs`, the clean-room model of internet-scale scanner
logic (see `webfold-bench/peer-lanes/SCANNER-CLEANROOM-PLAN.md`). Same
Rust → charon → Aeneas → Lean pipeline as `WebfoldProofs`: `ScanMath.lean` is
generated from `scan_algebra.rs` by `regen.sh`, and these theorems are proved
against it.

STATUS: `ScanMath.lean` is generated from `scan_algebra.rs` by the pinned
Charon/Aeneas pipeline. The theorems below have been checked by the focused
`lake build ScannerProofs` gate against that generated finite model. They do
not establish that runtime callers use these kernels or satisfy their domains;
in particular, the grid inverse laws below are explicitly bounded against
u64 wrapping.
-/

namespace ScanProofs

private theorem result_eq_of_spec {α : Type} (m : Result α) (x : α)
    (h : m ⦃ y => y = x ⦄) : m = ok x := by
  obtain ⟨y, hy, hxy⟩ := Aeneas.Std.WP.spec_imp_exists h
  subst y
  exact hy

private theorem dedup_layout (ip : BitVec 32) (port : BitVec 16) (proto : BitVec 8) :
    (0#8 ++ ip ++ port ++ proto) =
      ((ip.setWidth 64 <<< 24) ||| (port.setWidth 64 <<< 8) ||| proto.setWidth 64) := by
  have h := BitVec.setWidth_append_append_append_eq_shiftLeft_setWidth_or
    (b := 0#8) (b' := ip) (b'' := port) (b''' := proto) (w'''' := 64)
  simpa using h

private theorem dedup_layout_ip (ip : BitVec 32) (port : BitVec 16) (proto : BitVec 8) :
    (((0#8 ++ ip ++ port ++ proto) >>> 24).setWidth 32) = ip := by
  ext i hi
  simp only [BitVec.getElem_setWidth]
  rw [BitVec.getLsbD_ushiftRight]
  rw [BitVec.getLsbD_append]
  rw [if_neg (show ¬ 24 + i < 8 by omega)]
  rw [BitVec.getLsbD_append]
  rw [if_neg (show ¬ 24 + i - 8 < 16 by omega)]
  rw [BitVec.getLsbD_append]
  rw [if_pos (show 24 + i - 8 - 16 < 32 by omega)]
  have heq : 24 + i - 8 - 16 = i := by omega
  rw [heq, ← BitVec.getLsbD_eq_getElem]

private theorem dedup_layout_port (ip : BitVec 32) (port : BitVec 16) (proto : BitVec 8) :
    (((0#8 ++ ip ++ port ++ proto) >>> 8).setWidth 16) = port := by
  ext i hi
  simp only [BitVec.getElem_setWidth]
  rw [BitVec.getLsbD_ushiftRight]
  rw [BitVec.getLsbD_append]
  rw [if_neg (show ¬ 8 + i < 8 by omega)]
  rw [BitVec.getLsbD_append]
  rw [if_pos (show 8 + i - 8 < 16 by omega)]
  have heq : 8 + i - 8 = i := by omega
  rw [heq, ← BitVec.getLsbD_eq_getElem]

private theorem dedup_layout_proto (ip : BitVec 32) (port : BitVec 16) (proto : BitVec 8) :
    (0#8 ++ ip ++ port ++ proto).setWidth 8 = proto := by
  ext i hi
  simp only [BitVec.getElem_setWidth]
  rw [BitVec.getLsbD_append]
  rw [if_pos hi]
  rw [← BitVec.getLsbD_eq_getElem]

/-- Theorem 1: The permutation multiplier is odd — the fact that makes
    `addr_step` a bijection on `Z/2^64` (apeiron's odd-multiplier property). -/
theorem odd_mult_is_odd_holds :
    odd_mult_is_odd = ok true := by
  simp [odd_mult_is_odd, ODD_MULT, lift]
  bvify 64 at *
  bv_decide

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

/-- Theorem 4: Dedup key round-trips on the IP field ⇒ `dedup_key` is injective
    in `ip`, so distinct observations occupy distinct hashtrinity addresses.
    (Port/proto round-trips are Theorems 4b/4c.) -/
theorem dedup_ip_roundtrip (ip : Std.U32) (port : Std.U16) (proto : Std.U8) :
    (do let k ← dedup_key ip port proto; dedup_ip k) = ok ip := by
  apply result_eq_of_spec
  unfold dedup_key dedup_ip
  step*
  apply Std.U32.bv_eq_imp_eq
  simp_all only [UScalar.cast, UScalar.bv_or, U64.bv, BitVec.zeroExtend_eq_setWidth]
  simp only [UScalarTy.numBits]
  rw [← dedup_layout ip.bv port.bv proto.bv]
  exact dedup_layout_ip ip.bv port.bv proto.bv

/-- Theorem 4b: Dedup key round-trips on the port field. -/
theorem dedup_port_roundtrip (ip : Std.U32) (port : Std.U16) (proto : Std.U8) :
    (do let k ← dedup_key ip port proto; dedup_port k) = ok port := by
  apply result_eq_of_spec
  unfold dedup_key dedup_port
  step*
  apply Std.U16.bv_eq_imp_eq
  simp_all only [UScalar.cast, UScalar.bv_or, U64.bv, BitVec.zeroExtend_eq_setWidth]
  simp only [UScalarTy.numBits]
  rw [← dedup_layout ip.bv port.bv proto.bv]
  exact dedup_layout_port ip.bv port.bv proto.bv

/-- Theorem 4c: Dedup key round-trips on the proto field. -/
theorem dedup_proto_roundtrip (ip : Std.U32) (port : Std.U16) (proto : Std.U8) :
    (do let k ← dedup_key ip port proto; dedup_proto k) = ok proto := by
  apply result_eq_of_spec
  unfold dedup_key dedup_proto
  step*
  apply Std.U8.bv_eq_imp_eq
  simp_all only [UScalar.cast, UScalar.bv_or, U64.bv, BitVec.zeroExtend_eq_setWidth]
  simp only [UScalarTy.numBits]
  rw [← dedup_layout ip.bv port.bv proto.bv]
  exact dedup_layout_proto ip.bv port.bv proto.bv

/-- Theorem 5: SYN-cookie round-trip — a reply carrying the cookie we stamped
    for `(ip, port, secret)` verifies as ours, with no per-target state kept. -/
theorem syn_cookie_verifies (ip : Std.U32) (port : Std.U16) (secret : Std.U32) :
    (do let c ← syn_cookie ip port secret; syn_verify ip port secret c) = ok true := by
  apply result_eq_of_spec
  unfold syn_verify syn_cookie
  step*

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
  apply result_eq_of_spec
  unfold cidr_addr cidr_host
  step*
  bvify 32 at *
  bv_decide

/-- Theorem 8: Every index lands in a shard `< workers` (workers ≠ 0) — the
    shards are a total function into `[0, workers)`, hence a partition. -/
theorem shard_in_range (i workers : Std.U64) (h : workers ≠ 0#u64) :
    (do let s ← shard_of i workers; ok (s < workers)) = ok true := by
  apply result_eq_of_spec
  unfold shard_of
  step*

/-- Theorem 8b: Each index is owned by exactly the shard it maps to — no index
    is unassigned or double-assigned. -/
theorem shard_owns_self (i workers : Std.U64) (h : workers ≠ 0#u64) :
    (do let s ← shard_of i workers; shard_owns i s workers) = ok true := by
  apply result_eq_of_spec
  unfold shard_of shard_owns
  step*

/-- Theorem 9: The ip×port grid linearization round-trips on the ip field
    when the port is valid and the natural product-plus-port fits in u64. This
    is a bounded inverse law for the wrapping finite model, not an unbounded
    bijection claim. -/
theorem probe_ip_roundtrip (ip_i port_i n_ports : Std.U64)
    (h : port_i < n_ports)
    (h_no_overflow : ip_i.val * n_ports.val + port_i.val ≤ Std.U64.max) :
    (do let idx ← probe_index ip_i port_i n_ports; probe_ip idx n_ports) = ok ip_i := by
  apply result_eq_of_spec
  unfold probe_index probe_ip
  step*
  have hsum_lt : ip_i.val * n_ports.val + port_i.val < Std.U64.size := by
    have hsize : Std.U64.max + 1 = Std.U64.size := by
      simp [Std.U64.max, Std.U64.size, Std.U64.numBits]
    omega
  have hprod_lt : ip_i.val * n_ports.val < Std.U64.size := by omega
  have hval : port_i.val < n_ports.val := by scalar_tac
  have hdiv : (ip_i.val * n_ports.val + port_i.val) / n_ports.val = ip_i.val := by
    apply Nat.div_eq_of_lt_le
    · omega
    · rw [Nat.add_mul]
      simp only [Nat.one_mul]
      nlinarith [hval]
  have hxval : x.val = ip_i.val * n_ports.val := by
    rw [x_post, core.num.U64.wrapping_mul_val_eq]
    have hprod_lt' : ip_i.val * n_ports.val < UScalar.size UScalarTy.U64 := by
      simpa [UScalar.size, Std.U64.size, Std.U64.numBits] using hprod_lt
    exact Nat.mod_eq_of_lt hprod_lt'
  rw [core.num.U64.wrapping_add_val_eq, hxval] at y_post
  have hsum_lt' : ip_i.val * n_ports.val + port_i.val < UScalar.size UScalarTy.U64 := by
    simpa [UScalar.size, Std.U64.size, Std.U64.numBits] using hsum_lt
  rw [Nat.mod_eq_of_lt hsum_lt', hdiv] at y_post
  apply Std.U64.bv_eq_imp_eq
  apply BitVec.eq_of_toNat_eq
  simpa [Std.U64.bv_toNat] using y_post

/-- Theorem 9b: The same bounded grid inverse law for the port field. -/
theorem probe_port_roundtrip (ip_i port_i n_ports : Std.U64)
    (h : port_i < n_ports)
    (h_no_overflow : ip_i.val * n_ports.val + port_i.val ≤ Std.U64.max) :
    (do let idx ← probe_index ip_i port_i n_ports; probe_port idx n_ports) = ok port_i := by
  apply result_eq_of_spec
  unfold probe_index probe_port
  step*
  have hsum_lt : ip_i.val * n_ports.val + port_i.val < Std.U64.size := by
    have hsize : Std.U64.max + 1 = Std.U64.size := by
      simp [Std.U64.max, Std.U64.size, Std.U64.numBits]
    omega
  have hprod_lt : ip_i.val * n_ports.val < Std.U64.size := by omega
  have hval : port_i.val < n_ports.val := by scalar_tac
  have hxval : x.val = ip_i.val * n_ports.val := by
    rw [x_post, core.num.U64.wrapping_mul_val_eq]
    have hprod_lt' : ip_i.val * n_ports.val < UScalar.size UScalarTy.U64 := by
      simpa [UScalar.size, Std.U64.size, Std.U64.numBits] using hprod_lt
    exact Nat.mod_eq_of_lt hprod_lt'
  rw [core.num.U64.wrapping_add_val_eq, hxval] at y_post
  have hsum_lt' : ip_i.val * n_ports.val + port_i.val < UScalar.size UScalarTy.U64 := by
    simpa [UScalar.size, Std.U64.size, Std.U64.numBits] using hsum_lt
  rw [Nat.mod_eq_of_lt hsum_lt',
    Nat.mul_add_mod_self_right, Nat.mod_eq_of_lt hval] at y_post
  apply Std.U64.bv_eq_imp_eq
  apply BitVec.eq_of_toNat_eq
  simpa [Std.U64.bv_toNat] using y_post

/-- A concrete witness that the grid inverse cannot be stated without its
    no-overflow domain: u64 wrapping maps this valid natural input to index 1,
    whose decoded coordinates (0, 1) differ from (ip_i, port_i). -/
theorem probe_grid_wrap_counterexample :
    let ip_i : Nat := 6148914691236517205
    let n_ports : Nat := 3
    let port_i : Nat := 2
    let wrapped_index := (ip_i * n_ports + port_i) % 2^64
    wrapped_index = 1 ∧
      wrapped_index / n_ports ≠ ip_i ∧
      wrapped_index % n_ports ≠ port_i := by
  norm_num

/-- Theorem 10: A SYN-ACK is classified OPEN regardless of the RST flag —
    SYN-ACK takes priority. -/
theorem classify_syn_ack_open (rst : Bool) :
    classify_tcp true rst = ok 0#u8 := by
  simp [classify_tcp, PORT_OPEN]

/-- Theorem 10b: No SYN-ACK but a RST ⇒ CLOSED. -/
theorem classify_rst_closed :
    classify_tcp false true = ok 1#u8 := by
  simp [classify_tcp, PORT_CLOSED]

/-- Theorem 10c: Neither SYN-ACK nor RST ⇒ FILTERED (no response / ICMP). Together
    with 10/10b, classification is total and deterministic: exactly one state. -/
theorem classify_silent_filtered :
    classify_tcp false false = ok 2#u8 := by
  simp [classify_tcp, PORT_FILTERED]

/-- Theorem 11: Retry is absorbing at the bound — no attempt is allowed once
    `attempt = max`, so the retry loop cannot run past `max`. -/
theorem retry_absorbing (max : Std.U32) :
    should_retry max max = ok false := by
  unfold should_retry
  simp

/-- Theorem 11b: `retries_left` is a strictly decreasing measure while retrying
    (`attempt < max`) ⇒ the retry loop terminates. -/
theorem retry_measure_decreases (attempt max : Std.U32)
    (h : attempt < max) :
    (do let next ← attempt + 1#u32
        let l1 ← retries_left attempt max
        let l0 ← retries_left next max
        ok (l0 < l1)) = ok true := by
  unfold retries_left
  apply result_eq_of_spec
  step*
  split_ifs <;> step*

/-- Theorem 12: Backoff never exceeds the cap, for any attempt/base. -/
theorem backoff_le_cap (attempt base_ms cap_ms : Std.U32) :
    (do let b ← backoff_ms attempt base_ms cap_ms; ok (b <= cap_ms)) = ok true := by
  unfold backoff_ms
  apply result_eq_of_spec
  by_cases h : 20#u32 ≤ attempt
  · simp [h]
  ·
    simp [h]
    step*
    split <;> step*

end ScanProofs
