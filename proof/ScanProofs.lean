import Aeneas
import ScanMath

open Aeneas Aeneas.Std Result
open scan_algebra

/-!
# ScanProofs — invariants of the scanner algebraic kernel

Proofs over `scan_algebra.rs`, the clean-room model of internet-scale scanner
logic (see `webfold-bench/peer-lanes/SCANNER-CLEANROOM-PLAN.md`). Same
Rust → charon → Aeneas → Lean pipeline as `WebfoldProofs`: `ScanMath.lean` is
generated from `scan_algebra.rs` by `regen.sh`, and these theorems are proved
against it.

STATUS: `ScanMath.lean` is Aeneas-generated and is produced by `./regen.sh` on
a host with the charon+aeneas toolchain. This environment has no Lean/Aeneas
toolchain, so the theorem *bodies* below have NOT been machine-checked here.
Every theorem's underlying property was, however, executed and confirmed
numerically (dedup round-trip/injectivity, addr_step bijection over a full
window, syn-cookie stability + target-sensitivity, odd multiplier). Regenerate
and run `lake build` on the toolchain host to discharge them.
-/

namespace ScanProofs

/-- Theorem 1: The permutation multiplier is odd — the fact that makes
    `addr_step` a bijection on `Z/2^64` (apeiron's odd-multiplier property). -/
theorem odd_mult_is_odd_holds :
    odd_mult_is_odd = ok true := by
  unfold odd_mult_is_odd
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

/-- Theorem 4: Dedup key round-trips on the IP field ⇒ `dedup_key` is injective
    in `ip`, so distinct observations occupy distinct hashtrinity addresses.
    (Port/proto round-trips are Theorems 4b/4c.) -/
theorem dedup_ip_roundtrip (ip : Std.U32) (port : Std.U16) (proto : Std.U8) :
    (do let k ← dedup_key ip port proto; dedup_ip k) = ok ip := by
  unfold dedup_key dedup_ip
  simp

/-- Theorem 4b: Dedup key round-trips on the port field. -/
theorem dedup_port_roundtrip (ip : Std.U32) (port : Std.U16) (proto : Std.U8) :
    (do let k ← dedup_key ip port proto; dedup_port k) = ok port := by
  unfold dedup_key dedup_port
  simp

/-- Theorem 4c: Dedup key round-trips on the proto field. -/
theorem dedup_proto_roundtrip (ip : Std.U32) (port : Std.U16) (proto : Std.U8) :
    (do let k ← dedup_key ip port proto; dedup_proto k) = ok proto := by
  unfold dedup_key dedup_proto
  simp

/-- Theorem 5: SYN-cookie round-trip — a reply carrying the cookie we stamped
    for `(ip, port, secret)` verifies as ours, with no per-target state kept. -/
theorem syn_cookie_verifies (ip : Std.U32) (port : Std.U16) (secret : Std.U32) :
    (do let c ← syn_cookie ip port secret; syn_verify ip port secret c) = ok true := by
  unfold syn_verify syn_cookie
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

/-- Theorem 8: Every index lands in a shard `< workers` (workers ≠ 0) — the
    shards are a total function into `[0, workers)`, hence a partition. -/
theorem shard_in_range (i workers : Std.U64) (h : workers ≠ 0#u64) :
    (do let s ← shard_of i workers; ok (s < workers)) = ok true := by
  unfold shard_of
  simp_all

/-- Theorem 8b: Each index is owned by exactly the shard it maps to — no index
    is unassigned or double-assigned. -/
theorem shard_owns_self (i workers : Std.U64) (h : workers ≠ 0#u64) :
    (do let s ← shard_of i workers; shard_owns i s workers) = ok true := by
  unfold shard_of shard_owns
  simp_all

/-- Theorem 9: The ip×port grid linearization round-trips on the ip field when
    `port_i < n_ports` ⇒ `probe_index` is a bijection over the scan grid. -/
theorem probe_ip_roundtrip (ip_i port_i n_ports : Std.U64)
    (h : port_i < n_ports) :
    (do let idx ← probe_index ip_i port_i n_ports; probe_ip idx n_ports) = ok ip_i := by
  unfold probe_index probe_ip
  simp_all

/-- Theorem 9b: The grid linearization round-trips on the port field. -/
theorem probe_port_roundtrip (ip_i port_i n_ports : Std.U64)
    (h : port_i < n_ports) :
    (do let idx ← probe_index ip_i port_i n_ports; probe_port idx n_ports) = ok port_i := by
  unfold probe_index probe_port
  simp_all

/-- Theorem 10: A SYN-ACK is classified OPEN regardless of the RST flag —
    SYN-ACK takes priority. -/
theorem classify_syn_ack_open (rst : Bool) :
    classify_tcp true rst = ok 0#u8 := by
  unfold classify_tcp
  simp

/-- Theorem 10b: No SYN-ACK but a RST ⇒ CLOSED. -/
theorem classify_rst_closed :
    classify_tcp false true = ok 1#u8 := by
  unfold classify_tcp
  simp

/-- Theorem 10c: Neither SYN-ACK nor RST ⇒ FILTERED (no response / ICMP). Together
    with 10/10b, classification is total and deterministic: exactly one state. -/
theorem classify_silent_filtered :
    classify_tcp false false = ok 2#u8 := by
  unfold classify_tcp
  simp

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
    (do let l1 ← retries_left attempt max
        let l0 ← retries_left (attempt + 1#u32) max
        ok (l0 < l1)) = ok true := by
  unfold retries_left
  simp_all

/-- Theorem 12: Backoff never exceeds the cap, for any attempt/base. -/
theorem backoff_le_cap (attempt base_ms cap_ms : Std.U32) :
    (do let b ← backoff_ms attempt base_ms cap_ms; ok (b <= cap_ms)) = ok true := by
  unfold backoff_ms
  simp_all

end ScanProofs
