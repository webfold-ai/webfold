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
