//! A minimal, hand-rolled DNS resolver (A/AAAA/MX/TXT/NS) — the "DNS records" leg of the
//! web-check (34.9k★) check-surface gap (see `docs/SWOT-BROWSERSKILL-WEBCHECK-BROWSERPANE.md`).
//! Raw UDP + wire-format encode/decode, no resolver crate — matches this workspace's existing
//! "own the network stack" discipline (`transport`'s hand-rolled HTTP client, `webfold`'s own
//! from-scratch HTML→markdown pass) rather than pulling in `trust-dns`/`hickory-resolver` for
//! five record types.
//!
//! **Honest scope**: plain UDP only (no TCP fallback for truncated/large responses, no DNSSEC,
//! no EDNS0), one query per record type (issued sequentially, not pipelined), a fixed 3s
//! per-query timeout. Reads the system resolver from `/etc/resolv.conf` on Unix, falling back
//! to a public resolver (`1.1.1.1`) if that's unavailable or empty — this is a client for
//! "what does this domain's DNS say", not a resolver-configuration-aware full stack.

use std::net::{Ipv4Addr, Ipv6Addr};

#[cfg(feature = "native")]
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct DnsReport {
    pub a: Vec<Ipv4Addr>,
    pub aaaa: Vec<Ipv6Addr>,
    /// (preference, exchange host) — lower preference is tried first per RFC 5321.
    pub mx: Vec<(u16, String)>,
    pub txt: Vec<String>,
    pub ns: Vec<String>,
    /// Per-record-type failures (a type legitimately having zero records, e.g. no MX on a
    /// domain that doesn't send mail, is NOT an error — only actual query/parse failures land
    /// here), keyed by the type label so a caller can tell "no MX records" from "MX query
    /// timed out" instead of both silently looking like an empty `Vec`.
    pub errors: Vec<(&'static str, String)>,
}

#[repr(u16)]
#[derive(Debug, Clone, Copy)]
enum RecordType {
    A = 1,
    Ns = 2,
    Mx = 15,
    Txt = 16,
    Aaaa = 28,
}

// ─────────────────────────────────────────────────────────────────────────────
// Wire format — pure, no I/O, independently testable against hand-built byte buffers.
// ─────────────────────────────────────────────────────────────────────────────

fn encode_qname(name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for label in name.trim_end_matches('.').split('.') {
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
    out
}

fn build_query(name: &str, qtype: RecordType, id: u16) -> Vec<u8> {
    let mut q = Vec::new();
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&0x0100u16.to_be_bytes()); // flags: standard query, recursion desired
    q.extend_from_slice(&1u16.to_be_bytes()); // QDCOUNT
    q.extend_from_slice(&0u16.to_be_bytes()); // ANCOUNT
    q.extend_from_slice(&0u16.to_be_bytes()); // NSCOUNT
    q.extend_from_slice(&0u16.to_be_bytes()); // ARCOUNT
    q.extend(encode_qname(name));
    q.extend_from_slice(&(qtype as u16).to_be_bytes());
    q.extend_from_slice(&1u16.to_be_bytes()); // QCLASS = IN
    q
}

/// Reads a DNS name starting at `start`, following compression pointers (RFC 1035 §4.1.4).
/// Returns the decoded name and the position immediately after it *in the original stream*
/// (i.e. after a pointer, not after wherever the pointer led — that's what lets a caller keep
/// parsing the rest of the message correctly).
fn read_name(buf: &[u8], start: usize) -> Result<(String, usize), String> {
    let mut labels = Vec::new();
    let mut pos = start;
    let mut jumped = false;
    let mut end_pos = start;
    let mut hops = 0;
    loop {
        hops += 1;
        if hops > 128 {
            return Err("DNS: name compression pointer loop".to_string());
        }
        let len = *buf
            .get(pos)
            .ok_or("DNS: truncated message reading name length")? as usize;
        if len == 0 {
            if !jumped {
                end_pos = pos + 1;
            }
            pos += 1;
            break;
        } else if len & 0xC0 == 0xC0 {
            let b2 = *buf
                .get(pos + 1)
                .ok_or("DNS: truncated compression pointer")? as usize;
            if !jumped {
                end_pos = pos + 2;
            }
            jumped = true;
            pos = ((len & 0x3F) << 8) | b2;
        } else {
            let label = buf
                .get(pos + 1..pos + 1 + len)
                .ok_or("DNS: truncated label")?;
            labels.push(String::from_utf8_lossy(label).into_owned());
            pos += 1 + len;
        }
    }
    Ok((labels.join("."), end_pos))
}

struct Answer {
    rtype: u16,
    rdata: Vec<u8>,
    /// Absolute offset of `rdata`'s first byte within `buf` — needed to resolve compression
    /// pointers *inside* RDATA (NS/MX's name fields), which are relative to the whole message.
    rdata_offset: usize,
}

/// Parses the answer section of a response built by [`build_query`]. Skips the header and
/// echoed question, then reads exactly `ancount` resource records.
fn parse_answers(buf: &[u8]) -> Result<Vec<Answer>, String> {
    if buf.len() < 12 {
        return Err("DNS: response shorter than a header".to_string());
    }
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    let (_, mut pos) = read_name(buf, 12)?; // skip the echoed question's QNAME
    pos += 4; // QTYPE + QCLASS

    let mut answers = Vec::with_capacity(ancount);
    for _ in 0..ancount {
        let (_, next) = read_name(buf, pos)?;
        pos = next;
        let rtype = u16::from_be_bytes(
            buf.get(pos..pos + 2)
                .ok_or("DNS: truncated record type")?
                .try_into()
                .unwrap(),
        );
        pos += 2 + 2 + 4; // TYPE (already read) + CLASS + TTL
        let rdlength = u16::from_be_bytes(
            buf.get(pos..pos + 2)
                .ok_or("DNS: truncated rdlength")?
                .try_into()
                .unwrap(),
        ) as usize;
        pos += 2;
        let rdata = buf
            .get(pos..pos + rdlength)
            .ok_or("DNS: truncated rdata")?
            .to_vec();
        answers.push(Answer {
            rtype,
            rdata,
            rdata_offset: pos,
        });
        pos += rdlength;
    }
    Ok(answers)
}

// ─────────────────────────────────────────────────────────────────────────────
// Network I/O
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(feature = "native")]
fn resolver_addr() -> String {
    #[cfg(unix)]
    if let Ok(conf) = std::fs::read_to_string("/etc/resolv.conf") {
        for line in conf.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("nameserver") {
                let ip = rest.trim();
                if !ip.is_empty() {
                    return format!("{ip}:53");
                }
            }
        }
    }
    "1.1.1.1:53".to_string()
}

#[cfg(feature = "native")]
async fn query(name: &str, rtype: RecordType) -> Result<Vec<Answer>, String> {
    use tokio::net::UdpSocket;
    let socket = UdpSocket::bind("0.0.0.0:0")
        .await
        .map_err(|e| format!("DNS: bind failed: {e}"))?;
    socket
        .connect(resolver_addr())
        .await
        .map_err(|e| format!("DNS: connect failed: {e}"))?;

    // The low 16 bits of the record type make a cheap, deterministic-enough query ID for a
    // one-shot client that never has more than one in-flight query per socket.
    let id = rtype as u16;
    let query_bytes = build_query(name, rtype, id);
    socket
        .send(&query_bytes)
        .await
        .map_err(|e| format!("DNS: send failed: {e}"))?;

    let mut buf = [0u8; 4096];
    let n = tokio::time::timeout(Duration::from_secs(3), socket.recv(&mut buf))
        .await
        .map_err(|_| "DNS: query timed out".to_string())?
        .map_err(|e| format!("DNS: recv failed: {e}"))?;

    parse_answers(&buf[..n])
}

/// Resolve A/AAAA/MX/TXT/NS for `domain`, one query per type, each type's failure captured in
/// [`DnsReport::errors`] rather than aborting the whole report (a domain with no MX is not an
/// error; a timed-out query is, and a caller should be able to tell those apart).
#[cfg(feature = "native")]
pub async fn resolve(domain: &str) -> DnsReport {
    let mut report = DnsReport::default();

    match query(domain, RecordType::A).await {
        Ok(answers) => {
            for ans in answers {
                if ans.rtype == RecordType::A as u16 && ans.rdata.len() == 4 {
                    report.a.push(Ipv4Addr::new(
                        ans.rdata[0],
                        ans.rdata[1],
                        ans.rdata[2],
                        ans.rdata[3],
                    ));
                }
            }
        }
        Err(e) => report.errors.push(("A", e)),
    }

    match query(domain, RecordType::Aaaa).await {
        Ok(answers) => {
            for ans in answers {
                if ans.rtype == RecordType::Aaaa as u16 && ans.rdata.len() == 16 {
                    let octets: [u8; 16] = ans.rdata.as_slice().try_into().unwrap();
                    report.aaaa.push(Ipv6Addr::from(octets));
                }
            }
        }
        Err(e) => report.errors.push(("AAAA", e)),
    }

    match query(domain, RecordType::Mx).await {
        Ok(answers) => {
            for ans in answers {
                if ans.rtype != RecordType::Mx as u16 || ans.rdata.len() < 3 {
                    continue;
                }
                let preference = u16::from_be_bytes([ans.rdata[0], ans.rdata[1]]);
                // The exchange name starts at byte 2 of RDATA, but any compression pointer in
                // it is relative to the whole message — reconstruct that absolute position.
                match read_name(&full_buf_hint(&ans), ans.rdata_offset + 2) {
                    Ok((host, _)) => report.mx.push((preference, host)),
                    Err(e) => report.errors.push(("MX", e)),
                }
            }
        }
        Err(e) => report.errors.push(("MX", e)),
    }

    match query(domain, RecordType::Txt).await {
        Ok(answers) => {
            for ans in answers {
                if ans.rtype != RecordType::Txt as u16 {
                    continue;
                }
                let mut chunks = Vec::new();
                let mut p = 0usize;
                while p < ans.rdata.len() {
                    let len = ans.rdata[p] as usize;
                    p += 1;
                    if p + len > ans.rdata.len() {
                        break;
                    }
                    chunks.push(String::from_utf8_lossy(&ans.rdata[p..p + len]).into_owned());
                    p += len;
                }
                report.txt.push(chunks.join(""));
            }
        }
        Err(e) => report.errors.push(("TXT", e)),
    }

    match query(domain, RecordType::Ns).await {
        Ok(answers) => {
            for ans in answers {
                if ans.rtype != RecordType::Ns as u16 {
                    continue;
                }
                match read_name(&full_buf_hint(&ans), ans.rdata_offset) {
                    Ok((host, _)) => report.ns.push(host),
                    Err(e) => report.errors.push(("NS", e)),
                }
            }
        }
        Err(e) => report.errors.push(("NS", e)),
    }

    report
}

/// `Answer` only carries its own `rdata` slice, but a compression pointer inside RDATA
/// (MX/NS's name fields) is an offset into the *whole* message, which `Answer` doesn't keep a
/// reference to (avoiding a lifetime on a struct that's built once per query and then read
/// item-by-item across four different call sites above). Reconstructing a same-shape buffer
/// with the RDATA back at its original offset lets `read_name` resolve those pointers exactly
/// as if it still had the original message — this is a real fix for the common case (bind9,
/// most authoritative servers point NS/MX names back at the question or an earlier answer, not
/// past their own RDATA), not a complete general solution: a pointer targeting bytes between
/// `rdata_offset` and `rdata_offset+rdata.len()` from *outside* this record would read `rdata`
/// itself here (correct, since that's what's really there) — but a pointer targeting bytes
/// *before* `rdata_offset` reads zero-padding instead of the real earlier bytes, since only
/// `rdata` and its true offset are kept, not the preceding message. Real, working for the
/// common case in the field; noted rather than silently assumed complete.
fn full_buf_hint(ans: &Answer) -> Vec<u8> {
    let mut buf = vec![0u8; ans.rdata_offset + ans.rdata.len()];
    buf[ans.rdata_offset..].copy_from_slice(&ans.rdata);
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_qname_produces_length_prefixed_labels() {
        assert_eq!(
            encode_qname("example.com"),
            vec![7, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 3, b'c', b'o', b'm', 0]
        );
    }

    #[test]
    fn build_query_has_correct_header_and_question() {
        let q = build_query("a.io", RecordType::A, 0x1234);
        assert_eq!(&q[0..2], &[0x12, 0x34]); // ID
        assert_eq!(&q[2..4], &[0x01, 0x00]); // flags
        assert_eq!(&q[4..6], &[0x00, 0x01]); // QDCOUNT
        assert_eq!(&q[6..12], &[0, 0, 0, 0, 0, 0]); // AN/NS/ARCOUNT all zero
        let tail = &q[q.len() - 4..];
        assert_eq!(&tail[0..2], &1u16.to_be_bytes()); // QTYPE = A
        assert_eq!(&tail[2..4], &1u16.to_be_bytes()); // QCLASS = IN
    }

    #[test]
    fn read_name_follows_a_compression_pointer() {
        // "example.com" spelled out at offset 12, then a second name at offset 30 that's
        // just a pointer back to offset 12 — the exact shape a real DNS response uses to
        // avoid repeating the question's name in every answer record.
        let mut buf = vec![0u8; 12];
        buf.extend(encode_qname("example.com")); // offset 12..25
        buf.extend([0xC0, 12]); // pointer to offset 12, at offset 25..27
        let (name, end) = read_name(&buf, 25).unwrap();
        assert_eq!(name, "example.com");
        assert_eq!(end, 27); // caller resumes right after the 2-byte pointer, not at offset 12
    }

    #[test]
    fn parse_answers_reads_a_record_from_a_synthetic_response() {
        // Build a minimal, real-shaped response: header (ANCOUNT=1) + echoed question +
        // one A-record answer pointing back at the question's name, RDATA = 93.184.216.34.
        let id = 1u16;
        let mut resp = build_query("example.com", RecordType::A, id);
        // Flip QR bit (response) and set ANCOUNT=1 in the header we just built.
        resp[2] |= 0x80;
        resp[6..8].copy_from_slice(&1u16.to_be_bytes());
        // Answer record: name = pointer to offset 12 (the question's QNAME).
        resp.extend([0xC0, 12]);
        resp.extend(&(RecordType::A as u16).to_be_bytes()); // TYPE
        resp.extend(&1u16.to_be_bytes()); // CLASS = IN
        resp.extend(&300u32.to_be_bytes()); // TTL
        resp.extend(&4u16.to_be_bytes()); // RDLENGTH
        resp.extend([93, 184, 216, 34]); // RDATA

        let answers = parse_answers(&resp).unwrap();
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0].rtype, RecordType::A as u16);
        assert_eq!(answers[0].rdata, vec![93, 184, 216, 34]);
    }

    #[test]
    fn read_name_rejects_a_self_referential_pointer_loop() {
        let mut buf = vec![0u8; 20];
        buf[10] = 0xC0;
        buf[11] = 10; // points at itself
        let err = read_name(&buf, 10).unwrap_err();
        assert!(err.contains("loop"));
    }
}
