//! TLS certificate and protocol checks, read from the handshake facts in `probes.net.tls`.
//! The facts are empty when the audit ran offline or the handshake failed, and then nothing is
//! reported.

use super::*;

/// Certificates that expire within this many days are warned about.
const EXPIRY_WARN_DAYS: i64 = 30;

/// Site-level TLS checks: validity, host match, expiry, and the negotiated protocol version.
pub(super) fn tls_findings(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    let Some(tls) = inputs.probes.net.tls.as_ref() else {
        return out;
    };
    if !tls.verified {
        let why = tls
            .verify_error
            .as_deref()
            .unwrap_or("verification failed without a reason");
        out.push(finding(
            "security",
            "SECURITY_TLS_CERTIFICATE",
            SignalSeverity::Fail,
            format!(
                "TLS certificate does not verify against the system trust store: {}",
                short(why, MESSAGE_VALUE_CHARS)
            ),
            None,
            true,
        ));
    }
    if !tls.hostname_matches {
        out.push(finding(
            "security",
            "SECURITY_TLS_CERTIFICATE",
            SignalSeverity::Fail,
            "TLS certificate does not cover the site's hostname",
            None,
            true,
        ));
    }
    match tls.days_until_expiry {
        Some(days) if days < 0 => out.push(finding(
            "security",
            "SECURITY_TLS_CERTIFICATE",
            SignalSeverity::Fail,
            format!("TLS certificate expired {} day(s) ago", -days),
            None,
            true,
        )),
        Some(days) if days <= EXPIRY_WARN_DAYS => out.push(finding(
            "security",
            "SECURITY_TLS_CERTIFICATE",
            SignalSeverity::Warn,
            format!(
                "TLS certificate expires in {days} day(s) (warning threshold {EXPIRY_WARN_DAYS})"
            ),
            None,
            true,
        )),
        _ => {}
    }
    if let Some(protocol) = tls.protocol.as_deref().filter(|p| below_tls12(p)) {
        out.push(finding(
            "security",
            "SECURITY_TLS_PROTOCOL",
            SignalSeverity::Fail,
            format!(
                "Negotiated protocol {} is below TLS 1.2 (only the version this handshake negotiated was observed)",
                short(protocol, 32)
            ),
            None,
            true,
        ));
    }
    out
}

/// True for SSL and for TLS 1.0 and 1.1, the versions below the TLS 1.2 floor.
pub(super) fn below_tls12(protocol: &str) -> bool {
    let lower = protocol.trim().to_ascii_lowercase();
    if lower.starts_with("ssl") {
        return true;
    }
    let version = lower
        .strip_prefix("tlsv")
        .or_else(|| lower.strip_prefix("tls "))
        .or_else(|| lower.strip_prefix("tls"));
    match version.map(str::parse::<f64>) {
        Some(Ok(v)) => v < 1.2,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_probe::net::{NetFacts, TlsFacts};
    use crate::seo_rules::Probes;

    fn tls(days: Option<i64>, verified: bool, protocol: &str) -> TlsFacts {
        TlsFacts {
            verified,
            verify_error: (!verified).then(|| "certificate expired".to_string()),
            subject_cn: None,
            issuer_cn: None,
            not_before: None,
            not_after: None,
            days_until_expiry: days,
            san_dns_names: Vec::new(),
            chain_len: 2,
            protocol: Some(protocol.to_string()),
            alpn: Some("h2".to_string()),
            hostname_matches: true,
        }
    }

    fn run(t: TlsFacts) -> Vec<Finding> {
        let inputs = SiteInputs {
            probes: Probes {
                net: NetFacts {
                    tls: Some(t),
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        tls_findings(&inputs)
    }

    #[test]
    fn healthy_certificate_is_silent() {
        assert!(run(tls(Some(200), true, "TLSv1.3")).is_empty());
    }

    #[test]
    fn expiring_certificate_warns_and_expired_fails() {
        let warn = run(tls(Some(12), true, "TLSv1.3"));
        assert_eq!(warn.len(), 1);
        assert_eq!(warn[0].severity, SignalSeverity::Warn);
        let fail = run(tls(Some(-3), true, "TLSv1.3"));
        assert_eq!(fail[0].severity, SignalSeverity::Fail);
        assert!(fail[0].message.contains("expired 3 day(s) ago"));
    }

    #[test]
    fn unverified_chain_fails() {
        let f = run(tls(Some(100), false, "TLSv1.3"));
        assert!(f
            .iter()
            .any(|x| x.code == "SECURITY_TLS_CERTIFICATE" && x.severity == SignalSeverity::Fail));
    }

    #[test]
    fn protocol_below_tls12_fails() {
        assert!(below_tls12("TLSv1.1"));
        assert!(below_tls12("TLSv1.0"));
        assert!(below_tls12("SSLv3"));
        assert!(!below_tls12("TLSv1.2"));
        assert!(!below_tls12("TLSv1.3"));
        let f = run(tls(Some(100), true, "TLSv1.0"));
        assert_eq!(f[0].code, "SECURITY_TLS_PROTOCOL");
    }

    #[test]
    fn no_facts_is_silent() {
        assert!(tls_findings(&SiteInputs::default()).is_empty());
    }
}
