//! Per-domain audit for bulk reports. It combines the apex records from [`super::resolve`] with
//! the mail-authentication and transport-policy checks: SPF, DMARC, DKIM, CAA, MTA-STS, TLS-RPT,
//! and SMTP STARTTLS on the primary MX hosts.
//!
//! Missing and failed stay distinct everywhere. "No DMARC record" is [`DmarcStatus::Missing`].
//! A DMARC query that timed out or returned SERVFAIL is [`DmarcStatus::Unavailable`]. Without
//! that split a bulk report turns resolver trouble into remediation items.

#[cfg(feature = "native")]
use std::net::SocketAddr;
#[cfg(feature = "native")]
use std::sync::Arc;
#[cfg(feature = "native")]
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(feature = "native")]
use super::mail::{analyse_spf, classify_mta_sts, classify_tls_rpt};
#[cfg(feature = "native")]
use super::mail::{caa_lookup_at, dkim_lookup_at, fetch_mta_sts_policy};
use super::mail::{
    CaaStatus, DkimStatus, MtaStsPolicy, SpfDetail, TxtStatus, DEFAULT_DKIM_SELECTORS,
};
#[cfg(feature = "native")]
use super::smtp::probe_mx_hosts;
use super::smtp::{SmtpOutcome, SmtpProbe};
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

/// Which optional probes run. The DNS lookups always run.
#[derive(Debug, Clone)]
pub struct AuditOptions {
    /// DKIM selectors to check. Defaults to [`DEFAULT_DKIM_SELECTORS`].
    pub dkim_selectors: Vec<String>,
    /// Connect to the primary MX hosts on port 25 and probe STARTTLS.
    pub smtp: bool,
    /// Fetch the MTA-STS policy over HTTPS when the DNS record is present.
    pub mta_sts_policy: bool,
    /// Look up registration data over RDAP. Off by default, because public RDAP services rate-limit
    /// by IP address (RDAP.org publishes 10 requests per 10 seconds), so a batch slows down.
    pub rdap: bool,
}

impl Default for AuditOptions {
    fn default() -> Self {
        Self {
            dkim_selectors: DEFAULT_DKIM_SELECTORS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            smtp: true,
            mta_sts_policy: true,
            rdap: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DomainAudit {
    pub domain: String,
    /// Unix seconds when the audit ran.
    pub checked_unix: u64,
    pub dns: DnsReport,
    pub spf: SpfStatus,
    /// Detail of the SPF record, when one was found.
    pub spf_detail: Option<SpfDetail>,
    pub dmarc: DmarcStatus,
    pub caa: CaaStatus,
    pub dkim: DkimStatus,
    /// The `_mta-sts` TXT record.
    pub mta_sts: TxtStatus,
    /// The fetched policy. `None` when there is no DNS record or the fetch was not requested.
    pub mta_sts_policy: Option<Result<MtaStsPolicy, String>>,
    pub tls_rpt: TxtStatus,
    /// STARTTLS probes of the primary MX hosts. `None` when probing was not requested.
    pub smtp: Option<Vec<SmtpProbe>>,
    /// Registration data from RDAP. `None` when RDAP was not requested.
    pub rdap: Option<Result<crate::whois::RdapDomain, String>>,
}

impl DomainAudit {
    /// Query failures only. Apex record types come from [`DnsReport::errors`]. The SPF failure is
    /// already listed there, since SPF is read from the apex TXT set. The rest are listed here.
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
        if let CaaStatus::Unavailable(err) = &self.caa {
            out.push(format!("CAA: {err}"));
        }
        out.extend(self.dkim.errors.iter().cloned());
        if let TxtStatus::Unavailable(err) = &self.mta_sts {
            out.push(format!("MTA-STS: {err}"));
        }
        if let TxtStatus::Unavailable(err) = &self.tls_rpt {
            out.push(format!("TLS-RPT: {err}"));
        }
        if let Some(Err(err)) = &self.rdap {
            out.push(format!("RDAP: {err}"));
        }
        out
    }

    /// Findings about records that exist but are wrong, or about the transport. These are not
    /// lookup failures. A host that cannot be reached on port 25 is not a finding, so it is left
    /// out here and shown in the SMTP column.
    pub fn notes(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let SpfStatus::Multiple(count) = self.spf {
            out.push(format!("SPF: {count} records; RFC 7208 allows one"));
        }
        if let Some(detail) = &self.spf_detail {
            out.extend(detail.issues.iter().map(|issue| format!("SPF: {issue}")));
        }
        if let DmarcStatus::Invalid(reason) = &self.dmarc {
            out.push(format!("DMARC: {reason}"));
        }
        if let TxtStatus::Invalid(reason) = &self.mta_sts {
            out.push(format!("MTA-STS: {reason}"));
        }
        if let Some(Err(reason)) = &self.mta_sts_policy {
            out.push(format!("MTA-STS policy: {reason}"));
        }
        if let TxtStatus::Invalid(reason) = &self.tls_rpt {
            out.push(format!("TLS-RPT: {reason}"));
        }
        for probe in self.smtp.iter().flatten() {
            match &probe.outcome {
                SmtpOutcome::NoStarttls => {
                    out.push(format!("SMTP {}: STARTTLS not offered", probe.host))
                }
                SmtpOutcome::TlsFailed(reason) => {
                    out.push(format!("SMTP {}: TLS did not verify: {reason}", probe.host))
                }
                SmtpOutcome::Protocol(reason) => {
                    out.push(format!("SMTP {}: protocol error: {reason}", probe.host))
                }
                SmtpOutcome::Verified | SmtpOutcome::Unreachable(_) => {}
            }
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
pub async fn audit_at(server: SocketAddr, domain: &str, opts: &AuditOptions) -> DomainAudit {
    let dns = super::resolve_at(server, domain).await;

    // SPF is read from the apex TXT set. If that lookup failed, the set is incomplete, so
    // "no SPF record" would be a guess.
    let spf = match dns.errors.iter().find(|(rtype, _)| *rtype == "TXT") {
        Some((_, err)) => SpfStatus::Unavailable(err.clone()),
        None => classify_spf(&dns.txt),
    };
    let spf_detail = match &spf {
        SpfStatus::Found(record) => Some(analyse_spf(record)),
        _ => None,
    };

    let dmarc = match super::txt_at(server, &format!("_dmarc.{domain}")).await {
        Ok(txt) => classify_dmarc(&txt),
        Err(err) => DmarcStatus::Unavailable(err),
    };

    let caa = caa_lookup_at(server, domain).await;
    let dkim = dkim_lookup_at(server, domain, &opts.dkim_selectors).await;

    let mta_sts = match super::txt_at(server, &format!("_mta-sts.{domain}")).await {
        Ok(txt) => classify_mta_sts(&txt),
        Err(err) => TxtStatus::Unavailable(err),
    };
    let mta_sts_policy = match (&mta_sts, opts.mta_sts_policy) {
        (TxtStatus::Found(_), true) => Some(fetch_mta_sts_policy(domain).await),
        _ => None,
    };

    let tls_rpt = match super::txt_at(server, &format!("_smtp._tls.{domain}")).await {
        Ok(txt) => classify_tls_rpt(&txt),
        Err(err) => TxtStatus::Unavailable(err),
    };

    let smtp = if opts.smtp {
        Some(probe_mx_hosts(&dns.mx, 2).await)
    } else {
        None
    };

    let rdap = if opts.rdap {
        Some(crate::whois::rdap_domain(domain).await)
    } else {
        None
    };

    DomainAudit {
        domain: domain.to_string(),
        checked_unix: now_unix(),
        dns,
        spf,
        spf_detail,
        dmarc,
        caa,
        dkim,
        mta_sts,
        mta_sts_policy,
        tls_rpt,
        smtp,
        rdap,
    }
}

/// [`audit_at`] against the system resolver.
#[cfg(feature = "native")]
pub async fn audit(domain: &str, opts: &AuditOptions) -> DomainAudit {
    audit_at(super::system_resolver(), domain, opts).await
}

/// Normalises and audits every input, with at most `concurrency` domains in flight. Output keeps
/// input order, and an input that fails normalisation is reported without any query.
#[cfg(feature = "native")]
pub async fn audit_many(
    server: SocketAddr,
    inputs: Vec<String>,
    concurrency: usize,
    opts: AuditOptions,
) -> Vec<BulkRow> {
    use futures_util::{stream, StreamExt};
    let opts = Arc::new(opts);
    stream::iter(inputs)
        .map(|input| {
            let opts = Arc::clone(&opts);
            async move {
                let result = match normalize_domain(&input) {
                    Ok(domain) => Ok(audit_at(server, &domain, &opts).await),
                    Err(reason) => Err(reason),
                };
                BulkRow { input, result }
            }
        })
        .buffered(concurrency.clamp(1, 64))
        .collect()
        .await
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::super::fake::{example_zone, spawn_resolver, ZoneReply};
    use super::*;

    /// Options for tests against the fake resolver. The HTTPS policy fetch and the port-25 probes
    /// would reach the real network, so both are off here.
    fn offline() -> AuditOptions {
        AuditOptions {
            dkim_selectors: vec![
                "google".to_string(),
                "old".to_string(),
                "missing".to_string(),
            ],
            smtp: false,
            mta_sts_policy: false,
            rdap: false,
        }
    }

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
        let text =
            "# client list\ndomain,client\n\nexample.com, Acme\n  \"example.org\" ,x\nbeta.net\t1\n";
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

    #[tokio::test]
    async fn audit_reads_every_dns_backed_check_through_the_resolver() {
        let server = spawn_resolver(example_zone()).await;
        let audit = audit_at(server, "example.test", &offline()).await;

        assert_eq!(audit.dns.a, vec![std::net::Ipv4Addr::new(192, 0, 2, 1)]);
        assert_eq!(
            audit.dns.aaaa.len(),
            1,
            "AAAA must decode to one 16-byte address"
        );
        assert_eq!(audit.dns.mx, vec![(10, "mail.example.test".to_string())]);
        assert_eq!(audit.dns.ns, vec!["ns1.example.test".to_string()]);

        assert!(matches!(&audit.spf, SpfStatus::Found(r) if r.starts_with("v=spf1 ")));
        let detail = audit
            .spf_detail
            .as_ref()
            .expect("SPF detail for a found record");
        assert_eq!(detail.all, Some('-'));
        assert!(detail.issues.is_empty());

        match &audit.dmarc {
            DmarcStatus::Found(rec) => {
                assert_eq!(rec.policy, "reject");
                assert_eq!(rec.subdomain_policy.as_deref(), Some("quarantine"));
            }
            other => panic!("expected DMARC found, got {other:?}"),
        }

        match &audit.caa {
            CaaStatus::Found { at, records } => {
                assert_eq!(at, "example.test");
                assert_eq!(records[0].tag, "issue");
                assert_eq!(records[0].value, "letsencrypt.org");
            }
            other => panic!("expected CAA found, got {other:?}"),
        }

        assert!(audit
            .dkim
            .found
            .iter()
            .any(|k| k.selector == "google" && !k.revoked));
        assert!(audit
            .dkim
            .found
            .iter()
            .any(|k| k.selector == "old" && k.revoked));
        assert_eq!(audit.dkim.selectors_checked, 3);

        assert!(matches!(audit.mta_sts, TxtStatus::Found(_)));
        assert!(audit.mta_sts_policy.is_none(), "policy fetch was disabled");
        assert!(matches!(audit.tls_rpt, TxtStatus::Found(_)));
        assert!(audit.smtp.is_none(), "SMTP probing was disabled");

        assert!(
            audit.lookup_errors().is_empty(),
            "got {:?}",
            audit.lookup_errors()
        );
        assert!(audit.notes().is_empty(), "got {:?}", audit.notes());
    }

    #[tokio::test]
    async fn caa_climbs_to_the_parent_when_the_name_has_no_record() {
        let server = spawn_resolver(example_zone()).await;
        match caa_lookup_at(server, "sub.example.test").await {
            CaaStatus::Found { at, .. } => assert_eq!(at, "example.test"),
            other => panic!("expected CAA inherited from the parent, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn audit_keeps_missing_multiple_and_unavailable_apart() {
        let server = spawn_resolver(example_zone()).await;

        // Two SPF records are a finding, not a lookup error.
        let multi = audit_at(server, "nodmarc.test", &offline()).await;
        assert_eq!(multi.spf, SpfStatus::Multiple(2));
        assert_eq!(
            multi.dmarc,
            DmarcStatus::Missing,
            "NXDOMAIN at _dmarc is missing, not an error"
        );
        assert!(multi.lookup_errors().is_empty());
        assert!(multi.notes().iter().any(|n| n.contains("2 records")));

        // SERVFAIL on the apex TXT: SPF is unknown and the failure is a lookup error.
        let broken = audit_at(server, "broken.test", &offline()).await;
        assert!(matches!(broken.spf, SpfStatus::Unavailable(_)));
        assert!(broken.lookup_errors().iter().any(|e| e.starts_with("TXT:")));

        // SERVFAIL at _dmarc: DMARC is unknown, not missing.
        let dmarc_down = audit_at(server, "broken-dmarc.test", &offline()).await;
        assert!(matches!(dmarc_down.dmarc, DmarcStatus::Unavailable(_)));
        assert!(dmarc_down
            .lookup_errors()
            .iter()
            .any(|e| e.starts_with("DMARC:")));
    }

    #[tokio::test]
    async fn a_failed_mta_sts_lookup_is_unavailable_not_missing() {
        let mut zone = example_zone();
        zone.push(("_mta-sts.flaky.test", 16, ZoneReply::Rcode(2)));
        let server = spawn_resolver(zone).await;
        let audit = audit_at(server, "flaky.test", &offline()).await;
        assert!(matches!(audit.mta_sts, TxtStatus::Unavailable(_)));
        assert!(audit
            .lookup_errors()
            .iter()
            .any(|e| e.starts_with("MTA-STS:")));
    }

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
            offline(),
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
