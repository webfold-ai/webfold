//! Date parsing for sitemap `lastmod` values and page dates. No external crate: W3C datetime
//! (the sitemap protocol's format), RFC 1123 (the HTTP `Last-Modified` format), and the
//! `dateModified` lookup inside JSON-LD. Instants are whole Unix seconds in UTC.

use serde_json::Value;

/// Parse a W3C datetime (`YYYY`, `YYYY-MM`, `YYYY-MM-DD`, optionally followed by
/// `THH:MM[:SS[.frac]]` and a timezone).
///
/// `strict` is the sitemap rule: a time must carry a timezone (`Z` or `±HH:MM`).
/// Lenient mode also accepts a missing timezone (read as UTC), `±HHMM` and `±HH`, because
/// page dates in JSON-LD are often written that way.
pub(super) fn parse_w3c(text: &str, strict: bool) -> Option<i64> {
    let text = text.trim();
    let (date, time) = match text.find('T') {
        Some(i) => (&text[..i], Some(&text[i + 1..])),
        None => (text, None),
    };
    let mut parts = date.split('-');
    let year = digits(parts.next()?, 4)?;
    let month = match parts.next() {
        Some(m) => digits(m, 2)?,
        None => 1,
    };
    let day = match parts.next() {
        Some(d) => digits(d, 2)?,
        None => 1,
    };
    if parts.next().is_some() || !(1..=12).contains(&month) {
        return None;
    }
    if !(1..=days_in_month(year, month)).contains(&day) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let Some(time) = time else {
        return Some(days * 86_400);
    };
    let (clock, zone) = split_zone(time);
    if zone.is_none() && strict {
        return None;
    }
    let mut hms = clock.split(':');
    let hour = digits(hms.next()?, 2)?;
    let minute = digits(hms.next()?, 2)?;
    let mut second = 0;
    let mut fraction_ok = true;
    if let Some(s) = hms.next() {
        let (whole, frac) = match s.split_once('.') {
            Some((w, f)) => (w, Some(f)),
            None => (s, None),
        };
        second = digits(whole, 2)?;
        if let Some(f) = frac {
            fraction_ok = !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit());
        }
    }
    if hms.next().is_some() || !fraction_ok {
        return None;
    }
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let offset = match zone {
        None | Some("Z") | Some("z") => 0,
        Some(z) => zone_offset(z, strict)?,
    };
    Some(days * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

/// Split `HH:MM:SS.f+01:00` into the clock part and the zone part (when present).
fn split_zone(time: &str) -> (&str, Option<&str>) {
    if let Some(i) = time.find(['Z', 'z']) {
        return (&time[..i], Some(&time[i..]));
    }
    match time.rfind(['+', '-']) {
        Some(i) if i > 0 => (&time[..i], Some(&time[i..])),
        _ => (time, None),
    }
}

/// Seconds east of UTC for `±HH:MM`. In lenient mode `±HHMM` and `±HH` are also accepted.
fn zone_offset(zone: &str, strict: bool) -> Option<i64> {
    if !zone.is_ascii() {
        return None;
    }
    let sign = match zone.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let body = &zone[1..];
    let (hh, mm) = match body.split_once(':') {
        Some((h, m)) => (digits(h, 2)?, digits(m, 2)?),
        None if strict => return None,
        None if body.len() == 4 => (digits(body.get(..2)?, 2)?, digits(body.get(2..)?, 2)?),
        None => (digits(body, 2)?, 0),
    };
    if hh > 23 || mm > 59 {
        return None;
    }
    Some(sign * (hh * 3600 + mm * 60))
}

/// Parse an RFC 1123 date as used by `Last-Modified`, for example
/// `Tue, 15 Nov 1994 08:12:31 GMT`. The weekday is optional.
pub(super) fn parse_rfc1123(text: &str) -> Option<i64> {
    let mut parts: Vec<&str> = text.split_whitespace().collect();
    if parts.len() == 6 {
        parts.remove(0);
    }
    if parts.len() != 5 || parts.get(4).copied() != Some("GMT") {
        return None;
    }
    let day = digits(parts[0], 2)?;
    let month = MONTHS
        .iter()
        .position(|m| m.eq_ignore_ascii_case(parts[1]))? as i64
        + 1;
    let year = digits(parts[2], 4)?;
    let mut hms = parts[3].split(':');
    let hour = digits(hms.next()?, 2)?;
    let minute = digits(hms.next()?, 2)?;
    let second = digits(hms.next()?, 2)?;
    if hms.next().is_some() || hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    if !(1..=days_in_month(year, month)).contains(&day) {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second)
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The `dateModified` string of a JSON-LD document, searched through objects, arrays and
/// `@graph` to a fixed depth and node budget. `None` when the JSON does not parse or holds none.
pub(super) fn json_ld_date_modified(raw: &str) -> Option<String> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let mut budget = 512usize;
    find_date_modified(&value, 0, &mut budget)
}

fn find_date_modified(value: &Value, depth: usize, budget: &mut usize) -> Option<String> {
    if depth > 8 || *budget == 0 {
        return None;
    }
    *budget -= 1;
    match value {
        Value::Object(map) => {
            if let Some(Value::String(s)) = map.get("dateModified") {
                return Some(s.clone());
            }
            map.values()
                .find_map(|v| find_date_modified(v, depth + 1, budget))
        }
        Value::Array(items) => items
            .iter()
            .find_map(|v| find_date_modified(v, depth + 1, budget)),
        _ => None,
    }
}

/// The current time in Unix seconds; 0 if the clock is before the epoch.
pub(super) fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Exactly `n` ASCII digits, as a number.
fn digits(s: &str, n: usize) -> Option<i64> {
    if s.len() != n || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date (H. Hinnant's algorithm).
pub(super) fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_and_known_dates() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 951_868_800 / 86_400);
        assert_eq!(parse_w3c("2000-03-01T00:00:00Z", true), Some(951_868_800));
    }

    #[test]
    fn w3c_forms_and_strictness() {
        assert!(parse_w3c("2024", true).is_some());
        assert!(parse_w3c("2024-05", true).is_some());
        assert!(parse_w3c("2024-05-17", true).is_some());
        assert_eq!(
            parse_w3c("2024-05-17T10:00:00+02:00", true),
            parse_w3c("2024-05-17T08:00:00Z", true)
        );
        assert!(parse_w3c("2024-05-17T10:00:00.123Z", true).is_some());
        // a time without a zone is invalid for sitemaps, but read as UTC for page dates
        assert!(parse_w3c("2024-05-17T10:00:00", true).is_none());
        assert!(parse_w3c("2024-05-17T10:00:00", false).is_some());
        assert!(parse_w3c("2024-05-17T10:00:00+0000", false).is_some());
    }

    #[test]
    fn invalid_dates_are_rejected() {
        assert!(parse_w3c("2020-13-01", true).is_none());
        assert!(parse_w3c("2021-02-29", true).is_none());
        assert!(parse_w3c("2024-02-29", true).is_some());
        assert!(parse_w3c("2020-01-01T25:00:00Z", true).is_none());
        assert!(parse_w3c("yesterday", true).is_none());
        assert!(parse_w3c("", true).is_none());
        assert!(parse_w3c("2020-01-01T10:00:00+25:00", true).is_none());
        // strict sitemaps accept only Z or +HH:MM; lenient page dates also take the short forms
        assert!(parse_w3c("2024-05-17T10:00:00+0200", true).is_none());
        assert!(parse_w3c("2024-05-17T10:00:00+02", true).is_none());
        assert!(parse_w3c("2024-05-17T10:00:00+0200", false).is_some());
        assert!(parse_w3c("2024-05-17T10:00:00+02", false).is_some());
        // non-ASCII after the sign must not panic
        assert!(parse_w3c("2024-01-01T10:00+1\u{e9}2", false).is_none());
        assert!(parse_w3c("2024-01-01T10:00+\u{1F600}", false).is_none());
        assert!(parse_w3c("2024-01-01T10:00+\u{e9}\u{e9}", false).is_none());
    }

    #[test]
    fn rfc1123_dates() {
        assert_eq!(
            parse_rfc1123("Tue, 15 Nov 1994 08:12:31 GMT"),
            Some(784_887_151)
        );
        assert_eq!(parse_rfc1123("15 Nov 1994 08:12:31 GMT"), Some(784_887_151));
        assert!(parse_rfc1123("Tue, 31 Nov 1994 08:12:31 GMT").is_none());
        assert!(parse_rfc1123("Tue, 15 Foo 1994 08:12:31 GMT").is_none());
        assert!(parse_rfc1123("2024-01-01").is_none());
    }

    #[test]
    fn json_ld_date_modified_is_found_in_graph() {
        let raw = r#"{"@context":"https://schema.org","@graph":[{"@type":"WebPage"},{"@type":"Article","dateModified":"2024-01-11"}]}"#;
        assert_eq!(json_ld_date_modified(raw).as_deref(), Some("2024-01-11"));
        assert!(json_ld_date_modified(r#"{"@type":"Organization"}"#).is_none());
        assert!(json_ld_date_modified("not json").is_none());
    }
}
