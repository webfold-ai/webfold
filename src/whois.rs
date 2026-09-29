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

#[cfg(feature = "native")]
use std::time::Duration;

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

#[cfg(feature = "native")]
async fn query_raw(server: &str, query: &str) -> Result<String, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    let connect = tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(server))
        .await
        .map_err(|_| format!("WHOIS: connect to {server} timed out"))?;
    let mut stream = connect.map_err(|e| format!("WHOIS: connect to {server} failed: {e}"))?;

    stream
        .write_all(format!("{query}\r\n").as_bytes())
        .await
        .map_err(|e| format!("WHOIS: write to {server} failed: {e}"))?;

    let mut buf = Vec::new();
    tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut buf))
        .await
        .map_err(|_| format!("WHOIS: read from {server} timed out"))?
        .map_err(|e| format!("WHOIS: read from {server} failed: {e}"))?;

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
/// that server directly. Falls back to querying IANA's own response directly (some ccTLD
/// referral servers don't run a queryable WHOIS service, so IANA's own record is sometimes the
/// only thing available) if no `refer:` line is found or the referred server doesn't answer.
#[cfg(feature = "native")]
pub async fn lookup(domain: &str) -> Result<WhoisReport, String> {
    let tld = tld_of(domain).ok_or_else(|| format!("WHOIS: no TLD in {domain:?}"))?;
    let iana_response = query_raw(IANA_WHOIS, tld).await?;

    let raw = match parse_referral(&iana_response) {
        Some(server) => {
            let addr = if server.contains(':') {
                server
            } else {
                format!("{server}:43")
            };
            query_raw(&addr, domain).await.unwrap_or(iana_response)
        }
        None => iana_response,
    };

    Ok(extract_fields(&raw))
}

#[cfg(test)]
mod tests {
    use super::*;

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
