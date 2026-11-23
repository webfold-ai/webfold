//! The number formats of metric display values, as Lighthouse's `format.js` and `Intl` write them
//! for `en-US`: seconds to one decimal, milliseconds rounded to 10, unitless up to three decimals,
//! thousands separators, and a no-break space before the unit.

use super::Shown;

/// The no-break space Lighthouse puts between a number and its unit.
const NBSP: char = '\u{a0}';

/// The display text of `value` in the given shape.
pub(super) fn display(shown: Shown, value: f64) -> String {
    match shown {
        Shown::Seconds => {
            // Math.round(value / 100) / 10: one decimal place.
            let tenths = (value / 100.0).round() / 10.0;
            format!("{}{NBSP}s", group_thousands(&format!("{tenths:.1}")))
        }
        Shown::Milliseconds => {
            // Math.round(value / 10) * 10, without decimals.
            let rounded = (value / 10.0).round() * 10.0;
            format!("{}{NBSP}ms", group_thousands(&format!("{rounded:.0}")))
        }
        Shown::Unitless => group_thousands(&unitless_text(value)),
    }
}

/// Up to three decimals with trailing zeros dropped, as `Number.prototype.toLocaleString` does
/// with its defaults.
fn unitless_text(value: f64) -> String {
    let rounded = (value * 1000.0).round() / 1000.0;
    let text = format!("{rounded:.3}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-" {
        "0".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Inserts a comma every three digits of the integer part of a decimal string such as `-12345.6`.
fn group_thousands(decimal: &str) -> String {
    let (sign, unsigned) = match decimal.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", decimal),
    };
    let (int_part, frac_part) = match unsigned.split_once('.') {
        Some((int_part, frac_part)) => (int_part, Some(frac_part)),
        None => (unsigned, None),
    };
    let mut out = String::with_capacity(decimal.len() + int_part.len() / 3 + 1);
    out.push_str(sign);
    let digits = int_part.len();
    for (i, ch) in int_part.chars().enumerate() {
        if i > 0 && (digits - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if let Some(frac) = frac_part {
        out.push('.');
        out.push_str(frac);
    }
    out
}
