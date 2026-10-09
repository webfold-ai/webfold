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
        assert_eq!(
            ones_complement_sum(&pkt[0..20]),
            0xFFFF,
            "IPv4 header verifies"
        );

        let mut pseudo = [0u8; 32];
        pseudo[0..4].copy_from_slice(&0x0A00_0101u32.to_be_bytes());
        pseudo[4..8].copy_from_slice(&0x5DB8_D822u32.to_be_bytes());
        pseudo[9] = 6;
        pseudo[10..12].copy_from_slice(&20u16.to_be_bytes());
        pseudo[12..32].copy_from_slice(&pkt[20..40]);
        assert_eq!(
            ones_complement_sum(&pseudo),
            0xFFFF,
            "TCP checksum verifies"
        );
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

/// Port states — the production mirror of the proven `classify_tcp` kernel.
pub const PORT_OPEN: u8 = 0;
pub const PORT_CLOSED: u8 = 1;
pub const PORT_FILTERED: u8 = 2;

/// Classify a TCP probe result (SYN-ACK ⇒ open, RST ⇒ closed, else filtered).
/// Total and deterministic; proven in `proof/ScanProofs.lean`.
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

/// Wire orchestration: drive the proven kernel over a transport, without
/// binding to any specific socket. The send/recv boundary is a trait, so the
/// sweep loop is testable with an in-memory mock and the real raw-socket path
/// is a separate, authorization-gated implementation that this module does not
/// enable.
pub mod wire {
    use super::{build_syn, classify_tcp, TargetPlan, PORT_OPEN};
    use std::collections::BTreeMap;

    /// Where built probe packets go. A real implementation writes to a raw
    /// socket; the test mock records them. Errors are the caller's to surface.
    pub trait ProbeSink {
        fn send(&mut self, packet: &[u8; 40]) -> Result<(), String>;
    }

    /// A reply observed for a target: `(dst_ip, syn_ack, rst)`.
    pub type Reply = (u32, bool, bool);

    /// Replies available this pass. A real implementation reads from the socket;
    /// the mock returns a scripted set.
    pub trait ReplySource {
        fn drain(&mut self) -> Vec<Reply>;
    }

    /// One sweep pass: enumerate the plan, build+send a SYN per target, then fold
    /// replies into a deterministic `ip -> port_state` map (deduped, last write
    /// wins per ip). Pure orchestration over the two traits — no socket here.
    pub fn sweep<S: ProbeSink, R: ReplySource>(
        plan: TargetPlan,
        src: u32,
        sport: u16,
        dport: u16,
        seq: u32,
        sink: &mut S,
        replies: &mut R,
    ) -> Result<BTreeMap<u32, u8>, String> {
        let mut sent = 0u64;
        for dst in plan {
            let pkt = build_syn(src, dst, sport, dport, seq);
            sink.send(&pkt)?;
            sent += 1;
        }
        let mut out: BTreeMap<u32, u8> = BTreeMap::new();
        for (ip, syn_ack, rst) in replies.drain() {
            out.insert(ip, classify_tcp(syn_ack, rst));
        }
        let _ = sent;
        Ok(out)
    }

    /// Count of targets a plan would probe — coverage without sending.
    pub fn dry_run_count(plan: TargetPlan) -> u64 {
        plan.count() as u64
    }

    /// Whether a classified result set marks `ip` open.
    pub fn is_open(results: &BTreeMap<u32, u8>, ip: u32) -> bool {
        results.get(&ip) == Some(&PORT_OPEN)
    }

    /// Real raw-socket send/recv (Linux/Unix). This is the actual wire path — a
    /// `SOCK_RAW`/`IPPROTO_TCP` socket with `IP_HDRINCL`, so the 40-byte segment
    /// from [`super::build_syn`] goes out exactly as built.
    ///
    /// Runtime requirements: `CAP_NET_RAW` (root, or `setcap cap_net_raw+ep`),
    /// a Unix host, and — for anything but loopback — an **authorized** target
    /// range under the rules in
    /// `webfold-bench/peer-lanes/INTERNET-SCAN-LANE.md` §0. The type compiles
    /// everywhere `scan-raw` is on; it only functions where those hold.
    #[cfg(all(feature = "scan-raw", unix))]
    pub struct RawSocketSink {
        fd: i32,
    }

    #[cfg(all(feature = "scan-raw", unix))]
    impl RawSocketSink {
        /// Open the raw socket and set `IP_HDRINCL`. Errors (e.g. `EPERM`
        /// without `CAP_NET_RAW`) are returned, not hidden.
        pub fn new() -> Result<Self, String> {
            // SAFETY: plain libc socket setup; fd checked before use.
            let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_RAW, libc::IPPROTO_TCP) };
            if fd < 0 {
                return Err(format!(
                    "socket(SOCK_RAW): {}",
                    std::io::Error::last_os_error()
                ));
            }
            let one: libc::c_int = 1;
            let rc = unsafe {
                libc::setsockopt(
                    fd,
                    libc::IPPROTO_IP,
                    libc::IP_HDRINCL,
                    &one as *const _ as *const libc::c_void,
                    std::mem::size_of::<libc::c_int>() as libc::socklen_t,
                )
            };
            if rc != 0 {
                let e = std::io::Error::last_os_error();
                unsafe { libc::close(fd) };
                return Err(format!("setsockopt(IP_HDRINCL): {e}"));
            }
            Ok(RawSocketSink { fd })
        }
    }

    #[cfg(all(feature = "scan-raw", unix))]
    impl ProbeSink for RawSocketSink {
        fn send(&mut self, packet: &[u8; 40]) -> Result<(), String> {
            // Destination is the IP header's dst field (bytes 16..20), network order.
            let dst = u32::from_be_bytes([packet[16], packet[17], packet[18], packet[19]]);
            let mut sa: libc::sockaddr_in = unsafe { std::mem::zeroed() };
            sa.sin_family = libc::AF_INET as libc::sa_family_t;
            sa.sin_addr.s_addr = dst.to_be(); // s_addr is network order
            let rc = unsafe {
                libc::sendto(
                    self.fd,
                    packet.as_ptr() as *const libc::c_void,
                    packet.len(),
                    0,
                    &sa as *const _ as *const libc::sockaddr,
                    std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
                )
            };
            if rc < 0 {
                return Err(format!("sendto: {}", std::io::Error::last_os_error()));
            }
            if rc as usize != packet.len() {
                return Err(format!("short send: {rc} of {}", packet.len()));
            }
            Ok(())
        }
    }

    #[cfg(all(feature = "scan-raw", unix))]
    impl Drop for RawSocketSink {
        fn drop(&mut self) {
            unsafe { libc::close(self.fd) };
        }
    }

    /// Real raw-socket reply reader (Linux/Unix): reads IP+TCP datagrams and
    /// extracts `(src_ip, syn_ack, rst)` for the classifier. Same requirements
    /// as [`RawSocketSink`]. Non-blocking with a bounded receive budget so
    /// `drain` returns promptly.
    #[cfg(all(feature = "scan-raw", unix))]
    pub struct RawSocketReplySource {
        fd: i32,
        budget: usize,
    }

    #[cfg(all(feature = "scan-raw", unix))]
    impl RawSocketReplySource {
        /// `budget` caps datagrams read per `drain` call.
        pub fn new(budget: usize) -> Result<Self, String> {
            let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_RAW, libc::IPPROTO_TCP) };
            if fd < 0 {
                return Err(format!(
                    "socket(SOCK_RAW): {}",
                    std::io::Error::last_os_error()
                ));
            }
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFL, 0) };
            unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) };
            Ok(RawSocketReplySource { fd, budget })
        }
    }

    #[cfg(all(feature = "scan-raw", unix))]
    impl ReplySource for RawSocketReplySource {
        fn drain(&mut self) -> Vec<Reply> {
            let mut out = Vec::new();
            let mut buf = [0u8; 128];
            for _ in 0..self.budget {
                let n = unsafe {
                    libc::recv(self.fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len(), 0)
                };
                if n <= 0 {
                    break; // EWOULDBLOCK / no more
                }
                let n = n as usize;
                if n < 20 {
                    continue;
                }
                let ihl = ((buf[0] & 0x0F) as usize) * 4;
                if n < ihl + 20 {
                    continue;
                }
                let src = u32::from_be_bytes([buf[12], buf[13], buf[14], buf[15]]);
                let flags = buf[ihl + 13];
                let syn = flags & 0x02 != 0;
                let ack = flags & 0x10 != 0;
                let rst = flags & 0x04 != 0;
                out.push((src, syn && ack, rst));
            }
            out
        }
    }

    #[cfg(all(feature = "scan-raw", unix))]
    impl Drop for RawSocketReplySource {
        fn drop(&mut self) {
            unsafe { libc::close(self.fd) };
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::scan::TargetPlan;

        struct MockSink {
            sent: Vec<[u8; 40]>,
        }
        impl ProbeSink for MockSink {
            fn send(&mut self, p: &[u8; 40]) -> Result<(), String> {
                self.sent.push(*p);
                Ok(())
            }
        }
        struct MockReplies(Vec<Reply>);
        impl ReplySource for MockReplies {
            fn drain(&mut self) -> Vec<Reply> {
                std::mem::take(&mut self.0)
            }
        }

        #[test]
        fn sweep_sends_one_per_target_and_classifies() {
            let base = 0x0A00_0100; // 10.0.1.0/28 = 16 hosts, single worker
            let plan = TargetPlan::new(base, 28, 42, 0, 1);
            let mut sink = MockSink { sent: Vec::new() };
            // scripted replies: .1 open (syn-ack), .2 closed (rst), .3 silent->filtered
            let mut replies = MockReplies(vec![
                (base + 1, true, false),
                (base + 2, false, true),
                (base + 3, false, false),
            ]);
            let out = sweep(plan, 0x0A00_0101, 40000, 443, 1, &mut sink, &mut replies).unwrap();
            assert_eq!(sink.sent.len(), 16, "one SYN per host");
            assert_eq!(out.get(&(base + 1)), Some(&0)); // open
            assert_eq!(out.get(&(base + 2)), Some(&1)); // closed
            assert_eq!(out.get(&(base + 3)), Some(&2)); // filtered
            assert!(is_open(&out, base + 1));
            assert!(!is_open(&out, base + 2));
        }

        #[test]
        fn dry_run_counts_without_sending() {
            let plan = TargetPlan::new(0x0A00_0100, 24, 1, 0, 1);
            assert_eq!(dry_run_count(plan), 256);
        }

        /// Real-I/O proof: drive the sweep through an actual OS socket, but on
        /// loopback only — a UDP socket carrying the built 40-byte SYN buffers to
        /// a local listener. No raw sockets, no external traffic, no privileges;
        /// this only proves the wire layer moves real bytes through a real socket.
        #[test]
        fn sweep_drives_real_loopback_socket() {
            use std::net::UdpSocket;
            use std::time::Duration;

            let listener = UdpSocket::bind("127.0.0.1:0").unwrap();
            listener
                .set_read_timeout(Some(Duration::from_millis(200)))
                .unwrap();
            let target = listener.local_addr().unwrap();

            struct LoopbackSink {
                sock: UdpSocket,
                to: std::net::SocketAddr,
            }
            impl ProbeSink for LoopbackSink {
                fn send(&mut self, p: &[u8; 40]) -> Result<(), String> {
                    self.sock
                        .send_to(p, self.to)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                }
            }

            let sender = UdpSocket::bind("127.0.0.1:0").unwrap();
            let mut sink = LoopbackSink {
                sock: sender,
                to: target,
            };
            let mut replies = MockReplies(Vec::new());

            let base = 0x0A00_0100; // /29 = 8 hosts
            let plan = TargetPlan::new(base, 29, 99, 0, 1);
            sweep(plan, 0x0A00_0101, 33333, 80, 7, &mut sink, &mut replies).unwrap();

            // Drain the listener: every built SYN actually transited the socket.
            let mut got = 0usize;
            let mut buf = [0u8; 64];
            loop {
                match listener.recv_from(&mut buf) {
                    Ok((n, _)) => {
                        assert_eq!(n, 40, "each datagram is a full 40-byte SYN segment");
                        assert_eq!(buf[0], 0x45, "IPv4/IHL preserved over the wire");
                        assert_eq!(buf[33], 0x02, "SYN flag preserved over the wire");
                        got += 1;
                    }
                    Err(_) => break, // timeout: nothing more queued
                }
            }
            assert_eq!(got, 8, "all 8 /29 SYNs transited the loopback socket");
        }

        /// Real raw-socket path end to end, on loopback only. Requires
        /// `CAP_NET_RAW` (root or `setcap cap_net_raw+ep`), so it is `#[ignore]`
        /// by default; run with:
        ///   `cargo test -p webfold --features scan-raw -- --ignored raw_socket`
        /// It sends a crafted SYN to 127.0.0.1 via SOCK_RAW/IP_HDRINCL and reads
        /// it back on a raw receive socket, confirming our exact bytes hit the
        /// wire. No external target — the send path itself is what's verified.
        #[cfg(all(feature = "scan-raw", unix))]
        #[test]
        #[ignore = "needs CAP_NET_RAW; run with --features scan-raw -- --ignored"]
        fn raw_socket_send_and_capture_loopback() {
            let mut rx =
                RawSocketReplySource::new(64).expect("raw recv socket (needs CAP_NET_RAW)");
            let mut tx = RawSocketSink::new().expect("raw send socket (needs CAP_NET_RAW)");
            let lo = 0x7f00_0001u32; // 127.0.0.1
            let seq = 0x0BAD_C0DEu32;
            let pkt = build_syn(lo, lo, 34567, 9, seq); // ->127.0.0.1:9 (discard)
            tx.send(&pkt).expect("raw sendto");
            // Give the kernel a moment, then confirm a TCP segment for our flow
            // appears on the raw receive socket.
            std::thread::sleep(std::time::Duration::from_millis(50));
            let seen = rx.drain();
            assert!(
                seen.iter().any(|&(src, _, _)| src == lo),
                "captured our loopback TCP segment back on the raw socket: {seen:?}"
            );
        }
    }
}
