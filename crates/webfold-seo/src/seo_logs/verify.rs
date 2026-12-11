//! Checking a crawler's client IP against published IP ranges that the user supplies.
//!
//! This crate embeds no ranges. The user gives one JSON range file per crawler with
//! `--bot-ranges NAME=FILE`; operators publish these files for verifying their crawlers. The
//! file shape is `{"prefixes":[{"ipv4Prefix":"a.b.c.d/n"},{"ipv6Prefix":"x::/n"}]}`.
//!
//! Outcomes never say "impostor": a published list may not be complete, so an IP outside it is
//! only "outside published ranges". Only an IP inside a supplied range is "verified".

use super::bots::{Class, Identity};
use serde_json::Value;
use std::collections::BTreeMap;
use std::net::IpAddr;

/// One CIDR block, IPv4 or IPv6.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    net: IpAddr,
    prefix: u8,
}

impl Cidr {
    /// Parse `addr/prefix`. None for a bare address, a prefix past the family's width, or junk.
    pub fn parse(text: &str) -> Option<Cidr> {
        let (addr, prefix) = text.trim().split_once('/')?;
        let net: IpAddr = addr.trim().parse().ok()?;
        let prefix: u8 = prefix.trim().parse().ok()?;
        let width = if net.is_ipv4() { 32 } else { 128 };
        (prefix <= width).then_some(Cidr { net, prefix })
    }

    /// True when `addr` is inside this block. A different address family is never inside.
    pub fn contains(&self, addr: IpAddr) -> bool {
        match (self.net, addr) {
            (IpAddr::V4(n), IpAddr::V4(a)) => {
                let mask = if self.prefix == 0 {
                    0
                } else {
                    u32::MAX << (32 - self.prefix)
                };
                (u32::from(n) & mask) == (u32::from(a) & mask)
            }
            (IpAddr::V6(n), IpAddr::V6(a)) => {
                let mask = if self.prefix == 0 {
                    0
                } else {
                    u128::MAX << (128 - self.prefix)
                };
                (u128::from(n) & mask) == (u128::from(a) & mask)
            }
            _ => false,
        }
    }
}

/// Read a published range file. Every prefix must be an `ipv4Prefix` or `ipv6Prefix` that
/// parses; an empty list is an error, so a wrong file cannot verify nothing silently.
pub fn parse_range_file(text: &str) -> Result<Vec<Cidr>, String> {
    let doc: Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    let prefixes = doc
        .get("prefixes")
        .and_then(Value::as_array)
        .ok_or("no \"prefixes\" array")?;
    let mut out = Vec::with_capacity(prefixes.len());
    for entry in prefixes {
        let raw = entry
            .get("ipv4Prefix")
            .or_else(|| entry.get("ipv6Prefix"))
            .and_then(Value::as_str)
            .ok_or("a prefix entry has neither \"ipv4Prefix\" nor \"ipv6Prefix\"")?;
        let cidr = Cidr::parse(raw).ok_or_else(|| format!("not a CIDR block: {raw:?}"))?;
        out.push(cidr);
    }
    if out.is_empty() {
        return Err("the \"prefixes\" array is empty".to_string());
    }
    Ok(out)
}

/// Supplied ranges, keyed by crawler name (lowercase, as the user typed it).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RangeSet {
    by_bot: BTreeMap<String, Vec<Cidr>>,
}

impl RangeSet {
    pub fn insert(&mut self, bot: &str, cidrs: Vec<Cidr>) {
        self.by_bot.insert(bot.trim().to_ascii_lowercase(), cidrs);
    }

    /// The ranges for a crawler name, matched case-insensitively.
    pub fn get(&self, bot: &str) -> Option<&[Cidr]> {
        self.by_bot
            .get(&bot.trim().to_ascii_lowercase())
            .map(Vec::as_slice)
    }

    pub fn is_empty(&self) -> bool {
        self.by_bot.is_empty()
    }
}

/// The result of checking one request's client IP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The IP is inside a supplied range for this crawler.
    Verified,
    /// A range file was supplied for this crawler, but the IP is not in it.
    OutsidePublished,
    /// No range file was supplied for this crawler.
    NoRangeFile,
    /// The client is people, so there is nothing to verify.
    NotApplicable,
}

impl Verdict {
    /// Stable label used in reports.
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Verified => "verified",
            Verdict::OutsidePublished => "outside published ranges",
            Verdict::NoRangeFile => "not verifiable (no range file given)",
            Verdict::NotApplicable => "not applicable",
        }
    }
}

/// Check the client IP of a request whose user agent classified as `identity`.
pub fn verify(identity: &Identity, ip: &str, ranges: &RangeSet) -> Verdict {
    if identity.class == Class::Human {
        return Verdict::NotApplicable;
    }
    let Some(cidrs) = ranges.get(identity.name) else {
        return Verdict::NoRangeFile;
    };
    let inside = ip
        .parse::<IpAddr>()
        .is_ok_and(|addr| cidrs.iter().any(|c| c.contains(addr)));
    if inside {
        Verdict::Verified
    } else {
        Verdict::OutsidePublished
    }
}

#[cfg(test)]
mod tests {
    use super::super::bots::classify;
    use super::*;

    const GOOGLE_RANGES: &str = r#"{"creationTime":"2026-01-01T00:00:00","prefixes":[
        {"ipv4Prefix":"66.249.64.0/19"},
        {"ipv6Prefix":"2001:4860:4801::/48"}]}"#;

    fn googlebot_ranges() -> RangeSet {
        let mut set = RangeSet::default();
        set.insert(
            "Googlebot",
            parse_range_file(GOOGLE_RANGES).expect("fixture parses"),
        );
        set
    }

    #[test]
    fn an_ipv4_googlebot_address_inside_the_file_is_verified() {
        let id = classify("Mozilla/5.0 (compatible; Googlebot/2.1)");
        assert_eq!(
            verify(&id, "66.249.66.1", &googlebot_ranges()),
            Verdict::Verified
        );
    }

    #[test]
    fn an_ipv4_impostor_claiming_googlebot_is_outside_published_ranges() {
        let id = classify("Mozilla/5.0 (compatible; Googlebot/2.1)");
        let verdict = verify(&id, "203.0.113.9", &googlebot_ranges());
        assert_eq!(verdict, Verdict::OutsidePublished);
        assert_eq!(verdict.label(), "outside published ranges");
        assert_ne!(verdict.label(), "verified");
    }

    #[test]
    fn an_ipv6_address_inside_the_file_is_verified_and_an_impostor_is_not() {
        let id = classify("Googlebot/2.1");
        let ranges = googlebot_ranges();
        assert_eq!(
            verify(&id, "2001:4860:4801:1::5", &ranges),
            Verdict::Verified
        );
        assert_eq!(
            verify(&id, "2001:4860:4802::5", &ranges),
            Verdict::OutsidePublished
        );
        assert_eq!(
            verify(&id, "2001:db8::1", &ranges),
            Verdict::OutsidePublished,
            "an IPv6 client is not matched by IPv4 ranges"
        );
    }

    #[test]
    fn a_crawler_without_a_range_file_is_not_verifiable() {
        let gpt = classify("GPTBot/1.2");
        let ranges = googlebot_ranges();
        assert_eq!(verify(&gpt, "20.15.240.1", &ranges), Verdict::NoRangeFile);
        assert_eq!(
            verify(&gpt, "20.15.240.1", &ranges).label(),
            "not verifiable (no range file given)"
        );
        let bing = classify("bingbot/2.0");
        assert_eq!(
            verify(&bing, "66.249.66.1", &ranges),
            Verdict::NoRangeFile,
            "a Google range file does not verify Bingbot"
        );
    }

    #[test]
    fn range_names_match_the_crawler_name_case_insensitively() {
        let mut set = RangeSet::default();
        set.insert("googlebot", vec![Cidr::parse("10.0.0.0/8").unwrap()]);
        let id = classify("Googlebot/2.1");
        assert_eq!(verify(&id, "10.1.2.3", &set), Verdict::Verified);
        assert!(set.get("GOOGLEBOT").is_some());
        assert!(set.get("bingbot").is_none());
    }

    #[test]
    fn people_are_not_applicable() {
        let human = classify("Mozilla/5.0 (X11; Linux x86_64) Firefox/121.0");
        assert_eq!(
            verify(&human, "66.249.66.1", &googlebot_ranges()),
            Verdict::NotApplicable
        );
    }

    #[test]
    fn an_unparseable_ip_is_outside_published_ranges() {
        let id = classify("Googlebot/2.1");
        assert_eq!(
            verify(&id, "not-an-ip", &googlebot_ranges()),
            Verdict::OutsidePublished
        );
    }

    #[test]
    fn range_files_must_be_well_formed() {
        assert!(parse_range_file("not json")
            .unwrap_err()
            .starts_with("not JSON"));
        assert_eq!(
            parse_range_file(r#"{"x":1}"#).unwrap_err(),
            "no \"prefixes\" array"
        );
        assert!(parse_range_file(r#"{"prefixes":[]}"#)
            .unwrap_err()
            .contains("is empty"));
        assert!(parse_range_file(r#"{"prefixes":[{"ipv4":"1.2.3.0/24"}]}"#)
            .unwrap_err()
            .contains("neither"));
        assert!(
            parse_range_file(r#"{"prefixes":[{"ipv4Prefix":"1.2.3.4"}]}"#)
                .unwrap_err()
                .contains("not a CIDR block")
        );
        assert!(parse_range_file(r#"{"prefixes":[{"ipv4Prefix":"1.2.3.0/33"}]}"#).is_err());
        let ok = parse_range_file(
            r#"{"prefixes":[{"ipv4Prefix":"1.2.3.0/24"},{"ipv6Prefix":"::1/128"}]}"#,
        )
        .unwrap();
        assert_eq!(ok.len(), 2);
    }

    #[test]
    fn cidr_containment_handles_edges_families_and_zero_prefix() {
        let v4: IpAddr = "66.249.95.255".parse().unwrap();
        assert!(Cidr::parse("66.249.64.0/19").unwrap().contains(v4));
        let outside: IpAddr = "66.249.96.0".parse().unwrap();
        assert!(!Cidr::parse("66.249.64.0/19").unwrap().contains(outside));
        assert!(Cidr::parse("0.0.0.0/0").unwrap().contains(outside));
        let v6: IpAddr = "2001:db8::5".parse().unwrap();
        assert!(Cidr::parse("2001:db8::/32").unwrap().contains(v6));
        assert!(
            !Cidr::parse("2001:db8::/32").unwrap().contains(v4),
            "family mismatch"
        );
    }
}
