//! Scanner implementation surface — the proven kernel (`proof/scan_algebra.rs`)
//! turned into real code.
//!
//! Two pieces, both pure and network-free:
//! - [`TargetPlan`]: an iterator that enumerates a CIDR's targets in permuted
//!   order for one worker shard, composing the kernel's `cidr`, `shard`,
//!   permutation and `probe_index` logic. Full coverage, no repeat, no overlap
//!   between shards — the properties `ScanProofs` states.
//! - [`build_syn`] / [`internet_checksum`]: build a real IPv4 + TCP SYN segment
//!   with correct RFC 1071 checksums.
//!
//! This module sends nothing. Actually putting packets on a wire is a separate,
//! `transport`-backed layer gated on the authorization rules in
//! `webfold-bench/peer-lanes/INTERNET-SCAN-LANE.md` §0. Feature-gated behind
//! `scan` so it is additive and off by default.

/// apeiron's odd golden-ratio multiplier — bijection on `Z/2^64` (see
/// `proof/scan_algebra.rs`), the address permutation's core.
pub const ODD_MULT: u64 = 0x9E37_79B9_7F4A_7C15;

/// Host count of an IPv4 CIDR prefix (`0..=32`).
#[inline]
pub fn host_count(prefix_len: u8) -> u64 {
    1u64 << (32 - prefix_len as u32)
}

/// Permuted index: scramble `i` within `[0, n)` by walking the odd-multiplier
/// bijection and rejection-sampling back into range (cycle-walking). Because the
/// multiply is a bijection on the whole word, iterating `i = 0..n` yields `n`
/// distinct in-range values — complete coverage, no repeat.
#[inline]
pub fn permuted(i: u64, key: u64, n: u64) -> u64 {
    if n == 0 {
        return 0;
    }
    let mut x = i;
    loop {
        let scrambled = x.wrapping_mul(ODD_MULT).wrapping_add(key);
        let candidate = scrambled % n.next_power_of_two();
        if candidate < n {
            return candidate;
        }
        x = candidate.wrapping_add(1);
    }
}

/// One worker's slice of a CIDR scan, emitted in permuted order.
///
/// `worker`/`workers` shard the host index space with zero coordination; only
/// indices `i` with `i % workers == worker` are emitted, so the shards
/// partition the block with no overlap and no gap.
pub struct TargetPlan {
    base: u32,
    key: u64,
    n: u64,
    workers: u64,
    worker: u64,
    next: u64,
}

impl TargetPlan {
    /// `base` is the aligned network address (host bits zero). `key` seeds the
    /// permutation. `worker` in `0..workers`.
    pub fn new(base: u32, prefix_len: u8, key: u64, worker: u64, workers: u64) -> Self {
        TargetPlan {
            base,
            key,
            n: host_count(prefix_len),
            workers: workers.max(1),
            worker: worker.min(workers.saturating_sub(1).max(0)),
            next: 0,
        }
    }
}

impl Iterator for TargetPlan {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        while self.next < self.n {
            let i = self.next;
            self.next += 1;
            if i % self.workers == self.worker {
                let host = permuted(i, self.key, self.n);
                return Some(self.base.wrapping_add(host as u32));
            }
        }
        None
    }
}

/// RFC 1071 ones-complement sum over a byte slice (odd length zero-padded).
#[inline]
pub fn ones_complement_sum(data: &[u8]) -> u16 {
    let mut sum: u32 = 0;
    let mut i = 0;
    while i + 1 < data.len() {
        sum += ((data[i] as u32) << 8) | data[i + 1] as u32;
        i += 2;
    }
    if i < data.len() {
        sum += (data[i] as u32) << 8;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    sum as u16
}

/// Internet checksum: the ones-complement of the ones-complement sum.
#[inline]
pub fn internet_checksum(data: &[u8]) -> u16 {
    !ones_complement_sum(data)
}

/// Build a 40-byte IPv4 + TCP SYN segment from `src` to `dst:dport`, source port
/// `sport`, sequence `seq`. Both checksums are computed and placed.
pub fn build_syn(src: u32, dst: u32, sport: u16, dport: u16, seq: u32) -> [u8; 40] {
    let mut p = [0u8; 40];
    // ---- IPv4 header (20 bytes) ----
    p[0] = 0x45; // version 4, IHL 5
    p[1] = 0x00; // DSCP/ECN
    p[2..4].copy_from_slice(&40u16.to_be_bytes()); // total length
    p[4..6].copy_from_slice(&0u16.to_be_bytes()); // id
    p[6] = 0x40; // flags: don't fragment
    p[7] = 0x00;
    p[8] = 64; // TTL
    p[9] = 6; // protocol TCP
    // p[10..12] checksum, left zero for computation
    p[12..16].copy_from_slice(&src.to_be_bytes());
    p[16..20].copy_from_slice(&dst.to_be_bytes());
    let ip_ck = internet_checksum(&p[0..20]);
    p[10..12].copy_from_slice(&ip_ck.to_be_bytes());
    // ---- TCP header (20 bytes) ----
    p[20..22].copy_from_slice(&sport.to_be_bytes());
    p[22..24].copy_from_slice(&dport.to_be_bytes());
    p[24..28].copy_from_slice(&seq.to_be_bytes());
    p[28..32].copy_from_slice(&0u32.to_be_bytes()); // ack
    p[32] = 0x50; // data offset 5, reserved 0
    p[33] = 0x02; // flags: SYN
    p[34..36].copy_from_slice(&65535u16.to_be_bytes()); // window
    // p[36..38] checksum zero for computation, p[38..40] urgent
    // TCP checksum covers a 12-byte pseudo-header + the 20-byte TCP header.
    let mut pseudo = [0u8; 32];
    pseudo[0..4].copy_from_slice(&src.to_be_bytes());
    pseudo[4..8].copy_from_slice(&dst.to_be_bytes());
    pseudo[8] = 0;
    pseudo[9] = 6; // protocol
    pseudo[10..12].copy_from_slice(&20u16.to_be_bytes()); // TCP length
    pseudo[12..32].copy_from_slice(&p[20..40]);
    let tcp_ck = internet_checksum(&pseudo);
    p[36..38].copy_from_slice(&tcp_ck.to_be_bytes());
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn plan_covers_block_once_across_shards() {
        // A /28 = 16 hosts, split across 3 workers: union is exactly the block,
        // shards disjoint (no address emitted twice).
        let base = 0x0A00_0100; // 10.0.1.0
        let (prefix, key, workers) = (28u8, 0xDEAD_BEEFu64, 3u64);
        let mut all: Vec<u32> = Vec::new();
        for w in 0..workers {
            for addr in TargetPlan::new(base, prefix, key, w, workers) {
                all.push(addr);
            }
        }
        let set: HashSet<u32> = all.iter().copied().collect();
        assert_eq!(all.len(), 16, "no address emitted twice");
        assert_eq!(set.len(), 16, "16 distinct addresses");
        for h in 0..16u32 {
            assert!(set.contains(&(base + h)), "10.0.1.{h} covered");
        }
    }

    #[test]
    fn shards_are_disjoint() {
        let base = 0x0A00_0100;
        let (prefix, key, workers) = (24u8, 7u64, 4u64);
        let mut seen: HashSet<u32> = HashSet::new();
        for w in 0..workers {
            for addr in TargetPlan::new(base, prefix, key, w, workers) {
                assert!(seen.insert(addr), "no overlap between shards at {addr:x}");
            }
        }
        assert_eq!(seen.len(), 256);
    }

    #[test]
    fn ipv4_and_tcp_checksums_verify() {
        // A correct checksum makes the ones-complement sum over the whole
        // checksummed region 0xFFFF (verification yields the all-ones word).
        let pkt = build_syn(0x0A00_0101, 0x5DB8_D822, 40000, 443, 0x1234_5678);
        assert_eq!(ones_complement_sum(&pkt[0..20]), 0xFFFF, "IPv4 header verifies");

        let mut pseudo = [0u8; 32];
        pseudo[0..4].copy_from_slice(&0x0A00_0101u32.to_be_bytes());
        pseudo[4..8].copy_from_slice(&0x5DB8_D822u32.to_be_bytes());
        pseudo[9] = 6;
        pseudo[10..12].copy_from_slice(&20u16.to_be_bytes());
        pseudo[12..32].copy_from_slice(&pkt[20..40]);
        assert_eq!(ones_complement_sum(&pseudo), 0xFFFF, "TCP checksum verifies");
    }

    #[test]
    fn syn_flag_and_shape() {
        let pkt = build_syn(1, 2, 3, 4, 5);
        assert_eq!(pkt[0], 0x45); // IPv4, IHL 5
        assert_eq!(pkt[9], 6); // TCP
        assert_eq!(pkt[33], 0x02); // SYN only
        assert_eq!(u16::from_be_bytes([pkt[2], pkt[3]]), 40); // total length
    }
}
