//! Record generators and the TXT splitter. These are pure: they validate inputs and build record
//! text, and they never query DNS. Every generated record is checked by the same parsers the audit
//! uses, so a generated record that the audit would reject is never emitted.

use std::net::{Ipv4Addr, Ipv6Addr};

use super::audit::normalize_domain;
use super::mail::analyse_spf;

/// A generated record and any advisory warnings about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generated {
    pub record: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct DmarcOptions {
    /// `none`, `quarantine` or `reject`.
    pub policy: String,
    pub subdomain_policy: Option<String>,
    /// Aggregate report addresses, each `mailto:` URI.
    pub rua: Vec<String>,
    /// Forensic report addresses, each `mailto:` URI.
    pub ruf: Vec<String>,
    /// Percentage of mail the policy applies to, 0-100. 100 is the default and is not emitted.
    pub pct: Option<u8>,
    /// DKIM alignment: `r` (relaxed) or `s` (strict). Relaxed is the default and is not emitted.
    pub adkim: Option<char>,
    pub aspf: Option<char>,
    /// Failure-reporting options, such as `0`, `1`, `d`, `s` or a colon-separated list.
    pub fo: Option<String>,
}

fn check_policy(tag: &str, value: &str) -> Result<(), String> {
    match value {
        "none" | "quarantine" | "reject" => Ok(()),
        other => Err(format!(
            "{tag}= must be none, quarantine or reject, not {other:?}"
        )),
    }
}

fn check_mailto(tag: &str, uri: &str) -> Result<(), String> {
    let rest = uri
        .strip_prefix("mailto:")
        .ok_or_else(|| format!("{tag} address {uri:?} must be a mailto: URI"))?;
    match rest.split_once('@') {
        Some((local, domain)) if !local.is_empty() && normalize_domain(domain).is_ok() => Ok(()),
        _ => Err(format!(
            "{tag} address {uri:?} is not a valid mailto: address"
        )),
    }
}

fn check_alignment(tag: &str, value: char) -> Result<(), String> {
    match value {
        'r' | 's' => Ok(()),
        other => Err(format!("{tag}= must be r or s, not {other:?}")),
    }
}

fn check_fo(value: &str) -> Result<(), String> {
    let ok = !value.is_empty()
        && value
            .split(':')
            .all(|opt| matches!(opt, "0" | "1" | "d" | "s"));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "fo= {value:?} must be 0, 1, d, s or a colon-separated list of them"
        ))
    }
}

/// Builds a DMARC record (RFC 7489 §6.3). Emits only tags that differ from their defaults, except
/// `p=`, which is always present.
pub fn dmarc_record(o: &DmarcOptions) -> Result<Generated, String> {
    check_policy("p", &o.policy)?;
    let mut tags = vec![format!("v=DMARC1"), format!("p={}", o.policy)];
    let mut warnings = Vec::new();

    if let Some(sp) = &o.subdomain_policy {
        check_policy("sp", sp)?;
        tags.push(format!("sp={sp}"));
    }
    if !o.rua.is_empty() {
        for uri in &o.rua {
            check_mailto("rua", uri)?;
        }
        tags.push(format!("rua={}", o.rua.join(",")));
    } else {
        warnings.push("no rua= address: aggregate reports will not be sent to you".to_string());
    }
    if !o.ruf.is_empty() {
        for uri in &o.ruf {
            check_mailto("ruf", uri)?;
        }
        tags.push(format!("ruf={}", o.ruf.join(",")));
    }
    if let Some(pct) = o.pct {
        if pct > 100 {
            return Err(format!("pct= must be 0-100, not {pct}"));
        }
        if pct < 100 {
            tags.push(format!("pct={pct}"));
        }
    }
    if let Some(adkim) = o.adkim {
        check_alignment("adkim", adkim)?;
        if adkim == 's' {
            tags.push("adkim=s".to_string());
        }
    }
    if let Some(aspf) = o.aspf {
        check_alignment("aspf", aspf)?;
        if aspf == 's' {
            tags.push("aspf=s".to_string());
        }
    }
    if let Some(fo) = &o.fo {
        check_fo(fo)?;
        tags.push(format!("fo={fo}"));
    }
    if o.policy == "none" {
        warnings.push(
            "p=none only monitors; move to quarantine or reject once reports look clean"
                .to_string(),
        );
    }
    Ok(Generated {
        record: tags.join("; "),
        warnings,
    })
}

#[derive(Debug, Clone, Default)]
pub struct SpfOptions {
    /// IPv4 addresses or CIDR ranges.
    pub ip4: Vec<String>,
    /// IPv6 addresses or CIDR ranges.
    pub ip6: Vec<String>,
    /// Domains whose SPF records authorise senders.
    pub include: Vec<String>,
    /// Authorise the domain's own A records.
    pub a: bool,
    /// Authorise the domain's MX hosts.
    pub mx: bool,
    /// `-all`, `~all`, `?all` or `+all`.
    pub all: String,
}

/// RFC 7208 §4.6.4 limits DNS-querying terms to 10.
const SPF_LOOKUP_LIMIT: usize = 10;

fn check_cidr(tag: &str, value: &str, max_prefix: u8, is_v6: bool) -> Result<(), String> {
    let (addr, prefix) = match value.split_once('/') {
        Some((a, p)) => (
            a,
            Some(
                p.parse::<u8>()
                    .map_err(|_| format!("{tag} {value:?} has a bad prefix length"))?,
            ),
        ),
        None => (value, None),
    };
    let parsed_ok = if is_v6 {
        addr.parse::<Ipv6Addr>().is_ok()
    } else {
        addr.parse::<Ipv4Addr>().is_ok()
    };
    if !parsed_ok {
        return Err(format!("{tag} {value:?} is not a valid address"));
    }
    if let Some(p) = prefix {
        if p > max_prefix {
            return Err(format!(
                "{tag} {value:?} prefix must be at most {max_prefix}"
            ));
        }
    }
    Ok(())
}

/// An `include:` target. Unlike a mail domain, it may contain underscore labels, as services
/// publish senders under names such as `_spf.provider.test`. Everything else must be LDH.
fn spf_target(domain: &str) -> Result<String, String> {
    let name = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    if name.is_empty() || name.len() > 253 || !name.contains('.') {
        return Err(format!("include target {domain:?} is not a domain name"));
    }
    for label in name.split('.') {
        let ok = !label.is_empty()
            && label.len() <= 63
            && label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !ok {
            return Err(format!(
                "include target {domain:?} has an invalid label {label:?}"
            ));
        }
    }
    Ok(name)
}

/// Builds an SPF record (RFC 7208). Rejects a record that would exceed the lookup limit, since
/// receivers return a permanent error for it.
pub fn spf_record(o: &SpfOptions) -> Result<Generated, String> {
    let all = match o.all.as_str() {
        "-all" | "~all" | "?all" | "+all" => o.all.clone(),
        other => {
            return Err(format!(
                "all must be -all, ~all, ?all or +all, not {other:?}"
            ))
        }
    };
    let lookups = o.include.len() + usize::from(o.a) + usize::from(o.mx);
    if lookups > SPF_LOOKUP_LIMIT {
        return Err(format!(
            "{lookups} lookup terms exceed the RFC 7208 limit of {SPF_LOOKUP_LIMIT}; flatten some includes"
        ));
    }

    let mut terms = vec!["v=spf1".to_string()];
    for ip in &o.ip4 {
        check_cidr("ip4", ip, 32, false)?;
        terms.push(format!("ip4:{ip}"));
    }
    for ip in &o.ip6 {
        check_cidr("ip6", ip, 128, true)?;
        terms.push(format!("ip6:{ip}"));
    }
    for domain in &o.include {
        let domain = spf_target(domain)?;
        terms.push(format!("include:{domain}"));
    }
    if o.a {
        terms.push("a".to_string());
    }
    if o.mx {
        terms.push("mx".to_string());
    }
    terms.push(all.clone());
    let record = terms.join(" ");

    let mut warnings = Vec::new();
    if all == "+all" {
        warnings.push("+all lets any server send as this domain; use -all or ~all".to_string());
    }
    // Round-trip through the audit's own parser, so the generator and the checker agree.
    let detail = analyse_spf(&record);
    for issue in detail.issues {
        if !warnings.contains(&issue) {
            warnings.push(issue);
        }
    }
    Ok(Generated { record, warnings })
}

/// Builds a BIMI record (BIMI draft §3). The logo must be an HTTPS URL to an SVG. The VMC is
/// optional, and when given it must also be HTTPS.
pub fn bimi_record(logo: &str, vmc: Option<&str>) -> Result<Generated, String> {
    let lower = logo.to_ascii_lowercase();
    if !lower.starts_with("https://") {
        return Err(format!("logo {logo:?} must be an https:// URL"));
    }
    if !lower.ends_with(".svg") {
        return Err(format!("logo {logo:?} must point to an .svg file"));
    }
    let vmc_value = match vmc {
        Some(url) if url.to_ascii_lowercase().starts_with("https://") => url.to_string(),
        Some(url) => return Err(format!("VMC {url:?} must be an https:// URL")),
        None => String::new(),
    };
    Ok(Generated {
        record: format!("v=BIMI1; l={logo}; a={vmc_value}"),
        warnings: vec![
            "publish this as a TXT record at default._bimi.<your-domain>".to_string(),
            "receivers only display BIMI on messages that pass DMARC with p=quarantine or p=reject"
                .to_string(),
        ],
    })
}

/// Splits TXT text into chunks of at most 255 bytes, the DNS character-string limit (RFC 1035
/// §3.3). Splits fall on character boundaries, so UTF-8 is never cut mid-codepoint.
pub fn split_txt(text: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if current.len() + ch.len_utf8() > 255 {
            chunks.push(std::mem::take(&mut current));
        }
        current.push(ch);
    }
    if !current.is_empty() || chunks.is_empty() {
        chunks.push(current);
    }
    chunks
}

/// Zone-file presentation of TXT chunks: `"chunk one" "chunk two"`. Quotes and backslashes in a
/// chunk are escaped.
pub fn zone_txt(chunks: &[String]) -> String {
    chunks
        .iter()
        .map(|c| format!("\"{}\"", c.replace('\\', "\\\\").replace('"', "\\\"")))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dmarc(policy: &str) -> DmarcOptions {
        DmarcOptions {
            policy: policy.to_string(),
            ..DmarcOptions::default()
        }
    }

    #[test]
    fn dmarc_emits_only_non_default_tags_and_round_trips_through_the_parser() {
        let mut o = dmarc("reject");
        o.subdomain_policy = Some("quarantine".to_string());
        o.rua = vec!["mailto:dmarc@example.test".to_string()];
        o.pct = Some(50);
        o.adkim = Some('s');
        let g = dmarc_record(&o).unwrap();
        assert_eq!(
            g.record,
            "v=DMARC1; p=reject; sp=quarantine; rua=mailto:dmarc@example.test; pct=50; adkim=s"
        );
        let parsed = crate::dns::audit::parse_dmarc(&g.record).unwrap();
        assert_eq!(parsed.policy, "reject");
        assert_eq!(parsed.subdomain_policy.as_deref(), Some("quarantine"));
    }

    #[test]
    fn dmarc_omits_pct_100_and_relaxed_alignment() {
        let mut o = dmarc("quarantine");
        o.pct = Some(100);
        o.adkim = Some('r');
        o.aspf = Some('r');
        o.rua = vec!["mailto:a@example.test".to_string()];
        assert_eq!(
            dmarc_record(&o).unwrap().record,
            "v=DMARC1; p=quarantine; rua=mailto:a@example.test"
        );
    }

    #[test]
    fn dmarc_rejects_bad_policy_pct_alignment_and_addresses() {
        assert!(dmarc_record(&dmarc("bogus")).is_err());
        let mut o = dmarc("none");
        o.pct = Some(101);
        assert!(dmarc_record(&o).is_err());
        let mut o = dmarc("none");
        o.adkim = Some('x');
        assert!(dmarc_record(&o).is_err());
        let mut o = dmarc("none");
        o.rua = vec!["dmarc@example.test".to_string()];
        assert!(dmarc_record(&o).is_err(), "rua must be a mailto: URI");
        let mut o = dmarc("none");
        o.fo = Some("0:x".to_string());
        assert!(dmarc_record(&o).is_err());
    }

    #[test]
    fn dmarc_warns_when_there_is_no_rua_or_policy_is_monitor_only() {
        let g = dmarc_record(&dmarc("none")).unwrap();
        assert!(g.warnings.iter().any(|w| w.contains("rua=")));
        assert!(g.warnings.iter().any(|w| w.contains("monitors")));
    }

    fn spf(all: &str) -> SpfOptions {
        SpfOptions {
            all: all.to_string(),
            ..SpfOptions::default()
        }
    }

    #[test]
    fn spf_builds_terms_in_order_and_validates_addresses() {
        let mut o = spf("-all");
        o.ip4 = vec!["192.0.2.0/24".to_string()];
        o.ip6 = vec!["2001:db8::/32".to_string()];
        o.include = vec!["_spf.Example.test.".to_string()];
        o.mx = true;
        let g = spf_record(&o).unwrap();
        assert_eq!(
            g.record,
            "v=spf1 ip4:192.0.2.0/24 ip6:2001:db8::/32 include:_spf.example.test mx -all"
        );
        assert!(g.warnings.is_empty(), "got {:?}", g.warnings);
    }

    #[test]
    fn spf_rejects_bad_all_addresses_prefixes_and_too_many_lookups() {
        assert!(spf_record(&spf("all")).is_err());
        let mut o = spf("-all");
        o.ip4 = vec!["192.0.2.999".to_string()];
        assert!(spf_record(&o).is_err());
        let mut o = spf("-all");
        o.ip4 = vec!["192.0.2.0/33".to_string()];
        assert!(spf_record(&o).is_err());
        let mut o = spf("-all");
        o.include = (0..11).map(|i| format!("h{i}.example.test")).collect();
        let err = spf_record(&o).unwrap_err();
        assert!(err.contains("exceed"), "got {err}");
    }

    #[test]
    fn spf_warns_on_plus_all() {
        let g = spf_record(&spf("+all")).unwrap();
        assert!(g.warnings.iter().any(|w| w.contains("any server")));
    }

    #[test]
    fn bimi_requires_https_svg_logo_and_optional_https_vmc() {
        let g = bimi_record("https://example.test/logo.svg", None).unwrap();
        assert_eq!(g.record, "v=BIMI1; l=https://example.test/logo.svg; a=");
        assert!(bimi_record("http://example.test/logo.svg", None).is_err());
        assert!(bimi_record("https://example.test/logo.png", None).is_err());
        assert!(bimi_record("https://example.test/logo.svg", Some("http://x/vmc.pem")).is_err());
        let g = bimi_record(
            "https://example.test/logo.svg",
            Some("https://example.test/vmc.pem"),
        )
        .unwrap();
        assert!(g.record.ends_with("a=https://example.test/vmc.pem"));
    }

    #[test]
    fn split_txt_keeps_chunks_under_255_bytes_and_never_splits_a_codepoint() {
        let text = "a".repeat(600);
        let chunks = split_txt(&text);
        assert_eq!(chunks.len(), 3);
        assert!(chunks.iter().all(|c| c.len() <= 255));
        assert_eq!(chunks.concat(), text);

        // "é" is two bytes. A split that falls inside one would make an invalid chunk.
        let accented = "é".repeat(200);
        let chunks = split_txt(&accented);
        assert!(chunks.iter().all(|c| c.len() <= 255));
        assert_eq!(chunks.concat(), accented);
    }

    #[test]
    fn zone_txt_quotes_each_chunk_and_escapes_quotes_and_backslashes() {
        let chunks = vec!["v=spf1 \"x\"".to_string(), "back\\slash".to_string()];
        assert_eq!(zone_txt(&chunks), "\"v=spf1 \\\"x\\\"\" \"back\\\\slash\"");
    }
}
