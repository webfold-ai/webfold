//! A fake UDP resolver for tests. It serves a fixed zone over real UDP on 127.0.0.1, so the
//! query, wire-parse and classification path runs without network access.

#![allow(dead_code)]

use std::net::SocketAddr;

#[derive(Clone)]
pub enum ZoneReply {
    /// Answers as `(rtype, rdata)` records.
    Records(Vec<(u16, Vec<u8>)>),
    /// An RCODE with no answers. 2 is SERVFAIL, 3 is NXDOMAIN.
    Rcode(u8),
}

pub fn plain_name(name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for label in name.split('.') {
        out.push(label.len() as u8);
        out.extend_from_slice(label.as_bytes());
    }
    out.push(0);
    out
}

pub fn txt_rdata(s: &str) -> Vec<u8> {
    let mut out = vec![s.len() as u8];
    out.extend_from_slice(s.as_bytes());
    out
}

/// CAA RDATA for one `tag value` pair with flags 0.
pub fn caa_rdata(tag: &str, value: &str) -> Vec<u8> {
    let mut out = vec![0u8, tag.len() as u8];
    out.extend_from_slice(tag.as_bytes());
    out.extend_from_slice(value.as_bytes());
    out
}

/// Serves `zone` as `(qname, qtype) -> ZoneReply`. A name in the zone with no entry for the asked
/// type gets NODATA (NOERROR, no answers). A name not in the zone gets NXDOMAIN.
pub async fn spawn_resolver(zone: Vec<(&'static str, u16, ZoneReply)>) -> SocketAddr {
    let sock = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = sock.local_addr().unwrap();
    tokio::spawn(async move {
        let mut buf = [0u8; 512];
        loop {
            let Ok((n, peer)) = sock.recv_from(&mut buf).await else {
                return;
            };
            let req = buf[..n].to_vec();
            // Decode the single question. Queries are never compressed.
            let mut pos = 12;
            let mut labels = Vec::new();
            while req[pos] != 0 {
                let len = req[pos] as usize;
                labels.push(String::from_utf8_lossy(&req[pos + 1..pos + 1 + len]).into_owned());
                pos += 1 + len;
            }
            let qname = labels.join(".");
            let qtype = u16::from_be_bytes([req[pos + 1], req[pos + 2]]);
            let question = req[12..pos + 5].to_vec();

            let in_zone = zone.iter().any(|(name, _, _)| *name == qname);
            let (rcode, answers) = match zone
                .iter()
                .find(|(name, t, _)| *name == qname && *t == qtype)
                .map(|(_, _, reply)| reply.clone())
            {
                Some(ZoneReply::Rcode(code)) => (code, Vec::new()),
                Some(ZoneReply::Records(records)) => (0, records),
                None if in_zone => (0, Vec::new()),
                None => (3, Vec::new()),
            };

            let mut resp = Vec::new();
            resp.extend_from_slice(&req[0..2]);
            resp.extend_from_slice(&(0x8180u16 | rcode as u16).to_be_bytes());
            resp.extend_from_slice(&1u16.to_be_bytes());
            resp.extend_from_slice(&(answers.len() as u16).to_be_bytes());
            resp.extend_from_slice(&[0, 0, 0, 0]);
            resp.extend_from_slice(&question);
            for (rtype, rdata) in answers {
                resp.extend_from_slice(&[0xC0, 12]); // name = pointer to the question
                resp.extend_from_slice(&rtype.to_be_bytes());
                resp.extend_from_slice(&1u16.to_be_bytes());
                resp.extend_from_slice(&300u32.to_be_bytes());
                resp.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
                resp.extend_from_slice(&rdata);
            }
            let _ = sock.send_to(&resp, peer).await;
        }
    });
    addr
}

/// The zone the audit tests run against. It covers a healthy domain, a domain with several SPF
/// records, a SERVFAIL on the apex TXT, and a SERVFAIL on `_dmarc`.
pub fn example_zone() -> Vec<(&'static str, u16, ZoneReply)> {
    // MX rdata: preference 10, then the label "mail" followed by a pointer to offset 12, which is
    // the question's name (example.test). That is the common compressed form, and it only decodes
    // correctly against the whole message.
    let mx = [
        &10u16.to_be_bytes()[..],
        &[4, b'm', b'a', b'i', b'l', 0xC0, 12][..],
    ]
    .concat();
    let aaaa: Vec<u8> = vec![0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
    vec![
        (
            "example.test",
            1,
            ZoneReply::Records(vec![(1, vec![192, 0, 2, 1])]),
        ),
        ("example.test", 28, ZoneReply::Records(vec![(28, aaaa)])),
        ("example.test", 15, ZoneReply::Records(vec![(15, mx)])),
        (
            "example.test",
            16,
            ZoneReply::Records(vec![
                (16, txt_rdata("v=spf1 include:_spf.example.test -all")),
                (16, txt_rdata("google-site-verification=abc")),
            ]),
        ),
        (
            "example.test",
            2,
            ZoneReply::Records(vec![(2, plain_name("ns1.example.test"))]),
        ),
        (
            "example.test",
            257,
            ZoneReply::Records(vec![(257, caa_rdata("issue", "letsencrypt.org"))]),
        ),
        (
            "_dmarc.example.test",
            16,
            ZoneReply::Records(vec![(
                16,
                txt_rdata("v=DMARC1; p=reject; sp=quarantine; rua=mailto:dmarc@example.test"),
            )]),
        ),
        (
            "google._domainkey.example.test",
            16,
            ZoneReply::Records(vec![(16, txt_rdata("v=DKIM1; k=rsa; p=MIIBIjANBg"))]),
        ),
        (
            "old._domainkey.example.test",
            16,
            ZoneReply::Records(vec![(16, txt_rdata("v=DKIM1; p="))]),
        ),
        (
            "_mta-sts.example.test",
            16,
            ZoneReply::Records(vec![(16, txt_rdata("v=STSv1; id=20240101"))]),
        ),
        (
            "_smtp._tls.example.test",
            16,
            ZoneReply::Records(vec![(
                16,
                txt_rdata("v=TLSRPTv1; rua=mailto:tls@example.test"),
            )]),
        ),
        (
            "nodmarc.test",
            16,
            ZoneReply::Records(vec![
                (16, txt_rdata("v=spf1 -all")),
                (16, txt_rdata("v=spf1 +all")),
            ]),
        ),
        ("broken.test", 16, ZoneReply::Rcode(2)),
        ("_dmarc.broken-dmarc.test", 16, ZoneReply::Rcode(2)),
        ("broken-dmarc.test", 16, ZoneReply::Records(Vec::new())),
    ]
}
