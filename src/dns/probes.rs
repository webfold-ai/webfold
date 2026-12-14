//! Single-purpose DNS probes: record decoders, reverse lookups, DANE, DNSSEC presence, BIMI, lookalike
//! and subdomain scans, DNSBL checks, and resolver propagation. The decoders and parsers are pure
//! and build everywhere. The lookups need the native resolver.
//!
//! Each probe reports facts it can establish from DNS or from one HTTPS fetch. DNSSEC is reported
//! as presence of DS and DNSKEY records. The chain of trust is not validated. The lookalike and
//! subdomain scans check fixed candidate lists, not passive data.

use std::net::{IpAddr, Ipv4Addr};
#[cfg(feature = "native")]
use std::net::{Ipv6Addr, SocketAddr};

#[cfg(feature = "native")]
use super::mail::parse_caa_rdata;
#[cfg(any(feature = "native", test))]
use super::Answer;
use super::{read_name, RecordType};

// ── Pure decoders ───────────────────────────────────────────────────────────

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Maps a record-type name from the command line to its type.
pub fn kind_from_name(name: &str) -> Option<RecordType> {
    Some(match name.to_ascii_uppercase().as_str() {
        "A" => RecordType::A,
        "AAAA" => RecordType::Aaaa,
        "MX" => RecordType::Mx,
        "TXT" => RecordType::Txt,
        "NS" => RecordType::Ns,
        "SOA" => RecordType::Soa,
        "CAA" => RecordType::Caa,
        "PTR" => RecordType::Ptr,
        "DS" => RecordType::Ds,
        "DNSKEY" => RecordType::Dnskey,
        "TLSA" => RecordType::Tlsa,
        _ => return None,
    })
}

/// SOA RDATA (RFC 1035 §3.3.13): MNAME, RNAME, then serial, refresh, retry, expire, minimum.
pub fn decode_soa(msg: &[u8], offset: usize) -> Result<String, String> {
    let (mname, next) = read_name(msg, offset)?;
    let (rname, next) = read_name(msg, next)?;
    let numbers = msg
        .get(next..next + 20)
        .ok_or("SOA numbers are truncated")?;
    let n = |i: usize| -> u32 {
        u32::from_be_bytes([
            numbers[i * 4],
            numbers[i * 4 + 1],
            numbers[i * 4 + 2],
            numbers[i * 4 + 3],
        ])
    };
    Ok(format!(
        "{mname} {rname} serial={} refresh={} retry={} expire={} minimum={}",
        n(0),
        n(1),
        n(2),
        n(3),
        n(4)
    ))
}

/// TLSA RDATA (RFC 6698 §2): usage, selector, matching type, then the certificate association.
pub fn decode_tlsa(rdata: &[u8]) -> Result<String, String> {
    if rdata.len() < 3 {
        return Err("TLSA record is shorter than its header".to_string());
    }
    Ok(format!(
        "usage={} selector={} matching={} data={}",
        rdata[0],
        rdata[1],
        rdata[2],
        hex(&rdata[3..])
    ))
}

/// DS RDATA (RFC 4034 §5): key tag, algorithm, digest type, then the digest.
pub fn decode_ds(rdata: &[u8]) -> Result<String, String> {
    if rdata.len() < 4 {
        return Err("DS record is shorter than its header".to_string());
    }
    Ok(format!(
        "keytag={} algorithm={} digest_type={} digest={}",
        u16::from_be_bytes([rdata[0], rdata[1]]),
        rdata[2],
        rdata[3],
        hex(&rdata[4..])
    ))
}

/// DNSKEY RDATA (RFC 4034 §2): flags, protocol, algorithm, then the public key. The key itself is
/// not printed, only its length.
pub fn decode_dnskey(rdata: &[u8]) -> Result<String, String> {
    if rdata.len() < 4 {
        return Err("DNSKEY record is shorter than its header".to_string());
    }
    Ok(format!(
        "flags={} protocol={} algorithm={} key_bytes={}",
        u16::from_be_bytes([rdata[0], rdata[1]]),
        rdata[2],
        rdata[3],
        rdata.len() - 4
    ))
}

/// Decodes one answer of type `kind` into display text. Names inside RDATA are decoded against the
/// whole message, so compressed names resolve.
#[cfg(feature = "native")]
pub fn decode_record(kind: RecordType, msg: &[u8], ans: &Answer) -> Result<String, String> {
    let rdata = &ans.rdata;
    match kind {
        RecordType::A => {
            let octets: [u8; 4] = rdata
                .as_slice()
                .try_into()
                .map_err(|_| "A record is not 4 bytes")?;
            Ok(Ipv4Addr::from(octets).to_string())
        }
        RecordType::Aaaa => {
            let octets: [u8; 16] = rdata
                .as_slice()
                .try_into()
                .map_err(|_| "AAAA record is not 16 bytes")?;
            Ok(Ipv6Addr::from(octets).to_string())
        }
        RecordType::Mx => {
            if rdata.len() < 3 {
                return Err("MX record is shorter than its preference".to_string());
            }
            let pref = u16::from_be_bytes([rdata[0], rdata[1]]);
            let (host, _) = read_name(msg, ans.rdata_offset + 2)?;
            Ok(format!("{pref} {host}"))
        }
        RecordType::Ns | RecordType::Ptr => Ok(read_name(msg, ans.rdata_offset)?.0),
        RecordType::Txt => Ok(super::txt_records(std::slice::from_ref(ans)).join("")),
        RecordType::Soa => decode_soa(msg, ans.rdata_offset),
        RecordType::Caa => {
            let c = parse_caa_rdata(rdata)?;
            Ok(format!("flags={} {} {}", c.flags, c.tag, c.value))
        }
        RecordType::Ds => decode_ds(rdata),
        RecordType::Dnskey => decode_dnskey(rdata),
        RecordType::Tlsa => decode_tlsa(rdata),
    }
}

/// The PTR name for an address: `d.c.b.a.in-addr.arpa`, or 32 reversed nibbles under `ip6.arpa`.
pub fn reverse_name(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            format!("{}.{}.{}.{}.in-addr.arpa", o[3], o[2], o[1], o[0])
        }
        IpAddr::V6(v6) => {
            let mut nibbles: Vec<String> = Vec::with_capacity(32);
            for byte in v6.octets() {
                nibbles.push(format!("{:x}", byte >> 4));
                nibbles.push(format!("{:x}", byte & 0x0f));
            }
            nibbles.reverse();
            format!("{}.ip6.arpa", nibbles.join("."))
        }
    }
}

/// The DNSBL name for an IPv4 address on `zone`: the octets reversed, then the zone.
pub fn dnsbl_name(ip: Ipv4Addr, zone: &str) -> String {
    let o = ip.octets();
    format!("{}.{}.{}.{}.{zone}", o[3], o[2], o[1], o[0])
}

/// A parsed BIMI record (draft-blank-ietf-bimi §3). An empty `l=` opts out and is returned as an
/// empty string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BimiRecord {
    pub logo: String,
    pub vmc: Option<String>,
}

pub fn parse_bimi(record: &str) -> Result<BimiRecord, String> {
    if !record
        .trim_start()
        .to_ascii_lowercase()
        .starts_with("v=bimi1")
    {
        return Err("record does not begin with v=BIMI1".to_string());
    }
    let logo = super::mail::tag_value(record, "l").ok_or("record has no l= tag")?;
    if !logo.is_empty() && !logo.to_ascii_lowercase().starts_with("https://") {
        return Err(format!("l= {logo:?} must be an https:// URL"));
    }
    let vmc = super::mail::tag_value(record, "a")
        .filter(|a| !a.is_empty())
        .map(str::to_string);
    Ok(BimiRecord {
        logo: logo.to_string(),
        vmc,
    })
}

/// Findings from a subset of the BIMI SVG Tiny-PS rules. This is not a full validator. It checks
/// the root profile, scripts, `foreignObject`, and external references.
pub fn svg_tiny_ps_findings(svg: &str) -> Vec<String> {
    let mut findings = Vec::new();
    let lower = svg.to_ascii_lowercase();
    let Some(root_start) = lower.find("<svg") else {
        return vec!["no <svg> root element".to_string()];
    };
    let root = &lower[root_start
        ..lower[root_start..]
            .find('>')
            .map_or(lower.len(), |e| root_start + e)];
    if !root.contains("baseprofile=\"tiny-ps\"") && !root.contains("baseprofile='tiny-ps'") {
        findings.push("root element does not declare baseProfile=\"tiny-ps\"".to_string());
    }
    if lower.contains("<script") {
        findings.push("contains a <script> element, which Tiny-PS does not allow".to_string());
    }
    if lower.contains("<foreignobject") {
        findings.push("contains <foreignObject>, which Tiny-PS does not allow".to_string());
    }
    let external = ["href=\"http", "href='http", "href=\"//", "href='//"];
    if external.iter().any(|needle| lower.contains(needle)) {
        findings.push("references an external resource through href".to_string());
    }
    findings
}

/// Checks the local part and domain of an address. The domain must be a valid domain name. The
/// local part follows RFC 5321 dot-atom syntax, without quoted strings.
pub fn fake_email_syntax(address: &str) -> Result<(String, String), String> {
    let (local, domain) = address.rsplit_once('@').ok_or("address has no @")?;
    if local.is_empty() || local.len() > 64 {
        return Err("local part must be 1-64 characters".to_string());
    }
    if local.starts_with('.') || local.ends_with('.') || local.contains("..") {
        return Err("local part has a misplaced dot".to_string());
    }
    let allowed = |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~.".contains(c);
    if !local.chars().all(allowed) {
        return Err("local part contains characters outside RFC 5321 dot-atom syntax".to_string());
    }
    let domain = super::audit::normalize_domain(domain)?;
    Ok((local.to_string(), domain))
}

const QWERTY_NEIGHBOURS: &[(char, &str)] = &[
    ('a', "qwsz"),
    ('b', "vghn"),
    ('c', "xdfv"),
    ('d', "serfcx"),
    ('e', "wsdr"),
    ('f', "drtgvc"),
    ('g', "ftyhbv"),
    ('h', "gyujnb"),
    ('i', "ujko"),
    ('j', "huikmn"),
    ('k', "jiolm"),
    ('l', "kop"),
    ('m', "njk"),
    ('n', "bhjm"),
    ('o', "iklp"),
    ('p', "ol"),
    ('q', "wa"),
    ('r', "edft"),
    ('s', "awedxz"),
    ('t', "rfgy"),
    ('u', "yhji"),
    ('v', "cfgb"),
    ('w', "qase"),
    ('x', "zsdc"),
    ('y', "tghu"),
    ('z', "asx"),
];

const TLD_SWAPS: &[&str] = &["com", "net", "org", "co", "io", "info", "biz"];

/// Typosquat candidates for a domain: omissions, transpositions, duplications, keyboard
/// neighbours, hyphen insertions, common homoglyphs, and TLD swaps. Sorted, de-duplicated, and
/// without the input itself.
pub fn lookalike_candidates(domain: &str) -> Vec<String> {
    let Some((label, tld)) = domain.rsplit_once('.') else {
        return Vec::new();
    };
    let chars: Vec<char> = label.chars().collect();
    let mut out = std::collections::BTreeSet::new();
    let mut push = |name: String| {
        out.insert(name);
    };
    for i in 0..chars.len() {
        let mut omitted = chars.clone();
        omitted.remove(i);
        push(format!("{}.{tld}", omitted.iter().collect::<String>()));
        let mut doubled = chars.clone();
        doubled.insert(i, chars[i]);
        push(format!("{}.{tld}", doubled.iter().collect::<String>()));
        if let Some((_, neighbours)) = QWERTY_NEIGHBOURS.iter().find(|(c, _)| *c == chars[i]) {
            for n in neighbours.chars() {
                let mut replaced = chars.clone();
                replaced[i] = n;
                push(format!("{}.{tld}", replaced.iter().collect::<String>()));
            }
        }
        if i > 0 {
            let mut hyphen = chars.clone();
            hyphen.insert(i, '-');
            push(format!("{}.{tld}", hyphen.iter().collect::<String>()));
        }
        let homoglyph = match chars[i] {
            'o' => Some('0'),
            'l' | 'i' => Some('1'),
            'e' => Some('3'),
            _ => None,
        };
        if let Some(h) = homoglyph {
            let mut swapped = chars.clone();
            swapped[i] = h;
            push(format!("{}.{tld}", swapped.iter().collect::<String>()));
        }
    }
    for i in 0..chars.len().saturating_sub(1) {
        let mut swapped = chars.clone();
        swapped.swap(i, i + 1);
        push(format!("{}.{tld}", swapped.iter().collect::<String>()));
    }
    for other in TLD_SWAPS {
        if *other != tld {
            push(format!("{label}.{other}"));
        }
    }
    out.remove(domain);
    out.into_iter()
        .filter(|c| {
            let l = c.rsplit_once('.').map_or("", |(l, _)| l);
            !l.is_empty()
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
        })
        .take(300)
        .collect()
}

/// Common subdomain labels for [`subdomains_at`]. This is a fixed short list, not passive
/// enumeration.
pub const SUBDOMAIN_LABELS: &[&str] = &[
    "www",
    "mail",
    "smtp",
    "imap",
    "pop",
    "webmail",
    "mta-sts",
    "autodiscover",
    "autoconfig",
    "ftp",
    "api",
    "dev",
    "staging",
    "test",
    "vpn",
    "admin",
    "portal",
    "blog",
    "shop",
    "cdn",
    "static",
    "ns1",
    "ns2",
    "mx",
    "remote",
];

/// Public resolvers used for propagation checks.
pub const PUBLIC_RESOLVERS: &[(&str, &str)] = &[
    ("cloudflare", "1.1.1.1"),
    ("google", "8.8.8.8"),
    ("quad9", "9.9.9.9"),
    ("opendns", "208.67.222.222"),
];

/// DNSBL zones checked by [`blacklist_at`]. Spamhaus refuses queries from public or shared
/// resolvers, and those refusals are reported as errors, not as clean results.
pub const DNSBL_ZONES: &[&str] = &[
    "zen.spamhaus.org",
    "bl.spamcop.net",
    "b.barracudacentral.org",
    "dnsbl.sorbs.net",
];

// ── Native lookups ──────────────────────────────────────────────────────────

/// Queries `name` for `kind` and decodes every matching answer.
#[cfg(feature = "native")]
pub async fn lookup_at(
    server: SocketAddr,
    name: &str,
    kind: RecordType,
) -> Result<Vec<String>, String> {
    let reply = super::query_at(server, name, kind).await?;
    reply
        .answers
        .iter()
        .filter(|a| a.rtype == kind as u16)
        .map(|a| decode_record(kind, &reply.msg, a))
        .collect()
}

#[cfg(feature = "native")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PtrReport {
    pub ip: IpAddr,
    pub names: Vec<String>,
    /// True when a PTR name resolves back to the address. Receivers check this.
    pub forward_confirmed: bool,
    pub error: Option<String>,
}

/// Reverse lookup of `ip`, with forward confirmation of each name.
#[cfg(feature = "native")]
pub async fn ptr_at(server: SocketAddr, ip: IpAddr) -> PtrReport {
    let names = match lookup_at(server, &reverse_name(ip), RecordType::Ptr).await {
        Ok(names) => names,
        Err(error) => {
            return PtrReport {
                ip,
                names: Vec::new(),
                forward_confirmed: false,
                error: Some(error),
            }
        }
    };
    let forward_kind = if ip.is_ipv4() {
        RecordType::A
    } else {
        RecordType::Aaaa
    };
    let mut forward_confirmed = false;
    for name in &names {
        if let Ok(addresses) = lookup_at(server, name, forward_kind).await {
            if addresses
                .iter()
                .any(|a| a.parse::<IpAddr>().ok() == Some(ip))
            {
                forward_confirmed = true;
            }
        }
    }
    PtrReport {
        ip,
        names,
        forward_confirmed,
        error: None,
    }
}

#[cfg(feature = "native")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaneHost {
    pub host: String,
    /// TLSA records at `_25._tcp.<host>`, or the lookup failure.
    pub tlsa: Result<Vec<String>, String>,
}

/// TLSA records for the primary MX hosts of `domain` (RFC 7672). Each host is checked on port 25.
#[cfg(feature = "native")]
pub async fn dane_at(server: SocketAddr, domain: &str) -> Result<Vec<DaneHost>, String> {
    let dns = super::resolve_at(server, domain).await;
    if let Some((_, err)) = dns.errors.iter().find(|(t, _)| *t == "MX") {
        return Err(format!("MX lookup failed: {err}"));
    }
    let mut out = Vec::new();
    for (_, host) in super::smtp::primary_hosts(&dns.mx, 2) {
        let tlsa = lookup_at(server, &format!("_25._tcp.{host}"), RecordType::Tlsa).await;
        out.push(DaneHost { host, tlsa });
    }
    Ok(out)
}

#[cfg(feature = "native")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DnssecReport {
    pub ds: Result<Vec<String>, String>,
    pub dnskey: Result<Vec<String>, String>,
}

/// Presence of DS (in the parent) and DNSKEY (in the zone). The chain of trust is not validated.
#[cfg(feature = "native")]
pub async fn dnssec_at(server: SocketAddr, domain: &str) -> DnssecReport {
    DnssecReport {
        ds: lookup_at(server, domain, RecordType::Ds).await,
        dnskey: lookup_at(server, domain, RecordType::Dnskey).await,
    }
}

/// The BIMI record at `default._bimi.<domain>`. `Ok(None)` when there is none.
#[cfg(feature = "native")]
pub async fn bimi_at(server: SocketAddr, domain: &str) -> Result<Option<String>, String> {
    let txt = super::txt_at(server, &format!("default._bimi.{domain}")).await?;
    Ok(txt
        .into_iter()
        .find(|t| t.trim_start().to_ascii_lowercase().starts_with("v=bimi1")))
}

#[cfg(feature = "native")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogoCheck {
    pub url: String,
    pub bytes: usize,
    pub findings: Vec<String>,
}

/// Fetches an https SVG logo and reports findings from the Tiny-PS subset and size limit (32 KB).
#[cfg(feature = "native")]
pub async fn bimi_logo_check(url: &str) -> Result<LogoCheck, String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or("logo URL must start with https://")?;
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if host.contains(':') {
        return Err("logo URL with an explicit port is not supported".to_string());
    }
    let (status, body) = super::tls::https_get(host, path).await?;
    if status != 200 {
        return Err(format!("logo fetch returned HTTP {status}"));
    }
    let text = String::from_utf8_lossy(&body).into_owned();
    let mut findings = svg_tiny_ps_findings(&text);
    if body.len() > 32 * 1024 {
        findings.push(format!(
            "{} bytes; BIMI logos are limited to 32 KB",
            body.len()
        ));
    }
    Ok(LogoCheck {
        url: url.to_string(),
        bytes: body.len(),
        findings,
    })
}

#[cfg(feature = "native")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookalikeReport {
    pub checked: usize,
    pub resolving: Vec<(String, Vec<String>)>,
    pub errors: usize,
}

/// Candidates from [`lookalike_candidates`] that have an A record. A resolving name is a warning
/// sign, not proof of abuse, since many typo names are registered on purpose.
#[cfg(feature = "native")]
pub async fn lookalike_at(server: SocketAddr, domain: &str) -> LookalikeReport {
    use futures_util::{stream, StreamExt};
    let candidates = lookalike_candidates(domain);
    let checked = candidates.len();
    let results: Vec<(String, Result<Vec<String>, String>)> = stream::iter(candidates)
        .map(|c| async move {
            let r = lookup_at(server, &c, RecordType::A).await;
            (c, r)
        })
        .buffered(16)
        .collect()
        .await;
    let mut resolving = Vec::new();
    let mut errors = 0;
    for (candidate, result) in results {
        match result {
            Ok(addresses) if !addresses.is_empty() => resolving.push((candidate, addresses)),
            Ok(_) => {}
            Err(_) => errors += 1,
        }
    }
    LookalikeReport {
        checked,
        resolving,
        errors,
    }
}

#[cfg(feature = "native")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubdomainHit {
    pub name: String,
    pub addresses: Vec<String>,
}

/// Subdomains from [`SUBDOMAIN_LABELS`] that resolve, and how many lookups failed.
#[cfg(feature = "native")]
pub async fn subdomains_at(server: SocketAddr, domain: &str) -> (Vec<SubdomainHit>, usize) {
    use futures_util::{stream, StreamExt};
    let names: Vec<String> = SUBDOMAIN_LABELS
        .iter()
        .map(|l| format!("{l}.{domain}"))
        .collect();
    let results: Vec<(String, Result<Vec<String>, String>)> = stream::iter(names)
        .map(|name| async move {
            let r = lookup_at(server, &name, RecordType::A).await;
            (name, r)
        })
        .buffered(16)
        .collect()
        .await;
    let mut hits = Vec::new();
    let mut errors = 0;
    for (name, result) in results {
        match result {
            Ok(addresses) if !addresses.is_empty() => hits.push(SubdomainHit { name, addresses }),
            Ok(_) => {}
            Err(_) => errors += 1,
        }
    }
    (hits, errors)
}

#[cfg(feature = "native")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DnsblOutcome {
    Clear,
    Listed(Vec<String>),
    Error(String),
}

#[cfg(feature = "native")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DnsblResult {
    pub zone: &'static str,
    pub outcome: DnsblOutcome,
}

/// Checks `ip` against each DNSBL zone. An answer in 127.255.255.0/24 is the zone refusing the
/// query, which is reported as an error, not as a clean result.
#[cfg(feature = "native")]
pub async fn blacklist_at(server: SocketAddr, ip: Ipv4Addr) -> Vec<DnsblResult> {
    let mut out = Vec::new();
    for zone in DNSBL_ZONES {
        let outcome = match lookup_at(server, &dnsbl_name(ip, zone), RecordType::A).await {
            Ok(addresses) if addresses.is_empty() => DnsblOutcome::Clear,
            Ok(addresses) if addresses.iter().all(|a| a.starts_with("127.255.255.")) => {
                DnsblOutcome::Error(
                    "zone refused the query (public or shared resolver not permitted)".to_string(),
                )
            }
            Ok(addresses) => DnsblOutcome::Listed(addresses),
            Err(e) => DnsblOutcome::Error(e),
        };
        out.push(DnsblResult { zone, outcome });
    }
    out
}

/// One query answered by each public resolver, for a propagation check.
#[cfg(feature = "native")]
pub async fn propagation_at(
    name: &str,
    kind: RecordType,
) -> Vec<(&'static str, Result<Vec<String>, String>)> {
    let mut out = Vec::new();
    for (label, ip) in PUBLIC_RESOLVERS {
        let server = SocketAddr::new(
            ip.parse().expect("PUBLIC_RESOLVERS holds valid addresses"),
            53,
        );
        out.push((*label, lookup_at(server, name, kind).await));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(rtype: u16, rdata: Vec<u8>, rdata_offset: usize) -> Answer {
        Answer {
            rtype,
            rdata,
            rdata_offset,
        }
    }

    #[test]
    fn reverse_name_for_ipv4_and_ipv6() {
        assert_eq!(
            reverse_name("192.0.2.10".parse().unwrap()),
            "10.2.0.192.in-addr.arpa"
        );
        let v6 = reverse_name("2001:db8::1".parse().unwrap());
        assert!(v6.starts_with("1.0.0.0."), "got {v6}");
        assert!(v6.ends_with("8.b.d.0.1.0.0.2.ip6.arpa"), "got {v6}");
        assert_eq!(v6.split('.').count(), 34, "32 nibbles plus ip6.arpa");
    }

    #[test]
    fn dnsbl_name_reverses_the_address_onto_the_zone() {
        assert_eq!(
            dnsbl_name(Ipv4Addr::new(192, 0, 2, 10), "zen.spamhaus.org"),
            "10.2.0.192.zen.spamhaus.org"
        );
    }

    #[cfg(feature = "native")]
    #[test]
    fn soa_decodes_names_and_timers() {
        let mut msg = vec![0u8; 12];
        let offset = msg.len();
        msg.extend(crate::dns::fake::plain_name("ns1.example.test"));
        msg.extend(crate::dns::fake::plain_name("hostmaster.example.test"));
        for n in [2026111001u32, 7200, 900, 1209600, 3600] {
            msg.extend(n.to_be_bytes());
        }
        assert_eq!(
            decode_soa(&msg, offset).unwrap(),
            "ns1.example.test hostmaster.example.test serial=2026111001 refresh=7200 retry=900 expire=1209600 minimum=3600"
        );
        assert!(decode_soa(&msg[..msg.len() - 4], offset).is_err());
    }

    #[test]
    fn tlsa_ds_and_dnskey_decode_their_fields() {
        assert_eq!(
            decode_tlsa(&[3, 1, 1, 0xab, 0xcd]).unwrap(),
            "usage=3 selector=1 matching=1 data=abcd"
        );
        assert_eq!(
            decode_ds(&[0x12, 0x34, 8, 2, 0xde, 0xad]).unwrap(),
            "keytag=4660 algorithm=8 digest_type=2 digest=dead"
        );
        assert_eq!(
            decode_dnskey(&[0x01, 0x01, 3, 8, 9, 9, 9]).unwrap(),
            "flags=257 protocol=3 algorithm=8 key_bytes=3"
        );
        assert!(decode_tlsa(&[3, 1]).is_err());
    }

    #[cfg(feature = "native")]
    #[test]
    fn mx_decodes_a_compressed_exchange_against_the_whole_message() {
        // Question name at offset 12, then the MX RDATA appended to the message: preference 10, and
        // an exchange of "mail" followed by a pointer back to offset 12 (example.test).
        let mut msg = vec![0u8; 12];
        msg.extend(crate::dns::fake::plain_name("example.test"));
        let rdata = [0u8, 10, 4, b'm', b'a', b'i', b'l', 0xC0, 12];
        let rdata_offset = msg.len();
        msg.extend_from_slice(&rdata);
        let ans = answer(15, rdata.to_vec(), rdata_offset);
        assert_eq!(
            decode_record(RecordType::Mx, &msg, &ans).unwrap(),
            "10 mail.example.test"
        );
    }

    #[test]
    fn bimi_record_parses_logo_and_vmc_and_opt_out() {
        let r =
            parse_bimi("v=BIMI1; l=https://example.test/logo.svg; a=https://example.test/vmc.pem")
                .unwrap();
        assert_eq!(r.logo, "https://example.test/logo.svg");
        assert_eq!(r.vmc.as_deref(), Some("https://example.test/vmc.pem"));
        let opt_out = parse_bimi("v=BIMI1; l=").unwrap();
        assert_eq!(opt_out.logo, "");
        assert!(parse_bimi("v=BIMI1; l=http://insecure.test/logo.svg").is_err());
        assert!(parse_bimi("v=spf1 -all").is_err());
    }

    #[test]
    fn svg_tiny_ps_subset_flags_script_foreign_objects_and_external_refs() {
        let good = r#"<svg xmlns="http://www.w3.org/2000/svg" version="1.2" baseProfile="tiny-ps"><rect width="1" height="1"/></svg>"#;
        assert!(
            svg_tiny_ps_findings(good).is_empty(),
            "got {:?}",
            svg_tiny_ps_findings(good)
        );
        let bad = r#"<svg version="1.1"><script>x()</script><foreignObject/><a href="https://evil.test/"/></svg>"#;
        let f = svg_tiny_ps_findings(bad);
        assert!(f.iter().any(|x| x.contains("baseProfile")));
        assert!(f.iter().any(|x| x.contains("<script>")));
        assert!(f.iter().any(|x| x.contains("foreignObject")));
        assert!(f.iter().any(|x| x.contains("external")));
        assert!(svg_tiny_ps_findings("<html/>")
            .iter()
            .any(|x| x.contains("no <svg>")));
    }

    #[test]
    fn fake_email_syntax_accepts_dot_atoms_and_rejects_bad_locals_and_domains() {
        let (local, domain) = fake_email_syntax("First.Last+tag@Example.TEST").unwrap();
        assert_eq!(local, "First.Last+tag");
        assert_eq!(domain, "example.test");
        assert!(fake_email_syntax("a..b@example.test").is_err());
        assert!(fake_email_syntax(".a@example.test").is_err());
        assert!(fake_email_syntax("a b@example.test").is_err());
        assert!(fake_email_syntax("a@localhost").is_err());
        assert!(fake_email_syntax("no-at-sign").is_err());
    }

    #[test]
    fn lookalikes_cover_omission_transposition_duplication_and_tld_swaps() {
        let c = lookalike_candidates("example.test");
        assert!(c.contains(&"exampl.test".to_string()), "omission");
        assert!(c.contains(&"exmaple.test".to_string()), "transposition");
        assert!(c.contains(&"examplee.test".to_string()), "duplication");
        assert!(c.contains(&"example.com".to_string()), "tld swap");
        assert!(
            c.contains(&"examp1e.test".to_string()),
            "homoglyph l->1 on i/l"
        );
        assert!(!c.contains(&"example.test".to_string()), "input excluded");
        assert!(c.windows(2).all(|w| w[0] < w[1]), "sorted and unique");
        assert!(lookalike_candidates("nodot").is_empty());
    }

    #[test]
    fn subdomain_and_resolver_lists_are_non_empty_and_valid() {
        assert!(SUBDOMAIN_LABELS.len() >= 20);
        for (_, ip) in PUBLIC_RESOLVERS {
            assert!(ip.parse::<IpAddr>().is_ok());
        }
        assert_eq!(kind_from_name("tlsa"), Some(RecordType::Tlsa));
        assert_eq!(kind_from_name("bogus"), None);
    }

    #[cfg(feature = "native")]
    #[tokio::test]
    async fn dnsbl_refusals_are_errors_and_real_listings_are_listed() {
        use super::super::fake::{example_zone, spawn_resolver, ZoneReply};
        let mut zone = example_zone();
        // The zone refuses queries from a shared resolver on spamhaus, and lists the address on
        // spamcop. Nothing is listed on the other two zones, so they answer NXDOMAIN.
        zone.push((
            "10.2.0.192.zen.spamhaus.org",
            1,
            ZoneReply::Records(vec![(1, vec![127, 255, 255, 254])]),
        ));
        zone.push((
            "10.2.0.192.bl.spamcop.net",
            1,
            ZoneReply::Records(vec![(1, vec![127, 0, 0, 2])]),
        ));
        let server = spawn_resolver(zone).await;
        let results = blacklist_at(server, Ipv4Addr::new(192, 0, 2, 10)).await;
        let by_zone = |z: &str| {
            results
                .iter()
                .find(|r| r.zone == z)
                .unwrap()
                .outcome
                .clone()
        };

        assert!(
            matches!(by_zone("zen.spamhaus.org"), DnsblOutcome::Error(_)),
            "a 127.255.255.x answer is a refusal, not a listing"
        );
        assert_eq!(
            by_zone("bl.spamcop.net"),
            DnsblOutcome::Listed(vec!["127.0.0.2".to_string()])
        );
        assert_eq!(by_zone("b.barracudacentral.org"), DnsblOutcome::Clear);
    }
}
