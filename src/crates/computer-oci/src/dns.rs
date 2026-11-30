//! The DNS stub a Computer with an allow-list talks to.
//!
//! The guest's `resolv.conf` names the host end of its veth. The stub answers `A` queries for the
//! exact names the policy allows, and nothing else: every other name is `NXDOMAIN`, so a workload
//! cannot use DNS to exfiltrate data or to learn about internal names, and nothing is forwarded
//! upstream on the guest's behalf for names it was never allowed. Before an answer is sent the
//! resolved addresses are installed in the Computer's nftables set, so the firewall opens exactly
//! as wide as the answer, for as long as its TTL plus a grace period.
//!
//! Answers in private, loopback, link-local, CGNAT or reserved space are dropped (SSRF defence): a
//! name that resolves into internal space gets an empty answer.

use crate::egress::{is_reserved, Resolver};
use std::collections::BTreeSet;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Seconds an answer is valid.
pub const ANSWER_TTL: u32 = 60;
/// Longest query datagram read.
const MAX_QUERY: usize = 512;

/// Called with the allowed name and the addresses to open before the guest is told about them.
pub type OnResolve = Arc<dyn Fn(&str, &[Ipv4Addr]) + Send + Sync>;

/// Counters, readable while the stub runs.
#[derive(Debug, Default)]
pub struct DnsStats {
    /// Queries answered with addresses.
    pub answered: AtomicU64,
    /// Queries for names that are not allowed, or whose answer was unusable.
    pub refused: AtomicU64,
    /// Datagrams dropped (malformed or over the rate limit).
    pub dropped: AtomicU64,
}

/// What the stub decided about one query.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Not a query we can parse: no reply.
    Drop,
    /// Reply with this rcode and these addresses.
    Reply {
        name: String,
        qtype: u16,
        rcode: u8,
        addrs: Vec<Ipv4Addr>,
        raw: Vec<u8>,
    },
}

/// Parses a query. Returns the lowercase name, the type and the question section bytes
/// (name + type + class), and the header id/flags.
fn parse_query(q: &[u8]) -> Option<(u16, u16, String, u16, &[u8])> {
    if q.len() < 12 || q.len() > MAX_QUERY {
        return None;
    }
    let id = u16::from_be_bytes([q[0], q[1]]);
    let flags = u16::from_be_bytes([q[2], q[3]]);
    if flags & 0x8000 != 0 || (flags >> 11) & 0xf != 0 {
        return None; // a response, or not a standard query
    }
    let qd = u16::from_be_bytes([q[4], q[5]]);
    let an = u16::from_be_bytes([q[6], q[7]]);
    let ns = u16::from_be_bytes([q[8], q[9]]);
    if qd != 1 || an != 0 || ns != 0 {
        return None;
    }
    let mut i = 12;
    let mut name = String::new();
    loop {
        let len = *q.get(i)? as usize;
        i += 1;
        if len == 0 {
            break;
        }
        if len > 63 {
            return None; // also rejects compression pointers in the question
        }
        let label = q.get(i..i + len)?;
        i += len;
        if !name.is_empty() {
            name.push('.');
        }
        for b in label {
            let c = b.to_ascii_lowercase();
            if !(c.is_ascii_alphanumeric() || c == b'-' || c == b'_') {
                return None;
            }
            name.push(c as char);
        }
        if name.len() > 253 {
            return None;
        }
    }
    let qtype = u16::from_be_bytes([*q.get(i)?, *q.get(i + 1)?]);
    let qclass = u16::from_be_bytes([*q.get(i + 2)?, *q.get(i + 3)?]);
    if qclass != 1 || name.is_empty() {
        return None;
    }
    Some((id, flags, name, qtype, &q[12..i + 4]))
}

fn build_reply(id: u16, flags: u16, question: &[u8], rcode: u8, addrs: &[Ipv4Addr]) -> Vec<u8> {
    let mut r = Vec::with_capacity(12 + question.len() + addrs.len() * 16);
    r.extend_from_slice(&id.to_be_bytes());
    // QR, opcode 0, RD copied, RA set.
    let out_flags: u16 = 0x8000 | (flags & 0x0100) | 0x0080 | u16::from(rcode & 0xf);
    r.extend_from_slice(&out_flags.to_be_bytes());
    r.extend_from_slice(&1u16.to_be_bytes());
    r.extend_from_slice(&(addrs.len() as u16).to_be_bytes());
    r.extend_from_slice(&0u16.to_be_bytes());
    r.extend_from_slice(&0u16.to_be_bytes());
    r.extend_from_slice(question);
    for a in addrs {
        r.extend_from_slice(&[0xc0, 0x0c]); // pointer to the question name
        r.extend_from_slice(&1u16.to_be_bytes()); // A
        r.extend_from_slice(&1u16.to_be_bytes()); // IN
        r.extend_from_slice(&ANSWER_TTL.to_be_bytes());
        r.extend_from_slice(&4u16.to_be_bytes());
        r.extend_from_slice(&a.octets());
    }
    r
}

/// Decides one query. Pure apart from the resolver and the `on_resolve` callback.
pub(crate) fn decide(
    query: &[u8],
    allowed: &BTreeSet<String>,
    resolver: &dyn Resolver,
    on_resolve: &dyn Fn(&str, &[Ipv4Addr]),
) -> Decision {
    let Some((id, flags, name, qtype, question)) = parse_query(query) else {
        return Decision::Drop;
    };
    let reply = |rcode: u8, addrs: Vec<Ipv4Addr>| Decision::Reply {
        raw: build_reply(id, flags, question, rcode, &addrs),
        name: name.clone(),
        qtype,
        rcode,
        addrs,
    };
    if !allowed.contains(&name) {
        return reply(3, Vec::new()); // NXDOMAIN
    }
    if qtype != 1 {
        // AAAA and everything else for an allowed name: "exists, nothing of that type".
        return reply(0, Vec::new());
    }
    let addrs: Vec<Ipv4Addr> = resolver
        .resolve(&name)
        .unwrap_or_default()
        .into_iter()
        .filter(|a| !is_reserved(*a))
        .take(8)
        .collect();
    if addrs.is_empty() {
        return reply(2, Vec::new()); // SERVFAIL: unresolvable, or only internal answers
    }
    on_resolve(&name, &addrs);
    reply(0, addrs)
}

/// Token bucket: at most `rate` replies per second with a burst of twice that.
struct Bucket {
    tokens: f64,
    rate: f64,
    last: Instant,
}

impl Bucket {
    fn take(&mut self) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + dt * self.rate).min(self.rate * 2.0);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// A running stub. Dropping it stops the thread.
pub struct DnsStub {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// Live counters.
    pub stats: Arc<DnsStats>,
}

impl DnsStub {
    /// Binds `addr` (UDP) and serves until stopped.
    pub fn start(
        addr: SocketAddr,
        allowed: BTreeSet<String>,
        resolver: Arc<dyn Resolver>,
        on_resolve: OnResolve,
    ) -> std::io::Result<DnsStub> {
        let sock = UdpSocket::bind(addr)?;
        sock.set_read_timeout(Some(Duration::from_millis(100)))?;
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(DnsStats::default());
        let (s2, st2) = (stop.clone(), stats.clone());
        let thread = std::thread::Builder::new()
            .name("computer-dns".into())
            .spawn(move || {
                let mut bucket = Bucket {
                    tokens: 100.0,
                    rate: 50.0,
                    last: Instant::now(),
                };
                let mut buf = [0u8; MAX_QUERY + 1];
                while !s2.load(Ordering::Relaxed) {
                    let Ok((n, peer)) = sock.recv_from(&mut buf) else {
                        continue;
                    };
                    if !bucket.take() {
                        st2.dropped.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    match decide(&buf[..n], &allowed, resolver.as_ref(), on_resolve.as_ref()) {
                        Decision::Drop => {
                            st2.dropped.fetch_add(1, Ordering::Relaxed);
                        }
                        Decision::Reply { rcode, raw, .. } => {
                            if rcode == 0 {
                                st2.answered.fetch_add(1, Ordering::Relaxed);
                            } else {
                                st2.refused.fetch_add(1, Ordering::Relaxed);
                            }
                            let _ = sock.send_to(&raw, peer);
                        }
                    }
                }
            })?;
        Ok(DnsStub {
            stop,
            thread: Some(thread),
            stats,
        })
    }

    /// Stops the thread and waits for it.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for DnsStub {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::egress::StaticResolver;
    use std::sync::Mutex;

    fn query(name: &str, qtype: u16) -> Vec<u8> {
        let mut q = vec![0x12, 0x34, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
        for l in name.split('.') {
            q.push(l.len() as u8);
            q.extend_from_slice(l.as_bytes());
        }
        q.push(0);
        q.extend_from_slice(&qtype.to_be_bytes());
        q.extend_from_slice(&1u16.to_be_bytes());
        q
    }

    fn allowed() -> BTreeSet<String> {
        ["api.example.test".to_string()].into()
    }

    fn resolver() -> StaticResolver {
        StaticResolver::new(&[
            ("api.example.test", &["198.51.100.7"]),
            ("evil.example.test", &["198.51.100.8"]),
            ("inner.example.test", &["10.1.2.3"]),
        ])
    }

    #[test]
    fn an_allowed_name_is_answered_and_its_addresses_opened_first() {
        let opened = Mutex::new(Vec::new());
        let d = decide(
            &query("API.Example.Test", 1),
            &allowed(),
            &resolver(),
            &|n, a| {
                opened.lock().unwrap().push((n.to_string(), a.to_vec()));
            },
        );
        let Decision::Reply {
            rcode, addrs, raw, ..
        } = d
        else {
            panic!("no reply")
        };
        assert_eq!(rcode, 0);
        assert_eq!(addrs, vec!["198.51.100.7".parse::<Ipv4Addr>().unwrap()]);
        assert_eq!(opened.lock().unwrap().len(), 1);
        // Header: response bit, same id, one question, one answer; the A record ends the datagram.
        assert_eq!(&raw[0..2], &[0x12, 0x34]);
        assert_eq!(raw[2] & 0x80, 0x80);
        assert_eq!(&raw[6..8], &[0, 1]);
        assert_eq!(&raw[raw.len() - 4..], &[198, 51, 100, 7]);
    }

    #[test]
    fn everything_else_is_nxdomain_and_opens_nothing() {
        let opened = Mutex::new(0);
        let on = |_: &str, _: &[Ipv4Addr]| *opened.lock().unwrap() += 1;
        for name in [
            "evil.example.test",
            "example.test",
            "a.api.example.test",
            "localhost",
        ] {
            let Decision::Reply { rcode, addrs, .. } =
                decide(&query(name, 1), &allowed(), &resolver(), &on)
            else {
                panic!("no reply for {name}")
            };
            assert_eq!(rcode, 3, "{name}");
            assert!(addrs.is_empty());
        }
        assert_eq!(*opened.lock().unwrap(), 0);
    }

    #[test]
    fn internal_answers_are_never_handed_out() {
        let mut a = allowed();
        a.insert("inner.example.test".into());
        let opened = Mutex::new(0);
        let d = decide(&query("inner.example.test", 1), &a, &resolver(), &|_, _| {
            *opened.lock().unwrap() += 1;
        });
        let Decision::Reply { rcode, addrs, .. } = d else {
            panic!()
        };
        assert_eq!(rcode, 2);
        assert!(addrs.is_empty());
        assert_eq!(*opened.lock().unwrap(), 0);
    }

    #[test]
    fn aaaa_for_an_allowed_name_is_empty_not_an_error() {
        let Decision::Reply { rcode, addrs, .. } = decide(
            &query("api.example.test", 28),
            &allowed(),
            &resolver(),
            &|_, _| {},
        ) else {
            panic!()
        };
        assert_eq!(rcode, 0);
        assert!(addrs.is_empty());
    }

    #[test]
    fn malformed_datagrams_get_no_reply() {
        let on = |_: &str, _: &[Ipv4Addr]| {};
        let good = query("api.example.test", 1);
        // Every truncation of a valid query, and single-byte corruptions, must not panic.
        for cut in 0..good.len() {
            let _ = decide(&good[..cut], &allowed(), &resolver(), &on);
        }
        for i in 0..good.len() {
            let mut b = good.clone();
            b[i] ^= 0xff;
            let _ = decide(&b, &allowed(), &resolver(), &on);
        }
        // A response, a compression pointer in the question, an oversize label, a bad class.
        let mut resp = good.clone();
        resp[2] |= 0x80;
        assert_eq!(decide(&resp, &allowed(), &resolver(), &on), Decision::Drop);
        let mut ptr = good.clone();
        ptr[12] = 0xc0;
        assert_eq!(decide(&ptr, &allowed(), &resolver(), &on), Decision::Drop);
        let mut big = good.clone();
        big[12] = 64;
        assert_eq!(decide(&big, &allowed(), &resolver(), &on), Decision::Drop);
        let mut class = good.clone();
        let n = class.len();
        class[n - 1] = 3;
        assert_eq!(decide(&class, &allowed(), &resolver(), &on), Decision::Drop);
        assert_eq!(
            decide(&vec![0u8; 600], &allowed(), &resolver(), &on),
            Decision::Drop
        );
    }

    #[test]
    fn the_stub_serves_over_a_socket_and_stops() {
        let probe = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = probe.local_addr().unwrap();
        drop(probe);
        let mut stub = DnsStub::start(
            addr,
            allowed(),
            Arc::new(resolver()),
            Arc::new(|_: &str, _: &[Ipv4Addr]| {}),
        )
        .unwrap();
        let c = UdpSocket::bind("127.0.0.1:0").unwrap();
        c.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        c.send_to(&query("api.example.test", 1), addr).unwrap();
        let mut buf = [0u8; 512];
        let (n, _) = c.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[n - 4..n], &[198, 51, 100, 7]);
        c.send_to(&query("nope.example.test", 1), addr).unwrap();
        let (n, _) = c.recv_from(&mut buf).unwrap();
        assert_eq!(buf[3] & 0xf, 3, "NXDOMAIN, len {n}");
        assert_eq!(stub.stats.answered.load(Ordering::Relaxed), 1);
        assert_eq!(stub.stats.refused.load(Ordering::Relaxed), 1);
        stub.stop();
    }
}
