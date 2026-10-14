// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Std-only parser for the IMF-fixdate form of HTTP dates
//! (`Sun, 06 Nov 1994 08:49:37 GMT`, RFC 9110 section 5.6.7).
//!
//! Moli used the `httpdate` crate, which also accepts the obsolete RFC 850 and
//! asctime forms. This port accepts only IMF-fixdate. A date in an obsolete
//! form is treated as absent. An obsolete `Expires` then grants no lifetime,
//! which is conservative (the entry is stored but never fresh). An obsolete
//! `Date` leaves the apparent age at zero, which can overstate freshness by the
//! response's age; callers that need strict age accounting should send IMF-fixdate.

/// Parses an IMF-fixdate into Unix milliseconds. Returns `None` for any other
/// shape, for out-of-range fields, and for dates before 1970.
pub(crate) fn parse_imf_fixdate_unix_ms(value: &str) -> Option<u64> {
    let mut parts = value.trim().split_ascii_whitespace();
    let weekday = parts.next()?;
    let day: u32 = parts.next()?.parse().ok()?;
    let month = month_number(parts.next()?)?;
    let year: i64 = parts.next()?.parse().ok()?;
    let time = parts.next()?;
    let zone = parts.next()?;
    if parts.next().is_some() || !weekday.ends_with(',') || zone != "GMT" {
        return None;
    }

    let mut hms = time.split(':');
    let hour: u32 = hms.next()?.parse().ok()?;
    let minute: u32 = hms.next()?.parse().ok()?;
    let second: u32 = hms.next()?.parse().ok()?;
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
