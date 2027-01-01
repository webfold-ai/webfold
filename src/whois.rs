//! A minimal WHOIS client — the last web-check (34.9k★) check category webfold didn't have
//! that's tractable without a much larger project (see `docs/SWOT-BROWSERSKILL-WEBCHECK-BROWSERPANE.md`).
//! Plain WHOIS protocol (RFC 3912): connect to port 43, send `"{query}\r\n"`, read until the
//! server closes the connection. No dependency — this is a two-line wire protocol.
//!
//! **Honest scope, stated plainly rather than pretended away**: WHOIS output format is NOT
//! standardized across registries — every registry (Verisign for .com/.net, PIR for .org,
//! ccTLD operators for two-letter TLDs, ...) formats its response differently, and some
//! ccTLDs don't run a queryable WHOIS server at all (RDAP/web-form only). This module does two
//! honest things, not one dishonest one: (1) always returns the raw response text, so nothing
//! is lost even when the field extraction below misses; (2) best-effort extracts a handful of
//! fields using the common `Label: value` line shape most gTLD registries (the ICANN-mandated
//! ones) actually use — this will work well for .com/.net/.org/.io and similar, and may find
//! nothing on a ccTLD with its own format, which is why (1) exists.

use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
pub struct WhoisReport {
    pub raw: String,
    pub registrar: Option<String>,
    pub creation_date: Option<String>,
    pub expiry_date: Option<String>,
    pub name_servers: Vec<String>,
    pub status: Vec<String>,
}

/// IANA's own WHOIS server knows which server is authoritative for any TLD — querying it
/// first (rather than hardcoding a per-TLD server table that would need constant upkeep) is
/// the standard two-hop WHOIS referral pattern every real WHOIS client uses.
const IANA_WHOIS: &str = "whois.iana.org:43";

fn tld_of(domain: &str) -> Option<&str> {
    domain.rsplit('.').next().filter(|s| !s.is_empty())
}

/// Best-effort field extraction from raw WHOIS text — see the module doc comment for why this
/// is deliberately not a general-purpose WHOIS grammar parser (there isn't one grammar).
fn extract_fields(raw: &str) -> WhoisReport {
    let mut report = WhoisReport {
        raw: raw.to_string(),
        ..Default::default()
    };
    for line in raw.lines() {
        let Some((label, value)) = line.split_once(':') else {
            continue;
        };
        let label = label.trim().to_ascii_lowercase();
        let value = value.trim().to_string();
        if value.is_empty() {
            continue;
        }
        match label.as_str() {
            "registrar" => report.registrar.get_or_insert(value),
            "creation date" | "created" | "created on" => report.creation_date.get_or_insert(value),
            "registry expiry date" | "expiration date" | "expiry date" | "paid-till" => {
                report.expiry_date.get_or_insert(value)
            }
            "name server" | "nserver" => {
                report.name_servers.push(value);
                continue;
            }
            "domain status" | "status" => {
                report.status.push(value);
                continue;
            }
            _ => continue,
        };
    }
    report
}

// IANA referrals are network data, not instructions. Accept only a DNS
// hostname with the standard registry port. No URL, userinfo, IP literal,
// nonstandard port or protocol injection.
fn whois_server(server: &str) -> Result<&str, String> {
    let host = match server.rsplit_once(':') {
        Some((host, "43")) => host,
        Some(_) => return Err("WHOIS referral port must be 43".into()),
        None => server,
    };
    if host.len() > 253
        || !host.contains('.')
        || host.parse::<std::net::IpAddr>().is_ok()
        || host.split('.').any(|label| {
            label.is_empty()
                || label.len() > 63
                || label.starts_with('-')
                || label.ends_with('-')
                || !label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err("invalid WHOIS registry hostname".into());
    }
    Ok(host)
}
#[cfg(feature = "native")]
async fn query_raw(server: &str, query: &str) -> Result<String, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    if query.is_empty()
        || query.len() > 253
        || query
            .bytes()
            .any(|b| !b.is_ascii_alphanumeric() && b != b'.' && b != b'-')
    {
        return Err("invalid WHOIS query".into());
    }
    let host = whois_server(server)?;
    let mut stream = crate::dns::tls::connect_public(host, 43).await?;
    tokio::time::timeout(
        Duration::from_secs(5),
        stream.write_all(format!("{query}\r\n").as_bytes()),
    )
    .await
    .map_err(|_| "WHOIS write deadline exceeded".to_owned())?
    .map_err(|e| format!("WHOIS write failed: {e}"))?;
    const MAX_BYTES: u64 = 1024 * 1024;
    let mut buf = Vec::new();
    tokio::time::timeout(
        Duration::from_secs(10),
        stream.take(MAX_BYTES + 1).read_to_end(&mut buf),
    )
    .await
    .map_err(|_| "WHOIS read deadline exceeded".to_owned())?
    .map_err(|e| format!("WHOIS read failed: {e}"))?;
    if buf.len() as u64 > MAX_BYTES {
        return Err("WHOIS response exceeds budget".into());
    }
    Ok(String::from_utf8_lossy(&buf).into_owned())
}

/// Parses IANA's referral response for the `refer:` line naming the TLD's authoritative WHOIS
/// server — the standard two-hop pattern (ask IANA who's authoritative, then ask them).
fn parse_referral(iana_response: &str) -> Option<String> {
    iana_response.lines().find_map(|line| {
        line.split_once(':').and_then(|(label, value)| {
            (label.trim().eq_ignore_ascii_case("refer")).then(|| value.trim().to_string())
        })
    })
}

/// Look up WHOIS for `domain`: query IANA for the authoritative server for its TLD, then query
/// that server directly. Missing/unreachable authoritative referrals are errors,
/// never misrepresented as a domain registration report using IANA's TLD record.
#[cfg(feature = "native")]
pub async fn lookup(domain: &str) -> Result<WhoisReport, String> {
    let tld = tld_of(domain).ok_or_else(|| format!("WHOIS: no TLD in {domain:?}"))?;
    let iana_response = query_raw(IANA_WHOIS, tld).await?;

    let server =
        parse_referral(&iana_response).ok_or("WHOIS authoritative registry unavailable")?;
    let raw = query_raw(&server, domain).await?;
    Ok(extract_fields(&raw))
}

// ── RDAP ────────────────────────────────────────────────────────────────────
//
// RDAP (RFC 9082 domain queries, RFC 9083 JSON responses) replaces port-43 WHOIS for most gTLDs.
// Each TLD's registry is found through the IANA bootstrap file (RFC 7484), and the query goes
// straight to that registry. Public RDAP services publish request limits. RDAP.org, for example,
// publishes 10 requests per 10 seconds per IP address, and it returns HTTP 429 when that is
// exceeded. Every registry host therefore gets its own sliding-window limiter, with the same
// 10-per-10-seconds ceiling, and a 429 is retried with `Retry-After` when it is given.

/// IANA's bootstrap mapping from TLD to RDAP base URL.
#[cfg(feature = "native")]
const RDAP_BOOTSTRAP_HOST: &str = "data.iana.org";
#[cfg(feature = "native")]
const RDAP_BOOTSTRAP_PATH: &str = "/rdap/dns.json";
/// The per-registry ceiling. It is the published RDAP.org limit, applied to every host, which
/// is the conservative choice.
pub const RDAP_LIMIT: usize = 10;
pub const RDAP_WINDOW: Duration = Duration::from_secs(10);
#[cfg(feature = "native")]
const RDAP_MAX_RETRIES: u32 = 3;
#[cfg(feature = "native")]
const BOOTSTRAP_TTL: Duration = Duration::from_secs(24 * 60 * 60);
#[cfg(feature = "native")]
const RESULT_TTL: Duration = Duration::from_secs(60 * 60);

/// Admits at most `limit` requests in any `window`. It is a sliding log of recent admissions.
/// `reserve` returns how long the caller must wait before its request may go out, and records the
/// admission at that time.
#[derive(Debug, Default)]
pub struct WindowLimiter {
    admitted: std::collections::VecDeque<Instant>,
}

impl WindowLimiter {
    pub fn reserve(&mut self, now: Instant, limit: usize, window: Duration) -> Duration {
        let limit = limit.max(1);
        while let Some(front) = self.admitted.front() {
            if now.saturating_duration_since(*front) >= window {
                self.admitted.pop_front();
            } else {
                break;
            }
        }
        if self.admitted.len() < limit {
            self.admitted.push_back(now);
            return Duration::ZERO;
        }
        // The window is full. The next slot opens when the oldest admission leaves it.
        let oldest = self.admitted.pop_front().unwrap_or(now);
        let slot = oldest + window;
        self.admitted.push_back(slot.max(now));
        slot.saturating_duration_since(now)
    }
}

/// The value of a `Retry-After` header that is given in seconds. The HTTP-date form is not
/// parsed, and `None` is returned for it.
pub fn retry_after_seconds(value: &str) -> Option<u64> {
    value.trim().parse().ok()
}

/// Exponential backoff for a 429 that has no `Retry-After`: 1s, 2s, 4s, and so on.
pub fn backoff(attempt: u32) -> Duration {
    Duration::from_secs(1u64 << attempt.min(5))
}

/// Parses the IANA RDAP bootstrap (`dns.json`) into `(tld, base-url)` pairs. Each TLD maps to its
/// first HTTPS base URL. The base URL always ends in `/`.
#[cfg(feature = "native")]
pub fn parse_bootstrap(json: &str) -> Result<Vec<(String, String)>, String> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("bootstrap is not JSON: {e}"))?;
    let services = v
        .get("services")
        .and_then(|s| s.as_array())
        .ok_or("bootstrap has no services array")?;
    let mut table = Vec::new();
    for service in services {
        let Some(parts) = service.as_array() else {
            continue;
        };
        let tlds = parts.first().and_then(|t| t.as_array());
        let urls = parts.get(1).and_then(|u| u.as_array());
        let (Some(tlds), Some(urls)) = (tlds, urls) else {
            continue;
        };
        let Some(url) = urls
            .iter()
            .filter_map(|u| u.as_str())
            .find(|u| u.starts_with("https://"))
        else {
            continue;
        };
        let base = if url.ends_with('/') {
            url.to_string()
        } else {
            format!("{url}/")
        };
        for tld in tlds.iter().filter_map(|t| t.as_str()) {
            table.push((tld.to_ascii_lowercase(), base.clone()));
        }
    }
    if table.is_empty() {
        return Err("bootstrap lists no HTTPS RDAP servers".to_string());
    }
    Ok(table)
}

/// The RDAP base URL for `domain`'s TLD, if the bootstrap lists one.
#[cfg(feature = "native")]
pub fn base_for_domain(table: &[(String, String)], domain: &str) -> Option<String> {
    let tld = tld_of(domain)?.to_ascii_lowercase();
    table
        .iter()
        .find(|(t, _)| *t == tld)
        .map(|(_, base)| base.clone())
}

/// The host and path of an `https://` URL.
#[cfg(feature = "native")]
pub fn host_and_path(url: &str) -> Result<(String, String), String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| format!("RDAP URL {url:?} must be https"))?;
    Ok(match rest.find('/') {
        Some(i) => (rest[..i].to_string(), rest[i..].to_string()),
        None => (rest.to_string(), "/".to_string()),
    })
}

/// The fields of an RDAP domain response that a reviewer uses (RFC 9083 §5.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RdapDomain {
    pub ldh_name: String,
    pub status: Vec<String>,
    pub registrar: Option<String>,
    pub registered: Option<String>,
    pub expires: Option<String>,
    pub last_changed: Option<String>,
    pub nameservers: Vec<String>,
}

/// Parses an RDAP domain response.
#[cfg(feature = "native")]
pub fn parse_rdap_domain(json: &str) -> Result<RdapDomain, String> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("RDAP response is not JSON: {e}"))?;
    let ldh_name = v
        .get("ldhName")
        .and_then(|n| n.as_str())
        .ok_or("RDAP response has no ldhName")?
        .to_ascii_lowercase();
    let strings = |key: &str| -> Vec<String> {
        v.get(key)
            .and_then(|a| a.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut report = RdapDomain {
        ldh_name,
        status: strings("status"),
        ..RdapDomain::default()
    };
    for event in v
        .get("events")
        .and_then(|e| e.as_array())
        .into_iter()
        .flatten()
    {
        let action = event
            .get("eventAction")
            .and_then(|a| a.as_str())
            .unwrap_or("");
        let date = event
            .get("eventDate")
            .and_then(|d| d.as_str())
            .map(str::to_string);
        let slot = match action {
            "registration" => &mut report.registered,
            "expiration" => &mut report.expires,
            "last changed" => &mut report.last_changed,
            _ => continue,
        };
        if slot.is_none() {
            *slot = date;
        }
    }
    for ns in v
        .get("nameservers")
        .and_then(|n| n.as_array())
        .into_iter()
        .flatten()
    {
        if let Some(name) = ns.get("ldhName").and_then(|n| n.as_str()) {
            report.nameservers.push(name.to_ascii_lowercase());
        }
    }
    for entity in v
        .get("entities")
        .and_then(|e| e.as_array())
        .into_iter()
        .flatten()
    {
        let is_registrar = entity
            .get("roles")
            .and_then(|r| r.as_array())
            .is_some_and(|roles| roles.iter().any(|r| r.as_str() == Some("registrar")));
        if !is_registrar || report.registrar.is_some() {
            continue;
        }
        // vcardArray is ["vcard", [[name, params, type, value], ...]]. The formatted name is "fn".
        let fields = entity
            .get("vcardArray")
            .and_then(|c| c.get(1))
            .and_then(|f| f.as_array());
        report.registrar = fields.and_then(|fields| {
            fields.iter().find_map(|field| {
                let field = field.as_array()?;
                (field.first()?.as_str()? == "fn")
                    .then(|| field.get(3)?.as_str().map(str::to_string))
                    .flatten()
            })
        });
    }
    Ok(report)
}

/// Per-host limiters, keyed by host name.
#[cfg(feature = "native")]
type Limiters = std::sync::Mutex<std::collections::HashMap<String, WindowLimiter>>;
/// The IANA bootstrap table and when it was fetched.
#[cfg(feature = "native")]
type BootstrapCache = std::sync::Mutex<Option<(Instant, Vec<(String, String)>)>>;
/// Recent RDAP answers, keyed by domain, with when each was fetched.
#[cfg(feature = "native")]
type ResultCache = std::sync::Mutex<std::collections::HashMap<String, (Instant, RdapDomain)>>;

#[cfg(feature = "native")]
static LIMITERS: std::sync::OnceLock<Limiters> = std::sync::OnceLock::new();

#[cfg(feature = "native")]
static BOOTSTRAP_CACHE: BootstrapCache = std::sync::Mutex::new(None);

#[cfg(feature = "native")]
static RESULT_CACHE: std::sync::OnceLock<ResultCache> = std::sync::OnceLock::new();

/// Waits until the host's limiter admits another request.
#[cfg(feature = "native")]
async fn wait_for_slot(host: &str) {
    let limiters = LIMITERS.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    let wait = {
        let mut map = limiters.lock().unwrap_or_else(|p| p.into_inner());
        map.entry(host.to_string())
            .or_default()
            .reserve(Instant::now(), RDAP_LIMIT, RDAP_WINDOW)
    };
    if !wait.is_zero() {
        tokio::time::sleep(wait).await;
    }
}

#[cfg(feature = "native")]
async fn bootstrap_table() -> Result<Vec<(String, String)>, String> {
    if let Some((at, table)) = BOOTSTRAP_CACHE
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
    {
        if at.elapsed() < BOOTSTRAP_TTL {
            return Ok(table.clone());
        }
    }
    wait_for_slot(RDAP_BOOTSTRAP_HOST).await;
    let r = super::dns::tls::https_request(
        RDAP_BOOTSTRAP_HOST,
        RDAP_BOOTSTRAP_PATH,
        "application/json",
    )
    .await?;
    if r.status != 200 {
        return Err(format!("IANA bootstrap returned HTTP {}", r.status));
    }
    let table = parse_bootstrap(&String::from_utf8_lossy(&r.body))?;
    *BOOTSTRAP_CACHE.lock().unwrap_or_else(|p| p.into_inner()) =
        Some((Instant::now(), table.clone()));
    Ok(table)
}

/// Looks up `domain` over RDAP. The registry is found from the IANA bootstrap, each host is held
/// to the published limit, and 429 responses are retried. Successful answers are cached for an
/// hour.
#[cfg(feature = "native")]
pub async fn rdap_domain(domain: &str) -> Result<RdapDomain, String> {
    let domain = domain.to_ascii_lowercase();
    let cache =
        RESULT_CACHE.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()));
    if let Some((at, hit)) = cache.lock().unwrap_or_else(|p| p.into_inner()).get(&domain) {
        if at.elapsed() < RESULT_TTL {
            return Ok(hit.clone());
        }
    }

    let table = bootstrap_table().await?;
    let base = base_for_domain(&table, &domain).ok_or_else(|| {
        format!(
            "the IANA bootstrap lists no RDAP server for .{}",
            tld_of(&domain).unwrap_or("")
        )
    })?;
    let (host, path) = host_and_path(&format!("{base}domain/{domain}"))?;

    let mut attempt = 0;
    let response = loop {
        wait_for_slot(&host).await;
        let r = super::dns::tls::https_request(&host, &path, "application/rdap+json").await?;
        if r.status == 429 && attempt < RDAP_MAX_RETRIES {
            let wait = r
                .header("retry-after")
                .and_then(retry_after_seconds)
                .map_or_else(|| backoff(attempt), Duration::from_secs)
                .min(Duration::from_secs(60));
            tokio::time::sleep(wait).await;
            attempt += 1;
            continue;
        }
        break r;
    };
    match response.status {
        200 => {
            let parsed = parse_rdap_domain(&String::from_utf8_lossy(&response.body))?;
            cache
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(domain, (Instant::now(), parsed.clone()));
            Ok(parsed)
        }
        404 => Err(format!(
            "{domain} is not in its registry's RDAP service (HTTP 404)"
        )),
        429 => Err(format!(
            "{host} kept answering HTTP 429 after {RDAP_MAX_RETRIES} retries"
        )),
        other => Err(format!("{host} returned HTTP {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_limiter_admits_the_limit_then_spaces_the_rest_by_the_window() {
        let t0 = Instant::now();
        let window = Duration::from_secs(10);
        let mut lim = WindowLimiter::default();
        assert_eq!(lim.reserve(t0, 2, window), Duration::ZERO);
        assert_eq!(lim.reserve(t0, 2, window), Duration::ZERO);
        // Third request in the same instant: must wait for the first admission to leave the window.
        assert_eq!(lim.reserve(t0, 2, window), Duration::from_secs(10));
        // Five seconds later the oldest admission still holds a slot until t0+10.
        assert_eq!(
            lim.reserve(t0 + Duration::from_secs(5), 2, window),
            Duration::from_secs(5)
        );
    }

    #[test]
    fn window_limiter_frees_slots_once_the_window_has_passed() {
        let t0 = Instant::now();
        let mut lim = WindowLimiter::default();
        for _ in 0..10 {
            assert_eq!(lim.reserve(t0, 10, Duration::from_secs(10)), Duration::ZERO);
        }
        assert_eq!(
            lim.reserve(t0 + Duration::from_secs(10), 10, Duration::from_secs(10)),
            Duration::ZERO,
            "the window has passed, so a new request needs no wait"
        );
    }

    #[test]
    fn retry_after_and_backoff() {
        assert_eq!(retry_after_seconds("7"), Some(7));
        assert_eq!(retry_after_seconds(" 12 "), Some(12));
        assert_eq!(retry_after_seconds("Wed, 21 Oct 2015 07:28:00 GMT"), None);
        assert_eq!(backoff(0), Duration::from_secs(1));
        assert_eq!(backoff(2), Duration::from_secs(4));
    }

    #[cfg(feature = "native")]
    #[test]
    fn bootstrap_maps_each_tld_to_its_first_https_base() {
        let json = r#"{"services":[
            [["com","net"],["https://rdap.verisign.com/com/v1/"]],
            [["org"],["http://insecure.test/","https://rdap.org/org/"]],
            [["bad"],["http://only-http.test/"]]
        ]}"#;
        let table = parse_bootstrap(json).unwrap();
        assert_eq!(
            base_for_domain(&table, "Example.COM").as_deref(),
            Some("https://rdap.verisign.com/com/v1/")
        );
        assert_eq!(
            base_for_domain(&table, "example.org").as_deref(),
            Some("https://rdap.org/org/")
        );
        assert_eq!(
            base_for_domain(&table, "example.bad"),
            None,
            "HTTP-only bases are skipped"
        );
        assert!(parse_bootstrap(r#"{"services":[]}"#).is_err());
    }

    #[cfg(feature = "native")]
    #[test]
    fn host_and_path_splits_an_https_rdap_url() {
        assert_eq!(
            host_and_path("https://rdap.org/domain/example.com").unwrap(),
            ("rdap.org".to_string(), "/domain/example.com".to_string())
        );
        assert!(host_and_path("http://rdap.org/domain/x").is_err());
    }

    #[cfg(feature = "native")]
    #[test]
    fn rdap_response_yields_dates_status_nameservers_and_registrar() {
        let json = r#"{
            "ldhName": "EXAMPLE.COM",
            "status": ["client transfer prohibited"],
            "events": [
                {"eventAction": "registration", "eventDate": "1995-08-14T04:00:00Z"},
                {"eventAction": "expiration", "eventDate": "2026-08-13T04:00:00Z"},
                {"eventAction": "last changed", "eventDate": "2025-08-14T07:00:00Z"}
            ],
            "nameservers": [{"ldhName": "A.IANA-SERVERS.NET"}, {"ldhName": "B.IANA-SERVERS.NET"}],
            "entities": [
                {"roles": ["abuse"], "vcardArray": ["vcard", [["fn", {}, "text", "Abuse Desk"]]]},
                {"roles": ["registrar"], "vcardArray": ["vcard", [
                    ["version", {}, "text", "4.0"],
                    ["fn", {}, "text", "Example Registrar, LLC"]
                ]]}
            ]
        }"#;
        let d = parse_rdap_domain(json).unwrap();
        assert_eq!(d.ldh_name, "example.com");
        assert_eq!(d.status, vec!["client transfer prohibited"]);
        assert_eq!(d.registered.as_deref(), Some("1995-08-14T04:00:00Z"));
        assert_eq!(d.expires.as_deref(), Some("2026-08-13T04:00:00Z"));
        assert_eq!(d.last_changed.as_deref(), Some("2025-08-14T07:00:00Z"));
        assert_eq!(
            d.nameservers,
            vec!["a.iana-servers.net", "b.iana-servers.net"]
        );
        assert_eq!(
            d.registrar.as_deref(),
            Some("Example Registrar, LLC"),
            "the abuse contact is not the registrar"
        );
        assert!(
            parse_rdap_domain(r#"{"status":[]}"#).is_err(),
            "no ldhName is an error"
        );
    }

    #[test]
    fn tld_of_extracts_the_last_label() {
        assert_eq!(tld_of("example.com"), Some("com"));
        assert_eq!(tld_of("example.co.uk"), Some("uk"));
        assert_eq!(tld_of(""), None);
    }

    #[test]
    fn parse_referral_finds_the_refer_line() {
        let iana = "refer:        whois.verisign-grs.com\nwhois:        whois.iana.org\n";
        assert_eq!(
            parse_referral(iana),
            Some("whois.verisign-grs.com".to_string())
        );
        assert_eq!(parse_referral("no refer line here"), None);
    }

    #[test]
    fn extract_fields_pulls_common_gtld_labels() {
        let raw = "Domain Name: EXAMPLE.COM\r\n\
                    Registrar: Example Registrar, LLC\r\n\
                    Creation Date: 1995-08-14T04:00:00Z\r\n\
                    Registry Expiry Date: 2026-08-13T04:00:00Z\r\n\
                    Domain Status: clientTransferProhibited\r\n\
                    Name Server: A.IANA-SERVERS.NET\r\n\
                    Name Server: B.IANA-SERVERS.NET\r\n";
        let report = extract_fields(raw);
        assert_eq!(report.registrar.as_deref(), Some("Example Registrar, LLC"));
        assert_eq!(
            report.creation_date.as_deref(),
            Some("1995-08-14T04:00:00Z")
        );
        assert_eq!(report.expiry_date.as_deref(), Some("2026-08-13T04:00:00Z"));
        assert_eq!(
            report.name_servers,
            vec!["A.IANA-SERVERS.NET", "B.IANA-SERVERS.NET"]
        );
        assert_eq!(report.status, vec!["clientTransferProhibited"]);
        assert_eq!(report.raw, raw);
    }

    #[test]
    fn extract_fields_on_unrecognized_format_still_keeps_raw_text() {
        let raw = "Some Registry Without: A Standard Format\nJust free text here.\n";
        let report = extract_fields(raw);
        assert_eq!(report.raw, raw);
        assert_eq!(report.registrar, None);
    }
}

#[cfg(test)]
mod public_referral_tests {
    use super::*;
    #[test]
    fn referral_is_dns_and_port_43_only() {
        assert_eq!(
            whois_server("whois.example.com:43").unwrap(),
            "whois.example.com"
        );
        assert_eq!(
            whois_server("whois.example.com").unwrap(),
            "whois.example.com"
        );
        for invalid in [
            "127.0.0.1",
            "169.254.169.254:43",
            "whois.example.com:80",
            "https://whois.example.com",
            "a@whois.example.com",
            "whois.example.com\r\nX",
            "a..com",
            "localhost",
        ] {
            assert!(whois_server(invalid).is_err(), "{invalid}");
        }
    }
}
