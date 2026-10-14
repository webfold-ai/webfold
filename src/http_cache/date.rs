// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Std-only parser for the three HTTP-date forms of RFC 9110 section 5.6.7:
//!
//! - IMF-fixdate: `Sun, 06 Nov 1994 08:49:37 GMT` (the preferred form),
//! - obsolete RFC 850: `Sunday, 06-Nov-94 08:49:37 GMT`, whose two-digit year is
//!   resolved against the clock: a year more than 50 years in the future is the most
//!   recent past year with those digits,
//! - obsolete asctime: `Sun Nov  6 08:49:37 1994`, which carries no zone.
//!
//! Every calendar and clock decision goes through the extracted kernels
//! `http_date_ms` and `rfc850_year` (`proof/extract_algebra.rs`), whose refinement to
//! the specification in `proof/MoliSpec.lean` is proved. This module only tokenises
//! the text and supplies the clock's civil year, which the kernel checks against the
//! day count.
//!
//! [`parse_http_date_clamped_unix_ms`] differs only for a valid date before 1970, which
//! it reads as the epoch, so that `Date` counts toward the apparent age and `Expires`
//! lies in the past.

use super::time::unix_now_ms;
use crate::html_extract::algebra::{http_date_ms, rfc850_year};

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

/// What a well-formed HTTP-date names: a Unix instant, or a valid date before 1970 that
/// has no instant on the Unix clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Parsed {
    Instant(u64),
    BeforeEpoch,
}

/// The parser for a stored `Date` or `Expires`: a valid date before 1970
/// is the epoch (0) rather than absent.
pub(crate) fn parse_http_date_clamped_unix_ms(value: &str) -> Option<u64> {
    parse_http_date_clamped_at(value, unix_now_ms())
}

/// Parses any of the three forms with the clock supplied, so the two-digit-year window
/// is testable. A valid date before 1970 yields `None`.
#[cfg(test)]
fn parse_http_date_at(value: &str, now_ms: u64) -> Option<u64> {
    match parse_any(value, now_ms)? {
        Parsed::Instant(ms) => Some(ms),
        Parsed::BeforeEpoch => None,
    }
}

/// [`parse_http_date_clamped_unix_ms`] with the clock supplied.
fn parse_http_date_clamped_at(value: &str, now_ms: u64) -> Option<u64> {
    match parse_any(value, now_ms)? {
        Parsed::Instant(ms) => Some(ms),
        Parsed::BeforeEpoch => Some(0),
    }
}

fn parse_any(value: &str, now_ms: u64) -> Option<Parsed> {
    parse_imf_fixdate(value)
        .or_else(|| parse_rfc850_date(value, now_ms))
        .or_else(|| parse_asctime(value))
}

/// Parses an IMF-fixdate.
fn parse_imf_fixdate(value: &str) -> Option<Parsed> {
    let mut parts = value.trim().split_ascii_whitespace();
    let weekday = parts.next()?.strip_suffix(',')?;
    let day = number(parts.next()?, 1, 2)?;
    let month = month_number(parts.next()?)?;
    let year = number(parts.next()?, 4, 4)?;
    let time = parts.next()?;
    if parts.next()? != "GMT" || parts.next().is_some() {
        return None;
    }
    if !WEEKDAYS_SHORT.contains(&weekday) {
        return None;
    }
    instant_from_fields(year, month, day, time)
}

/// Parses an obsolete RFC 850 date. The two-digit year is resolved against `now_ms`.
fn parse_rfc850_date(value: &str, now_ms: u64) -> Option<Parsed> {
    let mut parts = value.trim().split_ascii_whitespace();
    let weekday = parts.next()?.strip_suffix(',')?;
    let mut date = parts.next()?.split('-');
    let day = number(date.next()?, 1, 2)?;
    let month = month_number(date.next()?)?;
    let year = rfc850_year_for(number(date.next()?, 2, 2)?, now_ms)?;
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
    instant_from_fields(year, month, day, time)
}

/// Parses an obsolete asctime date, which has no zone and a four-digit year.
fn parse_asctime(value: &str) -> Option<Parsed> {
    let mut parts = value.trim().split_ascii_whitespace();
    let weekday = parts.next()?;
    let month = month_number(parts.next()?)?;
    let day = number(parts.next()?, 1, 2)?;
    let time = parts.next()?;
    let year = number(parts.next()?, 4, 4)?;
    if parts.next().is_some() || !WEEKDAYS_SHORT.contains(&weekday) {
        return None;
    }
    instant_from_fields(year, month, day, time)
}

/// The two-digit year of an RFC 850 date, resolved by the proved `rfc850_year` kernel.
/// The clock's civil year is supplied here; the kernel rejects it unless it is the year
/// that contains the clock's day, so the window never rests on this conversion.
fn rfc850_year_for(two_digits: u32, now_ms: u64) -> Option<u32> {
    let now_days = now_ms / MILLIS_PER_DAY;
    let now_year = u32::try_from(civil_year_from_days(i64::try_from(now_days).ok()?)).ok()?;
    let (resolved, year) = rfc850_year(two_digits, now_year, now_days);
    resolved.then_some(year)
}

/// A decimal field of `min_len..=max_len` ASCII digits.
fn number(text: &str, min_len: usize, max_len: usize) -> Option<u32> {
    if !(min_len..=max_len).contains(&text.len()) || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Converts the calendar fields and the `hh:mm:ss` time through the proved `http_date_ms`
/// kernel. A valid date before 1970 is [`Parsed::BeforeEpoch`]; any other invalid field
/// is `None`.
fn instant_from_fields(year: u32, month: u32, day: u32, time: &str) -> Option<Parsed> {
    let mut hms = time.split(':');
    let hour = number(hms.next()?, 1, 2)?;
    let minute = number(hms.next()?, 1, 2)?;
    let second = number(hms.next()?, 1, 2)?;
    if hms.next().is_some() {
        return None;
    }
    let (valid, ms) = http_date_ms(year, month, day, hour, minute, second);
    if valid {
        Some(Parsed::Instant(ms))
    } else if year < 1970 && pre_epoch_fields_are_valid(year, month, day, hour, minute, second) {
        Some(Parsed::BeforeEpoch)
    } else {
        None
    }
}

/// Whether the fields name a real date and time before 1970. The Gregorian calendar
/// repeats every 400 years, so the fields moved forward by whole 400-year cycles to a
/// year of 1970 or later have the same validity; the kernel decides that case.
fn pre_epoch_fields_are_valid(
    year: u32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> bool {
    let cycles = (1970 - year + 399) / 400;
    http_date_ms(year + 400 * cycles, month, day, hour, minute, second).0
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

/// The calendar year containing `days` since 1970-01-01 (Howard Hinnant's
/// `civil_from_days`, year only). It produces the `now_year` that the `rfc850_year`
/// kernel checks against the day count.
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
            parse_http_date_at("Sun, 06 Nov 1994 08:49:37 GMT", NOW_MS),
            Some(784_111_777_000)
        );
        assert_eq!(
            parse_http_date_at("Wed, 21 Oct 2015 07:28:00 GMT", NOW_MS),
            Some(1_445_412_480_000)
        );
        assert_eq!(
            parse_http_date_at("Thu, 01 Jan 1970 00:00:00 GMT", NOW_MS),
            Some(0)
        );
    }

    #[test]
    fn rejects_non_imf_fixdate_shapes() {
        assert_eq!(parse_http_date_at("not a date", NOW_MS), None);
        assert_eq!(
            parse_http_date_at("Sun, 06 Nov 1994 08:49:37 PST", NOW_MS),
            None
        );
        assert_eq!(
            parse_http_date_at("Sun, 31 Feb 1994 08:49:37 GMT", NOW_MS),
            None
        );
        assert_eq!(
            parse_http_date_at("Sun, 06 Nov 1994 25:49:37 GMT", NOW_MS),
            None
        );
        assert_eq!(
            parse_http_date_at("Sun, 06 Nov 1969 23:59:59 GMT", NOW_MS),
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

    /// The window never steps back a century past the clock's own century (the old
    /// `now_year - now_year % 100` anchor). With a 2050 clock, `00` is 2100, not 2000,
    /// and with a 2090 clock, `10` is 2110, not 2010.
    #[test]
    fn rfc_850_window_steps_forward_across_the_half_century() {
        let clock_2050_ms = 2_537_654_400_000;
        assert_eq!(
            parse_http_date_at("Monday, 01-Jan-00 00:00:00 GMT", clock_2050_ms),
            Some(4_102_444_800_000)
        );
        let clock_2090_ms = 3_799_958_400_000;
        assert_eq!(
            parse_http_date_at("Monday, 01-Jan-10 00:00:00 GMT", clock_2090_ms),
            Some(4_417_977_600_000)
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
            // A valid date before the epoch has no instant (see the clamped form).
            "Wed Dec 31 23:59:59 1969",
            // Leap day of a non-leap year, before the epoch.
            "Sun, 29 Feb 1900 00:00:00 GMT",
        ] {
            assert_eq!(parse_http_date_at(invalid, NOW_MS), None, "{invalid:?}");
        }
    }

    #[test]
    fn valid_dates_before_the_epoch_clamp_to_zero_and_invalid_ones_stay_none() {
        for before_epoch in [
            "Sun, 06 Nov 1969 23:59:59 GMT",
            "Wed Dec 31 23:59:59 1969",
            // 1968 is a leap year, so 29 February is a real day.
            "Thu, 29 Feb 1968 00:00:00 GMT",
        ] {
            assert_eq!(
                parse_http_date_clamped_at(before_epoch, NOW_MS),
                Some(0),
                "{before_epoch}"
            );
        }
        for invalid in [
            "Sun, 31 Feb 1969 00:00:00 GMT",
            "Sun, 29 Feb 1900 00:00:00 GMT",
            "Sun, 06 Nov 1969 24:00:00 GMT",
        ] {
            assert_eq!(
                parse_http_date_clamped_at(invalid, NOW_MS),
                None,
                "{invalid}"
            );
        }
    }

    #[test]
    fn civil_year_from_days_inverts_the_epoch_day_count() {
        assert_eq!(civil_year_from_days(0), 1970);
        assert_eq!(civil_year_from_days(11_016), 2000);
        assert_eq!(civil_year_from_days(20_454), 2026);
        assert_eq!(civil_year_from_days(20_453), 2025);
        assert_eq!(civil_year_from_days(-1), 1969);
    }
}
