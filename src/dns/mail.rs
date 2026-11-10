//! Mail-authentication and transport-policy records beyond SPF and DMARC: SPF detail, DKIM
//! selectors, CAA, MTA-STS (DNS record and HTTPS policy) and TLS-RPT.
//!
//! The parsers are pure functions over record text. The lookups go through the same resolver
//! path as the rest of [`super`], so a failed query is reported as a failure and never as an
//! absent record.

#[cfg(feature = "native")]
use super::RecordType;

#[cfg(feature = "native")]
use std::net::SocketAddr;

/// Common DKIM selectors, checked when a domain does not name its own. DKIM selectors are not
/// discoverable from DNS, so "not found" means "not among these", never "no DKIM".
pub const DEFAULT_DKIM_SELECTORS: &[&str] = &[
    "default",
    "dkim",
    "google",
    "selector1",
    "selector2",
    "k1",
    "k2",
    "k3",
    "mail",
    "s1",
    "s2",
    "smtp",
    "mandrill",
    "mxvault",
    "zoho",
    "sendgrid",
    "amazonses",
    "pm",
    "fm1",
    "fm2",
    "fm3",
];

// ── SPF detail ──────────────────────────────────────────────────────────────

/// Facts about the apex SPF record that a reviewer acts on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpfDetail {
    /// Qualifier of the `all` mechanism: `+`, `-`, `~` or `?`. `None` when there is no `all`.
    pub all: Option<char>,
    /// Top-level terms that cause a DNS lookup: include, a, mx, ptr, exists and redirect.
    /// Nested includes are not expanded, so this is a floor, not a full RFC 7208 count.
    pub lookup_terms: usize,
    /// Findings about the record itself.
    pub issues: Vec<String>,
}

/// Analyses one `v=spf1` record. The caller has already selected the record.
pub fn analyse_spf(record: &str) -> SpfDetail {
    let mut all = None;
    let mut lookup_terms = 0;
    let mut has_redirect = false;
    let mut uses_ptr = false;

    for term in record.split_whitespace().skip(1) {
        let (qualifier, body) = match term.chars().next() {
            Some(q @ ('+' | '-' | '~' | '?')) => (q, &term[1..]),
            _ => ('+', term),
        };
        let body = body.to_ascii_lowercase();
        if body == "all" {
            all = Some(qualifier);
        } else if body.starts_with("include:") || body.starts_with("exists:") {
            lookup_terms += 1;
        } else if body.starts_with("redirect=") {
            lookup_terms += 1;
            has_redirect = true;
        } else if is_mechanism(&body, "a") || is_mechanism(&body, "mx") {
            lookup_terms += 1;
        } else if body == "ptr" || body.starts_with("ptr:") {
            lookup_terms += 1;
            uses_ptr = true;
        }
    }

    let mut issues = Vec::new();
    match all {
        None if !has_redirect => issues.push(
            "no 'all' mechanism or redirect; unlisted senders get a neutral result".to_string(),
        ),
        Some('+') => issues.push("'+all' permits any sender to pass".to_string()),
        Some('?') => issues.push("'?all' gives unlisted senders a neutral result".to_string()),
        _ => {}
    }
    if lookup_terms > 10 {
        issues.push(format!(
            "{lookup_terms} lookup terms at the top level; RFC 7208 allows 10 in total"
        ));
    }
    if uses_ptr {
        issues.push("'ptr' is deprecated (RFC 7208 §5.5)".to_string());
    }
    SpfDetail {
        all,
        lookup_terms,
        issues,
    }
}

// ── Tag-value helpers ───────────────────────────────────────────────────────

/// True when `body` is the SPF mechanism `name`, bare or with a `:` or `/` argument.
fn is_mechanism(body: &str, name: &str) -> bool {
    body == name
        || body
            .strip_prefix(name)
            .is_some_and(|rest| rest.starts_with(':') || rest.starts_with('/'))
}

/// The value of a `key=value` tag in a record, or `None` when the tag is absent. An empty value
/// is returned as `Some("")`, which matters for DKIM revocation.
pub fn tag_value<'a>(record: &'a str, key: &str) -> Option<&'a str> {
    record.split(';').map(str::trim).find_map(|tag| {
        let (k, v) = tag.split_once('=')?;
        k.trim().eq_ignore_ascii_case(key).then(|| v.trim())
    })
}

/// True when `record` starts with `version` followed by `;`, a space, or the end.
fn starts_with_version(record: &str, version: &str) -> bool {
    let trimmed = record.trim_start();
    let b = trimmed.as_bytes();
    let v = version.as_bytes();
    b.len() >= v.len()
        && b[..v.len()].eq_ignore_ascii_case(v)
        && (b.len() == v.len() || b[v.len()] == b';' || b[v.len()] == b' ')
}

// ── DKIM ────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DkimKey {
    pub selector: String,
    /// The `k=` tag, `rsa` when absent.
    pub key_type: String,
    /// True when the record is present but its `p=` tag is empty (RFC 6376 §3.6.1 revocation).
    pub revoked: bool,
}

/// Reads the DKIM key from the TXT strings at `<selector>._domainkey.<domain>`. A record counts
/// only when it carries a `p=` tag.
pub fn classify_dkim(selector: &str, txt: &[String]) -> Option<DkimKey> {
    txt.iter().find_map(|record| {
        let p = tag_value(record, "p")?;
        Some(DkimKey {
            selector: selector.to_string(),
            key_type: tag_value(record, "k")
                .filter(|k| !k.is_empty())
                .unwrap_or("rsa")
                .to_ascii_lowercase(),
            revoked: p.is_empty(),
        })
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DkimStatus {
    pub selectors_checked: usize,
    pub found: Vec<DkimKey>,
    /// One entry per selector whose lookup failed. These are not absences.
    pub errors: Vec<String>,
}

// ── TXT-backed policy records: MTA-STS and TLS-RPT ──────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxtStatus {
    Missing,
    Found(String),
    /// Present but unusable. The reason is the finding.
    Invalid(String),
    /// The lookup failed, so presence is unknown.
    Unavailable(String),
}

/// Classifies TXT strings for a record that begins with `version` and must carry `required`.
pub fn classify_tagged_txt(txt: &[String], version: &str, required: &str) -> TxtStatus {
    let records: Vec<&String> = txt
        .iter()
        .filter(|t| starts_with_version(t, version))
        .collect();
    match records.as_slice() {
        [] => TxtStatus::Missing,
        [only] => {
            if tag_value(only, required).is_some_and(|v| !v.is_empty()) {
                TxtStatus::Found((*only).clone())
            } else {
                TxtStatus::Invalid(format!("no {required}= tag"))
            }
        }
        many => TxtStatus::Invalid(format!(
            "{} records beginning {version}; RFC requires exactly one",
            many.len()
        )),
    }
}

/// MTA-STS DNS record: `v=STSv1; id=...` at `_mta-sts.<domain>` (RFC 8461 §3.1).
pub fn classify_mta_sts(txt: &[String]) -> TxtStatus {
    classify_tagged_txt(txt, "v=STSv1", "id")
}

/// TLS-RPT record: `v=TLSRPTv1; rua=...` at `_smtp._tls.<domain>` (RFC 8460 §3).
pub fn classify_tls_rpt(txt: &[String]) -> TxtStatus {
    classify_tagged_txt(txt, "v=TLSRPTv1", "rua")
}

/// An MTA-STS policy file (RFC 8461 §3.2), as served at `https://mta-sts.<domain>/.well-known/mta-sts.txt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MtaStsPolicy {
    /// `testing`, `enforce` or `none`.
    pub mode: String,
    pub mx: Vec<String>,
    pub max_age: Option<u64>,
}

pub fn parse_mta_sts_policy(text: &str) -> Result<MtaStsPolicy, String> {
    let mut version = None;
    let mut mode = None;
    let mut mx = Vec::new();
    let mut max_age = None;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let Some((key, value)) = line.split_once(':') else {
            return Err(format!("policy line {line:?} has no key"));
        };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "version" => version = Some(value.to_string()),
            "mode" => mode = Some(value.to_ascii_lowercase()),
            "mx" => mx.push(value.to_ascii_lowercase()),
            "max_age" => {
                max_age = Some(
                    value
                        .parse::<u64>()
                        .map_err(|_| format!("max_age {value:?} is not a number"))?,
                )
            }
            _ => {}
        }
    }
    if version.as_deref() != Some("STSv1") {
        return Err("policy version is not STSv1".to_string());
    }
    let mode = mode.ok_or("policy has no mode")?;
    if !matches!(mode.as_str(), "testing" | "enforce" | "none") {
        return Err(format!(
            "policy mode {mode:?} is not testing, enforce or none"
        ));
    }
    if mode != "none" && mx.is_empty() {
        return Err(format!("policy mode is {mode} but lists no mx hosts"));
    }
    Ok(MtaStsPolicy { mode, mx, max_age })
}

// ── CAA ─────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaaRecord {
    pub flags: u8,
    pub tag: String,
    pub value: String,
}

/// Decodes CAA RDATA (RFC 8659 §4): flags, tag length, tag, then the value to the end.
pub fn parse_caa_rdata(rdata: &[u8]) -> Result<CaaRecord, String> {
    let flags = *rdata.first().ok_or("CAA record is empty")?;
    let tag_len = *rdata.get(1).ok_or("CAA record has no tag length")? as usize;
    let tag = rdata
        .get(2..2 + tag_len)
        .ok_or("CAA tag runs past the record")?;
    let value = &rdata[2 + tag_len..];
    Ok(CaaRecord {
        flags,
        tag: String::from_utf8_lossy(tag).into_owned(),
        value: String::from_utf8_lossy(value).into_owned(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaaStatus {
    /// No CAA record at the domain or at any parent down to the second-level name.
    Missing,
    /// The records, and the name where they were found. Under RFC 8659 §3 that may be a parent.
    Found {
        at: String,
        records: Vec<CaaRecord>,
    },
    Unavailable(String),
}

/// The names RFC 8659 §3 says to query, nearest first: the domain, then each parent down to
/// two labels. A label that is a bare TLD is never queried.
pub fn caa_climb_names(domain: &str) -> Vec<String> {
    let labels: Vec<&str> = domain.split('.').collect();
    (0..labels.len().saturating_sub(1))
        .map(|skip| labels[skip..].join("."))
        .collect()
}

/// Looks up CAA with RFC 8659 tree climbing. A query error stops the climb and is reported,
/// since a failed name leaves the answer unknown.
#[cfg(feature = "native")]
pub async fn caa_lookup_at(server: SocketAddr, domain: &str) -> CaaStatus {
    for name in caa_climb_names(domain) {
        let reply = match super::query_at(server, &name, RecordType::Caa).await {
            Ok(reply) => reply,
            Err(e) => return CaaStatus::Unavailable(e),
        };
        let mut records = Vec::new();
        for ans in reply
            .answers
            .iter()
            .filter(|a| a.rtype == RecordType::Caa as u16)
        {
            match parse_caa_rdata(&ans.rdata) {
                Ok(record) => records.push(record),
                Err(e) => return CaaStatus::Unavailable(e),
            }
        }
        if !records.is_empty() {
            return CaaStatus::Found { at: name, records };
        }
    }
    CaaStatus::Missing
}

// ── Lookups ─────────────────────────────────────────────────────────────────

/// Checks each selector at `<selector>._domainkey.<domain>`. A failed lookup is recorded and the
/// remaining selectors are still checked.
#[cfg(feature = "native")]
pub async fn dkim_lookup_at(server: SocketAddr, domain: &str, selectors: &[String]) -> DkimStatus {
    let mut status = DkimStatus {
        selectors_checked: selectors.len(),
        ..DkimStatus::default()
    };
    for selector in selectors {
        match super::txt_at(server, &format!("{selector}._domainkey.{domain}")).await {
            Ok(txt) => {
                if let Some(key) = classify_dkim(selector, &txt) {
                    status.found.push(key);
                }
            }
            Err(e) => status.errors.push(format!("DKIM {selector}: {e}")),
        }
    }
    status
}

/// Fetches and parses the MTA-STS policy for `domain`. The fetch is verified TLS, and the
/// policy host is `mta-sts.<domain>`.
#[cfg(feature = "native")]
pub async fn fetch_mta_sts_policy(domain: &str) -> Result<MtaStsPolicy, String> {
    let (status, body) =
        super::tls::https_get(&format!("mta-sts.{domain}"), "/.well-known/mta-sts.txt").await?;
    if status != 200 {
        return Err(format!("policy fetch returned HTTP {status}"));
    }
    let text = String::from_utf8(body).map_err(|_| "policy is not valid UTF-8".to_string())?;
    parse_mta_sts_policy(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &str) -> String {
        v.to_string()
    }

    #[test]
    fn spf_detail_reads_all_qualifier_and_lookup_terms() {
        let d = analyse_spf(
            "v=spf1 include:_spf.example.test a mx:mail.example.test ip4:192.0.2.0/24 -all",
        );
        assert_eq!(d.all, Some('-'));
        assert_eq!(d.lookup_terms, 3);
        assert!(d.issues.is_empty(), "got {:?}", d.issues);
    }

    #[test]
    fn spf_detail_flags_plus_all_and_missing_all() {
        let open = analyse_spf("v=spf1 +all");
        assert!(open.issues.iter().any(|i| i.contains("'+all'")));
        let none = analyse_spf("v=spf1 ip4:192.0.2.1");
        assert_eq!(none.all, None);
        assert!(none.issues.iter().any(|i| i.contains("no 'all'")));
    }

    #[test]
    fn spf_detail_redirect_stands_in_for_all() {
        let d = analyse_spf("v=spf1 redirect=_spf.example.test");
        assert_eq!(d.all, None);
        assert!(d.issues.is_empty());
        assert_eq!(d.lookup_terms, 1);
    }

    #[test]
    fn spf_detail_flags_more_than_ten_lookup_terms() {
        let terms: String = (0..11)
            .map(|i| format!("include:h{i}.example.test "))
            .collect();
        let d = analyse_spf(&format!("v=spf1 {terms}-all"));
        assert_eq!(d.lookup_terms, 11);
        assert!(d.issues.iter().any(|i| i.contains("11 lookup terms")));
    }

    #[test]
    fn dkim_reads_key_type_and_revocation() {
        let key = classify_dkim("google", &[s("v=DKIM1; k=ed25519; p=abc")]).unwrap();
        assert_eq!(key.key_type, "ed25519");
        assert!(!key.revoked);
        let revoked = classify_dkim("old", &[s("v=DKIM1; p=")]).unwrap();
        assert!(revoked.revoked);
        assert_eq!(revoked.key_type, "rsa");
    }

    #[test]
    fn dkim_ignores_txt_without_a_p_tag() {
        assert!(classify_dkim("x", &[s("v=spf1 -all")]).is_none());
    }

    #[test]
    fn mta_sts_dns_record_needs_an_id() {
        assert_eq!(classify_mta_sts(&[]), TxtStatus::Missing);
        assert!(matches!(
            classify_mta_sts(&[s("v=STSv1; id=20240101")]),
            TxtStatus::Found(_)
        ));
        assert!(matches!(
            classify_mta_sts(&[s("v=STSv1;")]),
            TxtStatus::Invalid(_)
        ));
        assert!(matches!(
            classify_mta_sts(&[s("v=STSv1; id=1"), s("v=STSv1; id=2")]),
            TxtStatus::Invalid(_)
        ));
    }

    #[test]
    fn tls_rpt_record_needs_rua() {
        assert!(matches!(
            classify_tls_rpt(&[s("v=TLSRPTv1; rua=mailto:tls@example.test")]),
            TxtStatus::Found(_)
        ));
        assert!(matches!(
            classify_tls_rpt(&[s("v=TLSRPTv1;")]),
            TxtStatus::Invalid(_)
        ));
        assert_eq!(classify_tls_rpt(&[s("v=spf1 -all")]), TxtStatus::Missing);
    }

    #[test]
    fn mta_sts_policy_parses_mode_and_mx_patterns() {
        let policy = parse_mta_sts_policy(
            "version: STSv1\r\nmode: enforce\r\nmx: mail.example.test\r\nmx: *.backup.example.test\r\nmax_age: 604800\r\n",
        )
        .unwrap();
        assert_eq!(policy.mode, "enforce");
        assert_eq!(
            policy.mx,
            vec!["mail.example.test", "*.backup.example.test"]
        );
        assert_eq!(policy.max_age, Some(604800));
    }

    #[test]
    fn mta_sts_policy_rejects_bad_version_mode_and_empty_mx() {
        assert!(parse_mta_sts_policy("version: STSv2\nmode: enforce\nmx: a.test\n").is_err());
        assert!(parse_mta_sts_policy("version: STSv1\nmode: maybe\nmx: a.test\n").is_err());
        assert!(parse_mta_sts_policy("version: STSv1\nmode: enforce\n").is_err());
        assert!(parse_mta_sts_policy("version: STSv1\nmode: none\n").is_ok());
    }

    #[test]
    fn caa_rdata_decodes_flags_tag_and_value() {
        let mut rdata = vec![0u8, 5];
        rdata.extend_from_slice(b"issue");
        rdata.extend_from_slice(b"letsencrypt.org");
        let record = parse_caa_rdata(&rdata).unwrap();
        assert_eq!(record.flags, 0);
        assert_eq!(record.tag, "issue");
        assert_eq!(record.value, "letsencrypt.org");
        assert!(parse_caa_rdata(&[0, 9, b'x']).is_err(), "tag past the end");
    }

    #[test]
    fn caa_climb_visits_domain_then_parents_but_never_the_bare_tld() {
        assert_eq!(
            caa_climb_names("a.b.example.test"),
            vec!["a.b.example.test", "b.example.test", "example.test"]
        );
        assert_eq!(caa_climb_names("example.test"), vec!["example.test"]);
    }
}
