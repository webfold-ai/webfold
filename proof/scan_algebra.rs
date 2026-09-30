//! Webfold Scanner Algebraic Kernel for Aeneas Extraction.
//!
//! Clean-room model of the load-bearing logic in an internet-scale scanner
//! (address iteration, blocklist gating, rate bounding, stateless-SYN cookie,
//! result dedup, fingerprint-priority orthogonality). See
//! `webfold-bench/peer-lanes/SCANNER-CLEANROOM-PLAN.md`: the incumbents
//! (ZMap/masscan/RustScan/…) are modelled from public behaviour, proven here,
//! and re-implemented on the apeiron + hashtrinity primitives — nothing of
//! theirs is vendored. These functions consume the kernel's algebra; they do
//! not modify hashtrinity or apeiron.
//!
//! Every function is pure, total, and `#![no_std]` so Aeneas can translate it.

#![no_std]

/// apeiron's odd golden-ratio multiplier. Odd ⇒ multiplication by it is a
/// bijection on `Z/2^64` (see `apeiron/src/coord.rs`); this is the address
/// permutation's core, the same primitive masscan/ZMap use to walk the space
/// in scrambled order without repeats.
pub const ODD_MULT: u64 = 0x9E37_79B9_7F4A_7C15;

/// The multiplier is odd — the single fact that makes `addr_step` a bijection.
#[inline]
pub fn odd_mult_is_odd() -> bool {
    ODD_MULT & 1 == 1
}

/// Keyed permutation step over the u64 index space: `i·ODD_MULT + key`.
/// Bijective in `i` for any fixed `key` (odd multiplier + additive key are both
/// units of `Z/2^64`), so iterating `i = 0..n` visits `n` distinct targets.
#[inline]
pub fn addr_step(i: u64, key: u64) -> u64 {
    i.wrapping_mul(ODD_MULT).wrapping_add(key)
}

/// Blocklist gate: emit decision for an address. `blocked ⇒ false` (never
/// emitted), for any address. Composes after `addr_step` without leaving a hole.
#[inline]
pub fn blocklist_emit(blocked: bool) -> bool {
    !blocked
}

/// Per-window rate gate: another probe may be sent only while `sent < cap`.
/// Absorbing at the cap: `rate_ok(cap, cap) = false`.
#[inline]
pub fn rate_ok(sent: u32, cap: u32) -> bool {
    sent < cap
}

/// Stateless-SYN cookie: derive the sequence number we stamp into a probe from
/// the target, so a reply is recognised as ours without per-target state
/// (masscan's design). Uses the same odd-multiplier guard as the permutation.
#[inline]
pub fn syn_cookie(ip: u32, port: u16, secret: u32) -> u32 {
    let mixed = (ip as u64)
        .wrapping_mul(ODD_MULT)
        .wrapping_add((port as u64) << 16)
        .wrapping_add(secret as u64);
    (mixed >> 32) as u32 ^ (mixed as u32)
}

/// A reply is ours iff its acknowledged cookie equals the one we would stamp.
#[inline]
pub fn syn_verify(ip: u32, port: u16, secret: u32, ack_cookie: u32) -> bool {
    syn_cookie(ip, port, secret) == ack_cookie
}

/// Pack a `(ip, port, proto)` observation into one hashtrinity address. The key
/// is its own address; distinct observations get distinct keys (injective),
/// so the result table dedups without a side map.
#[inline]
pub fn dedup_key(ip: u32, port: u16, proto: u8) -> u64 {
    ((ip as u64) << 24) | ((port as u64) << 8) | (proto as u64)
}

/// Inverse of `dedup_key` for the IP field — round-trip witnesses injectivity.
#[inline]
pub fn dedup_ip(key: u64) -> u32 {
    (key >> 24) as u32
}

/// Inverse of `dedup_key` for the port field.
#[inline]
pub fn dedup_port(key: u64) -> u16 {
    (key >> 8) as u16
}

/// Inverse of `dedup_key` for the proto field.
#[inline]
pub fn dedup_proto(key: u64) -> u8 {
    key as u8
}

/// Fingerprint decision: a banner is classified (matched) exactly when its
/// resolved score meets the rule threshold. The complementary projection
/// (`fp_unmatched`) is orthogonal — no banner is both matched and unmatched at
/// one threshold (the recog/nmap "one product per resolved priority" rule,
/// same shape as extract_algebra's chrome/content duality).
#[inline]
pub fn fp_match(score: u32, threshold: u32) -> bool {
    score >= threshold
}

/// Complementary projection to `fp_match`.
#[inline]
pub fn fp_unmatched(score: u32, threshold: u32) -> bool {
    score < threshold
}

// ── Address plane: CIDR enumeration, worker sharding, ip×port grid ──────────
// The permutation (`addr_step`) scrambles an index; these map the index to and
// from the concrete target space a scan actually walks.

/// Number of host addresses in an IPv4 CIDR of the given prefix length.
/// `prefix_len` in `0..=32`; `host_count(32) = 1`, `host_count(24) = 256`.
#[inline]
pub fn host_count(prefix_len: u8) -> u64 {
    1u64 << (32u8 - prefix_len)
}

/// The i-th address in a CIDR block: `base + i` (base is the aligned network
/// address, so for `i < host_count` this stays inside the block).
#[inline]
pub fn cidr_addr(base: u32, i: u32) -> u32 {
    base.wrapping_add(i)
}

/// Recover the host index from an address in the block — inverse of `cidr_addr`.
#[inline]
pub fn cidr_host(base: u32, addr: u32) -> u32 {
    addr.wrapping_sub(base)
}

/// Which of `workers` shards owns index `i`. Workers sum their own shard with
/// zero coordination — the parallel-scan analogue of the template monoid.
#[inline]
pub fn shard_of(i: u64, workers: u64) -> u64 {
    i % workers
}

/// Whether shard `w` owns index `i`.
#[inline]
pub fn shard_owns(i: u64, w: u64, workers: u64) -> bool {
    i % workers == w
}

/// Linearize an `(ip_index, port_index)` grid point into one scan index.
#[inline]
pub fn probe_index(ip_i: u64, port_i: u64, n_ports: u64) -> u64 {
    ip_i.wrapping_mul(n_ports).wrapping_add(port_i)
}

/// Recover the ip index from a linear probe index — inverse when `port_i < n_ports`.
#[inline]
pub fn probe_ip(idx: u64, n_ports: u64) -> u64 {
    idx / n_ports
}

/// Recover the port index from a linear probe index.
#[inline]
pub fn probe_port(idx: u64, n_ports: u64) -> u64 {
    idx % n_ports
}

// ── Probe lifecycle: response classification, retry termination, backoff ─────
// The address plane decides what to send and where; this decides what a reply
// means and when to stop.

/// Port states. A scan result is exactly one of these.
pub const PORT_OPEN: u8 = 0;
pub const PORT_CLOSED: u8 = 1;
pub const PORT_FILTERED: u8 = 2;

/// Classify a TCP probe result: SYN-ACK ⇒ open, RST ⇒ closed, neither
/// (no response / ICMP unreachable) ⇒ filtered. Total and deterministic —
/// every input yields exactly one of the three states, SYN-ACK taking priority.
#[inline]
pub fn classify_tcp(syn_ack: bool, rst: bool) -> u8 {
    if syn_ack {
        PORT_OPEN
    } else if rst {
        PORT_CLOSED
    } else {
        PORT_FILTERED
    }
}

/// Whether another attempt is allowed. Absorbing at `max`.
#[inline]
pub fn should_retry(attempt: u32, max: u32) -> bool {
    attempt < max
}

/// Retries remaining — a strictly decreasing measure while `should_retry` holds,
/// so the retry loop terminates.
#[inline]
pub fn retries_left(attempt: u32, max: u32) -> u32 {
    if attempt >= max {
        0
    } else {
        max - attempt
    }
}

/// Capped exponential backoff. `attempt` is clamped so the shift can't overflow;
/// the result never exceeds `cap_ms`.
#[inline]
pub fn backoff_ms(attempt: u32, base_ms: u32, cap_ms: u32) -> u32 {
    if attempt >= 20 {
        return cap_ms;
    }
    let v: u64 = (base_ms as u64) << attempt;
    if v >= cap_ms as u64 {
        cap_ms
    } else {
        v as u32
    }
}
