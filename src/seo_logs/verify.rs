//! Checking a crawler's client IP against the operator's published ranges. No network requests:
//! the ranges come from [`super::bots::EMBEDDED_RANGES`].
//!
//! Outcomes never say "impostor": the embedded lists are partial, so an IP outside them is only
//! "not in embedded ranges". Only an IP inside an embedded range is "verified".

use super::bots::{Class, Identity, EMBEDDED_RANGES};
use std::net::IpAddr;

/// The result of checking one request's client IP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The IP is inside a range the operator publishes (as embedded here).
    Verified {
        operator: &'static str,
        range: &'static str,
    },
    /// The client claims an operator with embedded ranges, but the IP is not in them.
    NotInEmbeddedRanges { operator: &'static str },
    /// The client claims a crawler this crate has no ranges for.
    NotVerifiableOffline,
    /// The client is people, so there is nothing to verify.
    NotApplicable,
}

impl Verdict {
    /// Stable label used in reports.
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Verified { .. } => "verified",
            Verdict::NotInEmbeddedRanges { .. } => "not in embedded ranges",
            Verdict::NotVerifiableOffline => "not verifiable offline",
            Verdict::NotApplicable => "not applicable",
        }
    }
}

/// Check the client IP of a request whose user agent classified as `identity`.
pub fn verify(identity: &Identity, ip: &str) -> Verdict {
    if identity.class == Class::Human {
        return Verdict::NotApplicable;
    }
    let Some(operator) = identity.operator else {
        return Verdict::NotVerifiableOffline;
    };
    let addr: Option<IpAddr> = ip.parse().ok();
    if let Some(addr) = addr {
        for (op, range) in EMBEDDED_RANGES {
            if *op == operator && cidr_contains(range, addr) {
                return Verdict::Verified {
                    operator,
                    range,
                };
            }
        }
    }
    Verdict::NotInEmbeddedRanges { operator }
}

/// True when `addr` is inside `cidr` (`a.b.c.d/n` or an IPv6 prefix). A malformed CIDR or a
/// family mismatch is false.
pub fn cidr_contains(cidr: &str, addr: IpAddr) -> bool {
    let Some((net, prefix)) = cidr.split_once('/') else {
        return false;
    };
    let (Ok(net), Ok(prefix)) = (net.parse::<IpAddr>(), prefix.parse::<u32>()) else {
        return false;
    };
    match (net, addr) {
        (IpAddr::V4(n), IpAddr::V4(a)) if prefix <= 32 => {
            let mask = if prefix == 0 { 0 } else { u32::MAX << (32 - prefix) };
            (u32::from(n) & mask) == (u32::from(a) & mask)
        }
        (IpAddr::V6(n), IpAddr::V6(a)) if prefix <= 128 => {
            let mask = if prefix == 0 { 0 } else { u128::MAX << (128 - prefix) };
            (u128::from(n) & mask) == (u128::from(a) & mask)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::bots::classify;
    use super::*;

    #[test]
    fn a_googlebot_ip_inside_the_embedded_range_is_verified() {
        let id = classify("Mozilla/5.0 (compatible; Googlebot/2.1)");
        assert_eq!(
            verify(&id, "66.249.66.1"),
            Verdict::Verified {
                operator: "google",
                range: "66.249.64.0/19"
            }
        );
    }

    #[test]
    fn an_impostor_claiming_googlebot_is_never_verified() {
        let id = classify("Mozilla/5.0 (compatible; Googlebot/2.1)");
        let verdict = verify(&id, "203.0.113.9");
        assert_eq!(verdict, Verdict::NotInEmbeddedRanges { operator: "google" });
        assert_eq!(verdict.label(), "not in embedded ranges");
        assert_ne!(verdict.label(), "verified");
    }

    #[test]
    fn bingbot_uses_its_own_operator_ranges() {
        let id = classify("bingbot/2.0");
        assert!(matches!(verify(&id, "157.55.39.200"), Verdict::Verified { operator: "bing", .. }));
        assert_eq!(
            verify(&id, "66.249.66.1"),
            Verdict::NotInEmbeddedRanges { operator: "bing" },
            "a Google address does not verify Bingbot"
        );
    }

    #[test]
    fn operators_without_embedded_ranges_are_not_verifiable_offline() {
        let gpt = classify("GPTBot/1.2");
        assert_eq!(verify(&gpt, "20.15.240.1"), Verdict::NotVerifiableOffline);
        assert_eq!(verify(&gpt, "20.15.240.1").label(), "not verifiable offline");
        let claude = classify("ClaudeBot/1.0");
        assert_eq!(verify(&claude, "1.2.3.4"), Verdict::NotVerifiableOffline);
    }

    #[test]
    fn people_are_not_applicable() {
        let human = classify("Mozilla/5.0 (X11; Linux x86_64) Firefox/121.0");
        assert_eq!(verify(&human, "66.249.66.1"), Verdict::NotApplicable);
    }

    #[test]
    fn an_unparseable_ip_is_not_verified() {
        let id = classify("Googlebot/2.1");
        assert_eq!(verify(&id, "not-an-ip"), Verdict::NotInEmbeddedRanges { operator: "google" });
    }

    #[test]
    fn cidr_containment_handles_edges_families_and_bad_input() {
        let v4: IpAddr = "66.249.95.255".parse().unwrap();
        assert!(cidr_contains("66.249.64.0/19", v4));
        let outside: IpAddr = "66.249.96.0".parse().unwrap();
        assert!(!cidr_contains("66.249.64.0/19", outside));
        assert!(cidr_contains("0.0.0.0/0", outside));
        let v6: IpAddr = "2001:db8::5".parse().unwrap();
        assert!(cidr_contains("2001:db8::/32", v6));
        assert!(!cidr_contains("2001:db9::/32", v6));
        assert!(!cidr_contains("66.249.64.0/19", v6), "family mismatch");
        assert!(!cidr_contains("66.249.64.0", v4), "no prefix");
        assert!(!cidr_contains("66.249.64.0/33", v4), "prefix too long");
        assert!(!cidr_contains("nonsense/8", v4));
    }
}
