// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Std-only parser for the three HTTP-date forms of RFC 9110 section 5.6.7:
//!
//! - IMF-fixdate: `Sun, 06 Nov 1994 08:49:37 GMT` (the preferred form),
//! - obsolete RFC 850: `Sunday, 06-Nov-94 08:49:37 GMT`, whose two-digit year is
//!   resolved against the clock: a year more than 50 years in the future is the most
//!   recent past year with those digits,
//! - obsolete asctime: `Sun Nov  6 08:49:37 1994`, which carries no zone.
//!
//! Moli used the `httpdate` crate for all three. [`parse_http_date_unix_ms`] accepts
//! all three; any other shape, an out-of-range field, a weekday that does not name a
//! day, or a date before 1970 yields `None`. `Expires`, `Date` and `Last-Modified` are
//! read through this parser, so an obsolete `Expires` in the past makes an entry stale,
//! and an obsolete `Date` contributes to the apparent age. `Last-Modified` is not read
//! for freshness (the cache has no heuristic lifetime); it is sent back as `If-Modified-Since`.

use super::time::unix_now_ms;

const WEEKDAYS_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const WEEKDAYS_LONG: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MILLIS_PER_DAY: u64 = 86_400_000;

/// Parses any of the three HTTP-date forms into Unix milliseconds, resolving an
/// RFC 850 two-digit year against the current clock.
pub(crate) fn parse_http_date_unix_ms(value: &str) -> Option<u64> {
    parse_http_date_at(value, unix_now_ms())
}

/// [`parse_http_date_unix_ms`] with the clock supplied, so the two-digit-year window
/// is testable.
pub(crate) fn parse_http_date_at(value: &str, now_ms: u64) -> Option<u64> {
    parse_imf_fixdate_unix_ms(value)
        .or_else(|| parse_rfc850_date_unix_ms(value, now_ms))
        .or_else(|| parse_asctime_unix_ms(value))
}

/// Parses an IMF-fixdate into Unix milliseconds. Returns `None` for any other
/// shape, for out-of-range fields, and for dates before 1970.
pub(crate) fn parse_imf_fixdate_unix_ms(value: &str) -> Option<u64> {
    let mut parts = value.trim().split_ascii_whitespace();
    let weekday = parts.next()?.strip_suffix(',')?;
    let day = number(parts.next()?, 1, 2)?;
    let month = month_number(parts.next()?)?;
    let year = i64::from(number(parts.next()?, 4, 4)?);
    let time = parts.next()?;
    if parts.next()? != "GMT" || parts.next().is_some() {
        return None;
    }
    if !WEEKDAYS_SHORT.contains(&weekday) {
        return None;
    }
    unix_ms_from_fields(year, month, day, time)
}

/// Parses an obsolete RFC 850 date. The two-digit year is resolved against `now_ms`.
fn parse_rfc850_date_unix_ms(value: &str, now_ms: u64) -> Option<u64> {
    let mut parts = value.trim().split_ascii_whitespace();
    let weekday = parts.next()?.strip_suffix(',')?;
    let mut date = parts.next()?.split('-');
    let day = number(date.next()?, 1, 2)?;
    let month = month_number(date.next()?)?;
    let year = rfc850_year(number(date.next()?, 2, 2)?, now_ms);
    if date.next().is_some() {
        return None;
    }
    let time = parts.next()?;
    if parts.next()? != "GMT" || parts.next().is_some() {
        return None;
    }
    if !WEEKDAYS_LONG.contains(&weekday) {
        return None;
    }
    unix_ms_from_fields(year, month, day, time)
}

/// Parses an obsolete asctime date, which has no zone and a four-digit year.
fn parse_asctime_unix_ms(value: &str) -> Option<u64> {
    let mut parts = value.trim().split_ascii_whitespace();
    let weekday = parts.next()?;
    let month = month_number(parts.next()?)?;
    let day = number(parts.next()?, 1, 2)?;
    let time = parts.next()?;
    let year = i64::from(number(parts.next()?, 4, 4)?);
    if parts.next().is_some() || !WEEKDAYS_SHORT.contains(&weekday) {
        return None;
    }
    unix_ms_from_fields(year, month, day, time)
}

/// RFC 9110 5.6.7: a two-digit year that would read as more than 50 years in the
/// future is the most recent past year with the same last two digits.
fn rfc850_year(two_digits: u32, now_ms: u64) -> i64 {
    let now_year = civil_year_from_days((now_ms / MILLIS_PER_DAY) as i64);
    let century = now_year - now_year % 100;
    let year = century + i64::from(two_digits);
    if year > now_year + 50 {
        year - 100
    } else {
        year
    }
}

/// A decimal field of `min_len..=max_len` ASCII digits.
fn number(text: &str, min_len: usize, max_len: usize) -> Option<u32> {
    if !(min_len..=max_len).contains(&text.len()) || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Validates the calendar fields and the `hh:mm:ss` time, then converts to Unix
/// milliseconds. Returns `None` before 1970.
fn unix_ms_from_fields(year: i64, month: u32, day: u32, time: &str) -> Option<u64> {
    let mut hms = time.split(':');
    let hour = number(hms.next()?, 1, 2)?;
    let minute = number(hms.next()?, 1, 2)?;
    let second = number(hms.next()?, 1, 2)?;
    if hms.next().is_some() {
        return None;
    }
    if hour > 23 || minute > 59 || second > 60 || day == 0 || day > days_in_month(year, month) {
        return None;
    }

    let days = days_from_civil(year, month, day);
    let seconds = days
        .checked_mul(86_400)?
        .checked_add(i64::from(hour) * 3_600 + i64::from(minute) * 60 + i64::from(second))?;
    u64::try_from(seconds).ok()?.checked_mul(1_000)
}

fn month_number(name: &str) -> Option<u32> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    MONTHS
        .iter()
        .position(|month| *month == name)
        .map(|index| index as u32 + 1)
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        2 if is_leap_year(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's
/// `days_from_civil`).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let year_of_era = y - era * 400;
    let m = i64::from(month);
    let day_of_year = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

/// The calendar year containing `days` since 1970-01-01 (Howard Hinnant's
/// `civil_from_days`, year only).
fn civil_year_from_days(days: i64) -> i64 {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let year = year_of_era + era * 400;
    if month_index >= 10 {
        year + 1
    } else {
        year
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-10-14T00:00:00Z, the date the workflow runs under.
    const NOW_MS: u64 = 1_791_936_000_000;
    /// RFC 9110 5.6.7's example instant, Sunday 6 November 1994 08:49:37 GMT.
    const RFC_EXAMPLE_MS: u64 = 784_111_777_000;

    #[test]
    fn parses_imf_fixdate_examples() {
        // RFC 9110 example date.
        assert_eq!(
            parse_imf_fixdate_unix_ms("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some(784_111_777_000)
        );
        assert_eq!(
            parse_imf_fixdate_unix_ms("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(1_445_412_480_000)
        );
        assert_eq!(
            parse_imf_fixdate_unix_ms("Thu, 01 Jan 1970 00:00:00 GMT"),
            Some(0)
        );
    }

    #[test]
    fn rejects_non_imf_fixdate_shapes() {
        assert_eq!(parse_imf_fixdate_unix_ms("not a date"), None);
        assert_eq!(
            parse_imf_fixdate_unix_ms("Sun, 06 Nov 1994 08:49:37 PST"),
            None
        );
        assert_eq!(
            parse_imf_fixdate_unix_ms("Sun, 31 Feb 1994 08:49:37 GMT"),
            None
        );
        assert_eq!(
            parse_imf_fixdate_unix_ms("Sun, 06 Nov 1994 25:49:37 GMT"),
            None
        );
        assert_eq!(
            parse_imf_fixdate_unix_ms("Sun, 06 Nov 1969 23:59:59 GMT"),
            None
        );
    }

    #[test]
    fn rfc_9110_example_is_the_same_instant_in_all_three_forms() {
        for form in [
            "Sun, 06 Nov 1994 08:49:37 GMT",
            "Sunday, 06-Nov-94 08:49:37 GMT",
            "Sun Nov  6 08:49:37 1994",
        ] {
            assert_eq!(
                parse_http_date_at(form, NOW_MS),
                Some(RFC_EXAMPLE_MS),
                "{form}"
            );
        }
    }

    #[test]
    fn rfc_850_two_digit_year_uses_the_fifty_year_future_window() {
        // 2026 + 50 = 2076 is the last year still read as the future; 2077 is
        // more than 50 years ahead, so it reads as 1977.
        assert_eq!(
            parse_http_date_at("Wednesday, 01-Jan-76 00:00:00 GMT", NOW_MS),
            Some(3_345_062_400_000)
        );
        assert_eq!(
            parse_http_date_at("Saturday, 01-Jan-77 00:00:00 GMT", NOW_MS),
            Some(220_924_800_000)
        );
        // The window moves with the clock: in 2030 the same digits are 2077, which is
        // within 50 years, not 1977.
        let year_2030_ms = 1_893_456_000_000;
        assert_eq!(
            parse_http_date_at("Wednesday, 01-Jan-77 00:00:00 GMT", year_2030_ms),
            Some(3_376_684_800_000)
        );
    }

    #[test]
    fn asctime_form_takes_a_space_padded_day_and_no_zone() {
        assert_eq!(
            parse_http_date_at("Sun Nov  6 08:49:37 1994", NOW_MS),
            Some(RFC_EXAMPLE_MS)
        );
        assert_eq!(
            parse_http_date_at("Sun Nov 16 08:49:37 1994", NOW_MS),
            Some(RFC_EXAMPLE_MS + 10 * 86_400_000)
        );
        assert_eq!(
            parse_http_date_at("Sun Nov  6 08:49:37 1994 GMT", NOW_MS),
            None
        );
    }

    #[test]
    fn invalid_http_dates_in_every_form_are_none() {
        for invalid in [
            "",
            "not a date",
            // Impossible calendar day in each form.
            "Sun, 31 Feb 1994 08:49:37 GMT",
            "Sunday, 31-Feb-94 08:49:37 GMT",
            "Sun Feb 31 08:49:37 1994",
            // Weekday that names no day.
            "Xyz, 06 Nov 1994 08:49:37 GMT",
            "Sundae, 06-Nov-94 08:49:37 GMT",
            "Xyz Nov  6 08:49:37 1994",
            // Non-GMT zone.
            "Sunday, 06-Nov-94 08:49:37 PST",
            // Truncated or over-long shapes.
            "Sunday, 06-Nov 08:49:37 GMT",
            "Sunday, 06-Nov-1994 08:49:37 GMT",
            "Sun Nov  6 08:49:37",
            "Sun Nov  6 08:49:37 94",
            "Sun, 06 Nov 1994 08:49:37 GMT extra",
            // Out-of-range clock fields.
            "Sunday, 06-Nov-94 24:00:00 GMT",
            "Sun Nov  6 08:60:37 1994",
            // Before the epoch. (A two-digit 69 is 2069 at this clock, so it is valid.)
            "Wed Dec 31 23:59:59 1969",
        ] {
            assert_eq!(parse_http_date_at(invalid, NOW_MS), None, "{invalid:?}");
        }
    }

    #[test]
    fn civil_year_from_days_inverts_the_epoch_day_count() {
        assert_eq!(civil_year_from_days(0), 1970);
        assert_eq!(civil_year_from_days(days_from_civil(2000, 2, 29)), 2000);
        assert_eq!(civil_year_from_days(days_from_civil(2026, 12, 31)), 2026);
        assert_eq!(civil_year_from_days(days_from_civil(2027, 1, 1)), 2027);
    }
}
