//! Maps the TLS report from `crate::ssl_chain` onto the `TlsFacts` the collector publishes, and
//! holds the date and hostname arithmetic that mapping needs. No trust decision is made here:
//! `verified` and `verify_error` are copied from the rustls-backed check.

use super::TlsFacts;
use crate::ssl_chain::SslChainReport;

const SECONDS_PER_DAY: i64 = 86_400;

/// Builds the published TLS facts from a handshake report. `now_unix` is the clock the expiry
/// count is measured against, passed in so the mapping is deterministic in tests.
pub(super) fn facts_from_report(host: &str, report: SslChainReport, now_unix: i64) -> TlsFacts {
    let days_until_expiry = report
        .not_after
        .as_deref()
        .and_then(parse_utc_iso)
        .map(|expiry| (expiry - now_unix).div_euclid(SECONDS_PER_DAY));
    let hostname_matches = if report.san_dns_names.is_empty() {
        report
            .subject_cn
            .as_deref()
            .is_some_and(|cn| name_matches(cn, host))
    } else {
        report
            .san_dns_names
            .iter()
            .any(|name| name_matches(name, host))
    };
    TlsFacts {
        verified: report.verified,
        verify_error: report.verify_error,
        subject_cn: report.subject_cn,
        issuer_cn: report.issuer_cn,
        not_before: report.not_before,
        not_after: report.not_after,
        days_until_expiry,
        san_dns_names: report.san_dns_names,
        chain_len: report.chain_len,
        protocol: report.protocol,
        alpn: report.alpn,
        hostname_matches,
    }
}

/// Whether a certificate name (possibly a `*.` wildcard covering exactly one label) matches the
/// host. Comparison is case-insensitive.
pub(super) fn name_matches(pattern: &str, host: &str) -> bool {
    let pattern = pattern.to_ascii_lowercase();
    let host = host.to_ascii_lowercase();
    match pattern.strip_prefix("*.") {
        Some(suffix) => host
            .strip_suffix(suffix)
            .and_then(|label| label.strip_suffix('.'))
            .is_some_and(|label| !label.is_empty() && !label.contains('.')),
        None => pattern == host,
    }
}

/// Parses the `YYYY-MM-DDTHH:MM:SSZ` form `ssl_chain` normalises certificate times to, into Unix
/// seconds. Returns `None` for any other shape.
pub(super) fn parse_utc_iso(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() != 20 || bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' {
        return None;
    }
    let year: i64 = text.get(0..4)?.parse().ok()?;
    let month: i64 = text.get(5..7)?.parse().ok()?;
    let day: i64 = text.get(8..10)?.parse().ok()?;
    let hour: i64 = text.get(11..13)?.parse().ok()?;
    let minute: i64 = text.get(14..16)?.parse().ok()?;
    let second: i64 = text.get(17..19)?.parse().ok()?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    Some(days_from_civil(year, month, day) * SECONDS_PER_DAY + hour * 3600 + minute * 60 + second)
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The current time in Unix seconds, or 0 when the system clock is before the epoch.
pub(super) fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_certificate_time_and_counts_days() {
        assert_eq!(parse_utc_iso("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_utc_iso("2027-06-15T12:30:45Z"), Some(1_813_062_645));
        assert_eq!(parse_utc_iso("not a time"), None);
        let report = SslChainReport {
            verified: true,
            not_after: Some("2027-06-15T12:30:45Z".to_string()),
            ..Default::default()
        };
        let facts = facts_from_report(
            "example.test",
            report,
            1_813_062_645 - 3 * SECONDS_PER_DAY - 1,
        );
        assert_eq!(facts.days_until_expiry, Some(3));
    }

    #[test]
    fn expired_certificate_has_negative_days() {
        let report = SslChainReport {
            not_after: Some("2020-01-01T00:00:00Z".to_string()),
            ..Default::default()
        };
        let facts = facts_from_report(
            "example.test",
            report,
            parse_utc_iso("2020-01-03T00:00:00Z").unwrap(),
        );
        assert_eq!(facts.days_until_expiry, Some(-2));
    }

    #[test]
    fn hostname_matching_honours_single_label_wildcards() {
        assert!(name_matches("*.example.test", "www.example.test"));
        assert!(!name_matches("*.example.test", "example.test"));
        assert!(!name_matches("*.example.test", "a.b.example.test"));
        assert!(name_matches("Example.TEST", "example.test"));
    }

    #[test]
    fn hostname_falls_back_to_common_name_without_san() {
        let report = SslChainReport {
            subject_cn: Some("example.test".to_string()),
            ..Default::default()
        };
        assert!(facts_from_report("example.test", report, 0).hostname_matches);
    }
}
