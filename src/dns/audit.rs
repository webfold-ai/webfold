//! Per-domain DNS audit for bulk reports: the apex records from [`super::resolve`] plus the two
//! mail-policy records that an email-domain review needs. SPF is a `v=spf1` TXT at the apex.
//! DMARC is a `v=DMARC1` TXT at `_dmarc.<domain>`.
//!
//! Missing and failed stay distinct everywhere. "No DMARC record" is [`DmarcStatus::Missing`],
//! and a DMARC query that timed out or returned SERVFAIL is [`DmarcStatus::Unavailable`]. Without
//! that split a bulk report turns resolver trouble into remediation items.

#[cfg(feature = "native")]
use std::time::{SystemTime, UNIX_EPOCH};

use super::DnsReport;

/// SPF state at the domain apex, per RFC 7208 §4.5 (one `v=spf1` record is the only valid shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpfStatus {
    /// The apex TXT lookup succeeded and holds no `v=spf1` record.
    Missing,
    Found(String),
    /// More than one SPF record. RFC 7208 makes this a permanent error.
    Multiple(usize),
    /// The apex TXT lookup failed, so whether a record exists is unknown.
    Unavailable(String),
}

/// DMARC state at `_dmarc.<domain>`, per RFC 7489.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DmarcStatus {
    /// The query succeeded and holds no `v=DMARC1` record (including NXDOMAIN).
    Missing,
    Found(DmarcRecord),
    /// Present but unusable: several DMARC records, or no valid `p=` tag.
    Invalid(String),
    /// The lookup itself failed.
    Unavailable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DmarcRecord {
    pub record: String,
    /// `p=`, lower-cased: `none`, `quarantine` or `reject`.
    pub policy: String,
    /// `sp=`, lower-cased, when present.
    pub subdomain_policy: Option<String>,
    /// `rua=`, as published.
    pub rua: Option<String>,
}

#[derive(Debug, Clone)]
pub struct DomainAudit {
    pub domain: String,
    /// Unix seconds when the audit ran.
    pub checked_unix: u64,
    pub dns: DnsReport,
    pub spf: SpfStatus,
    pub dmarc: DmarcStatus,
}

impl DomainAudit {
    /// Query failures only. This covers the apex record types in [`DnsReport::errors`] and a
    /// failed DMARC lookup. SPF is not repeated because it is read from the apex TXT set, whose
    /// failure is already listed there.
    pub fn lookup_errors(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .dns
            .errors
            .iter()
            .map(|(rtype, err)| format!("{rtype}: {err}"))
            .collect();
        if let DmarcStatus::Unavailable(err) = &self.dmarc {
            out.push(format!("DMARC: {err}"));
        }
        out
    }

    /// Findings about records that exist but are wrong. These are not lookup failures.
    pub fn notes(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let SpfStatus::Multiple(count) = self.spf {
            out.push(format!("SPF: {count} records; RFC 7208 allows one"));
        }
        if let DmarcStatus::Invalid(reason) = &self.dmarc {
            out.push(format!("DMARC: {reason}"));
        }
        out
    }
}

/// One input line and its outcome. `Err` holds why the input was rejected before any query ran.
#[derive(Debug, Clone)]
pub struct BulkRow {
    pub input: String,
    pub result: Result<DomainAudit, String>,
}

/// Normalises one user-supplied domain. Accepts `Example.COM.`, `https://example.com/path` and
/// `example.com:443`, and returns the bare lower-case name. Rejects IP literals, IDN (use
/// punycode), labels outside LDH syntax, and anything that is not a dotted name.
pub fn normalize_domain(input: &str) -> Result<String, String> {
    let mut s = input.trim().to_ascii_lowercase();
    if let Some((_, rest)) = s.split_once("://") {
        s = rest.to_string();
    }
    if let Some((host, _)) = s.split_once('/') {
        s = host.to_string();
    }
    if let Some((host, _)) = s.split_once(':') {
        s = host.to_string();
    }
    let s = s.trim_end_matches('.');
    if s.is_empty() {
        return Err("empty domain".to_string());
    }
    if s.len() > 253 {
        return Err("domain is longer than 253 characters".to_string());
    }
    let labels: Vec<&str> = s.split('.').collect();
    if labels.len() < 2 {
        return Err("expected a domain name with at least one dot".to_string());
    }
    for label in &labels {
        if label.is_empty() || label.len() > 63 {
            return Err(format!("label {label:?} must be 1-63 characters"));
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(format!("label {label:?} starts or ends with '-'"));
        }
        if !label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(format!(
                "label {label:?} has characters outside a-z, 0-9 and '-' (use punycode for IDN)"
            ));
        }
    }
    // A final label with no letters makes this an IPv4 literal, not a domain.
    if !labels
        .last()
        .is_some_and(|tld| tld.bytes().any(|b| b.is_ascii_alphabetic()))
    {
        return Err("looks like an IP address, not a domain".to_string());
    }
    Ok(s.to_string())
}

/// Domain inputs from a list: one per line, or CSV/TSV with the domain in the first column.
/// Blank lines, `#` comments and a `domain` header row are skipped.
pub fn domain_inputs(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let first = line
                .split([',', '\t'])
                .next()?
                .trim()
                .trim_matches('"')
                .trim();
            (!first.is_empty() && !first.eq_ignore_ascii_case("domain")).then(|| first.to_string())
        })
        .collect()
}

/// SPF classification from the apex TXT strings. A record counts as SPF when it starts with
/// `v=spf1` followed by a space or the end, so `v=spf10` does not match.
pub fn classify_spf(txt: &[String]) -> SpfStatus {
    let records: Vec<&String> = txt.iter().filter(|t| is_spf(t)).collect();
    match records.as_slice() {
        [] => SpfStatus::Missing,
        [only] => SpfStatus::Found((*only).clone()),
        many => SpfStatus::Multiple(many.len()),
    }
}

fn is_spf(txt: &str) -> bool {
    let b = txt.trim_start().as_bytes();
    b.len() >= 6 && b[..6].eq_ignore_ascii_case(b"v=spf1") && (b.len() == 6 || b[6] == b' ')
}

/// DMARC classification from the TXT strings at `_dmarc.<domain>`. Only records that begin with
/// `v=DMARC1` count. More than one of them is invalid (RFC 7489 §6.6.3).
pub fn classify_dmarc(txt: &[String]) -> DmarcStatus {
    let records: Vec<&String> = txt.iter().filter(|t| is_dmarc(t)).collect();
    match records.as_slice() {
        [] => DmarcStatus::Missing,
        [only] => match parse_dmarc(only) {
            Ok(record) => DmarcStatus::Found(record),
            Err(reason) => DmarcStatus::Invalid(reason),
        },
        many => DmarcStatus::Invalid(format!(
            "{} DMARC records; RFC 7489 says to ignore all of them",
            many.len()
        )),
    }
}

fn is_dmarc(txt: &str) -> bool {
    let b = txt.trim_start().as_bytes();
    b.len() >= 8
        && b[..8].eq_ignore_ascii_case(b"v=DMARC1")
        && (b.len() == 8 || b[8] == b';' || b[8] == b' ')
}

/// Parses one DMARC record. The version tag must come first. `p=` is required and must hold a
/// known policy. `sp=` is optional and follows the same value rules. Unknown and malformed tags
/// are skipped, as RFC 7489 §6.3 allows.
pub fn parse_dmarc(record: &str) -> Result<DmarcRecord, String> {
    let mut tags = record.split(';').map(str::trim).filter(|t| !t.is_empty());
    let version = tags.next().ok_or("empty DMARC record")?;
    if !version.eq_ignore_ascii_case("v=DMARC1") {
        return Err("first tag is not v=DMARC1".to_string());
    }
    let (mut policy, mut subdomain_policy, mut rua) = (None, None, None);
    for tag in tags {
        let Some((key, value)) = tag.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "p" => policy = Some(value.to_ascii_lowercase()),
            "sp" => subdomain_policy = Some(value.to_ascii_lowercase()),
            "rua" => rua = Some(value.to_string()),
            _ => {}
        }
    }
    let policy = policy.ok_or("no p= tag")?;
    check_policy("p", &policy)?;
    if let Some(sp) = &subdomain_policy {
        check_policy("sp", sp)?;
    }
    Ok(DmarcRecord {
        record: record.to_string(),
        policy,
        subdomain_policy,
        rua,
    })
}

fn check_policy(tag: &str, value: &str) -> Result<(), String> {
    match value {
        "none" | "quarantine" | "reject" => Ok(()),
        other => Err(format!("{tag}= has unknown value {other:?}")),
    }
}

#[cfg(feature = "native")]
fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Audits one already-normalised domain against an explicit resolver.
#[cfg(feature = "native")]
pub async fn audit_at(server: std::net::SocketAddr, domain: &str) -> DomainAudit {
    let dns = super::resolve_at(server, domain).await;
    // SPF is read from the apex TXT set. If that lookup failed, the set is incomplete, so
    // "no SPF record" would be a guess.
    let spf = match dns.errors.iter().find(|(rtype, _)| *rtype == "TXT") {
        Some((_, err)) => SpfStatus::Unavailable(err.clone()),
        None => classify_spf(&dns.txt),
    };
    let dmarc = match super::txt_at(server, &format!("_dmarc.{domain}")).await {
        Ok(txt) => classify_dmarc(&txt),
        Err(err) => DmarcStatus::Unavailable(err),
    };
    DomainAudit {
        domain: domain.to_string(),
        checked_unix: now_unix(),
        dns,
        spf,
        dmarc,
    }
}

/// [`audit_at`] against the system resolver.
#[cfg(feature = "native")]
pub async fn audit(domain: &str) -> DomainAudit {
    audit_at(super::system_resolver(), domain).await
}

/// Normalises and audits every input, with at most `concurrency` domains in flight. Output keeps
/// input order, and an input that fails normalisation is reported without any query.
#[cfg(feature = "native")]
pub async fn audit_many(
    server: std::net::SocketAddr,
    inputs: Vec<String>,
    concurrency: usize,
) -> Vec<BulkRow> {
    use futures_util::{stream, StreamExt};
    stream::iter(inputs)
        .map(|input| async move {
            let result = match normalize_domain(&input) {
                Ok(domain) => Ok(audit_at(server, &domain).await),
                Err(reason) => Err(reason),
            };
            BulkRow { input, result }
        })
        .buffered(concurrency.clamp(1, 64))
        .collect()
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_domain_accepts_names_urls_and_ports() {
        assert_eq!(normalize_domain("Example.COM.").unwrap(), "example.com");
        assert_eq!(
            normalize_domain("https://Example.com/path?q=1").unwrap(),
            "example.com"
        );
        assert_eq!(normalize_domain("example.com:443").unwrap(), "example.com");
        assert_eq!(
            normalize_domain("  mail.a-b.example.org  ").unwrap(),
            "mail.a-b.example.org"
        );
    }

    #[test]
    fn normalize_domain_rejects_ip_literals_idn_and_malformed_names() {
        for bad in [
            "",
            "localhost",
            "1.2.3.4",
            "münchen.de",
            "bad_label.com",
            "-x.com",
            "x-.com",
            "a..b.com",
            "*.example.com",
        ] {
            assert!(normalize_domain(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn domain_inputs_skips_comments_blanks_and_header_and_reads_csv_first_column() {
        let text = "# client list\ndomain,client\n\nexample.com, Acme\n  \"example.org\" ,x\nbeta.net\t1\n";
        assert_eq!(
            domain_inputs(text),
            vec!["example.com", "example.org", "beta.net"]
        );
    }

    #[test]
    fn classify_spf_distinguishes_missing_single_and_multiple() {
        assert_eq!(classify_spf(&[]), SpfStatus::Missing);
        assert_eq!(
            classify_spf(&["google-site-verification=x".to_string()]),
            SpfStatus::Missing
        );
        assert_eq!(
            classify_spf(&["v=spf10 nonsense".to_string()]),
            SpfStatus::Missing,
            "v=spf10 is not an SPF record"
        );
        assert_eq!(
            classify_spf(&["V=SPF1 -all".to_string()]),
            SpfStatus::Found("V=SPF1 -all".to_string())
        );
        assert_eq!(
            classify_spf(&["v=spf1 -all".to_string(), "v=spf1 +all".to_string()]),
            SpfStatus::Multiple(2)
        );
    }

    #[test]
    fn parse_dmarc_reads_policy_subdomain_policy_and_rua() {
        let rec =
            parse_dmarc("v=DMARC1; p=Reject; sp=quarantine; rua=mailto:d@example.com").unwrap();
        assert_eq!(rec.policy, "reject");
        assert_eq!(rec.subdomain_policy.as_deref(), Some("quarantine"));
        assert_eq!(rec.rua.as_deref(), Some("mailto:d@example.com"));
    }

    #[test]
    fn parse_dmarc_rejects_missing_or_unknown_policy_and_wrong_version() {
        assert!(parse_dmarc("v=DMARC1; rua=mailto:x@example.com").is_err());
        assert!(parse_dmarc("v=DMARC1; p=bogus").is_err());
        assert!(parse_dmarc("v=DMARC1; p=none; sp=maybe").is_err());
        assert!(parse_dmarc("p=none; v=DMARC1").is_err());
    }

    #[test]
    fn classify_dmarc_flags_multiple_records_and_ignores_unrelated_txt() {
        assert_eq!(
            classify_dmarc(&["spf stuff".to_string()]),
            DmarcStatus::Missing
        );
        let two = vec![
            "v=DMARC1; p=none".to_string(),
            "v=DMARC1; p=reject".to_string(),
        ];
        assert!(matches!(classify_dmarc(&two), DmarcStatus::Invalid(_)));
        let one_bad = vec!["v=DMARC1; p=bogus".to_string()];
        assert!(matches!(classify_dmarc(&one_bad), DmarcStatus::Invalid(_)));
    }

    // ── Live-shaped audits against a local UDP resolver ──────────────────────────────────────
    //
    // The fake resolver answers from a fixed zone over real UDP on 127.0.0.1, so these tests
    // run the actual query, wire-parse and classification path without network access.

    #[cfg(feature = "native")]
    #[derive(Clone)]
    enum Reply {
        Records(Vec<(u16, Vec<u8>)>),
        Rcode(u8),
    }

    #[cfg(feature = "native")]
    fn plain_name(name: &str) -> Vec<u8> {
        let mut out = Vec::new();
        for label in name.split('.') {
            out.push(label.len() as u8);
            out.extend_from_slice(label.as_bytes());
        }
        out.push(0);
        out
    }

    #[cfg(feature = "native")]
    fn txt_rdata(s: &str) -> Vec<u8> {
        let mut out = vec![s.len() as u8];
        out.extend_from_slice(s.as_bytes());
        out
    }

    /// Serves `zone` as `(qname, qtype) -> Reply`. A name that is in the zone with no entry for
    /// the asked type gets NODATA (NOERROR, no answers). A name not in the zone gets NXDOMAIN.
    #[cfg(feature = "native")]
    async fn spawn_resolver(zone: Vec<(&'static str, u16, Reply)>) -> std::net::SocketAddr {
        let sock = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let addr = sock.local_addr().unwrap();
        tokio::spawn(async move {
            let mut buf = [0u8; 512];
            loop {
                let Ok((n, peer)) = sock.recv_from(&mut buf).await else {
                    return;
                };
                let req = buf[..n].to_vec();
                // Decode the single question (no compression in queries).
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
                    Some(Reply::Rcode(code)) => (code, Vec::new()),
                    Some(Reply::Records(records)) => (0, records),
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

    #[cfg(feature = "native")]
    fn example_zone() -> Vec<(&'static str, u16, Reply)> {
        // MX rdata: preference 10, then the label "mail" followed by a pointer to offset 12,
        // which is the question's name (example.test). That is the common compressed form, and
        // it only decodes correctly against the whole message.
        let mx = [
            &10u16.to_be_bytes()[..],
            &[4, b'm', b'a', b'i', b'l', 0xC0, 12][..],
        ]
        .concat();
        vec![
            (
                "example.test",
                1,
                Reply::Records(vec![(1, vec![192, 0, 2, 1])]),
            ),
            (
                "example.test",
                28,
                Reply::Records(vec![(
                    28,
                    vec![0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
                )]),
            ),
            ("example.test", 15, Reply::Records(vec![(15, mx)])),
            (
                "example.test",
                16,
                Reply::Records(vec![
                    (16, txt_rdata("v=spf1 include:_spf.example.test -all")),
                    (16, txt_rdata("google-site-verification=abc")),
                ]),
            ),
            (
                "example.test",
                2,
                Reply::Records(vec![(2, plain_name("ns1.example.test"))]),
            ),
            (
                "_dmarc.example.test",
                16,
                Reply::Records(vec![(
                    16,
                    txt_rdata("v=DMARC1; p=reject; sp=quarantine; rua=mailto:dmarc@example.test"),
                )]),
            ),
            (
                "nodmarc.test",
                16,
                Reply::Records(vec![
                    (16, txt_rdata("v=spf1 -all")),
                    (16, txt_rdata("v=spf1 +all")),
                ]),
            ),
            ("broken.test", 16, Reply::Rcode(2)),
            ("_dmarc.broken-dmarc.test", 16, Reply::Rcode(2)),
            ("broken-dmarc.test", 16, Reply::Records(Vec::new())),
        ]
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn audit_reads_apex_records_spf_and_dmarc_through_the_resolver() {
        let server = spawn_resolver(example_zone()).await;
        let audit = audit_at(server, "example.test").await;

        assert_eq!(audit.dns.a, vec![std::net::Ipv4Addr::new(192, 0, 2, 1)]);
        assert_eq!(audit.dns.mx, vec![(10, "mail.example.test".to_string())]);
        assert_eq!(audit.dns.ns, vec!["ns1.example.test".to_string()]);
        assert!(matches!(&audit.spf, SpfStatus::Found(r) if r.starts_with("v=spf1 ")));
        match &audit.dmarc {
            DmarcStatus::Found(rec) => {
                assert_eq!(rec.policy, "reject");
                assert_eq!(rec.subdomain_policy.as_deref(), Some("quarantine"));
            }
            other => panic!("expected DMARC found, got {other:?}"),
        }
        assert!(audit.lookup_errors().is_empty());
        assert!(audit.notes().is_empty());
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn audit_keeps_missing_multiple_and_unavailable_apart() {
        let server = spawn_resolver(example_zone()).await;

        // Two SPF records: a finding, not a lookup error.
        let multi = audit_at(server, "nodmarc.test").await;
        assert_eq!(multi.spf, SpfStatus::Multiple(2));
        assert_eq!(
            multi.dmarc,
            DmarcStatus::Missing,
            "NXDOMAIN at _dmarc is missing, not an error"
        );
        assert!(multi.lookup_errors().is_empty());
        assert_eq!(multi.notes().len(), 1);

        // SERVFAIL on the apex TXT: SPF is unknown and the failure is a lookup error.
        let broken = audit_at(server, "broken.test").await;
        assert!(matches!(broken.spf, SpfStatus::Unavailable(_)));
        assert!(broken.lookup_errors().iter().any(|e| e.starts_with("TXT:")));

        // SERVFAIL at _dmarc: DMARC is unknown, not missing.
        let dmarc_down = audit_at(server, "broken-dmarc.test").await;
        assert!(matches!(dmarc_down.dmarc, DmarcStatus::Unavailable(_)));
        assert!(dmarc_down
            .lookup_errors()
            .iter()
            .any(|e| e.starts_with("DMARC:")));
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn audit_many_keeps_input_order_and_rejects_bad_input_without_querying() {
        let server = spawn_resolver(example_zone()).await;
        let rows = audit_many(
            server,
            vec![
                "example.test".to_string(),
                "not a domain".to_string(),
                "nodmarc.test".to_string(),
            ],
            2,
        )
        .await;

        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].input, "example.test");
        assert!(rows[0].result.is_ok());
        assert_eq!(rows[1].input, "not a domain");
        assert!(rows[1].result.is_err());
        assert_eq!(rows[2].result.as_ref().unwrap().domain, "nodmarc.test");
    }
}
