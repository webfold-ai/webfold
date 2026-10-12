// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Blink JSONValue's int32 and six-significant-digit double conversions.
//!
//! Moli rounds with a bigint. Here `{:.1100e}` yields the exact decimal expansion of the
//! double (a double has at most 767 significant digits), and rounding half-up on that
//! string reproduces the same result without extra dependencies.

use serde_json::Number;

pub(crate) fn integer(number: &Number) -> Option<i32> {
    let value = number.as_f64()?;
    (value >= f64::from(i32::MIN) && value <= f64::from(i32::MAX) && value.fract() == 0.0)
        .then_some(value as i32)
}

pub(crate) fn stringify(number: &Number) -> String {
    if let Some(integer) = integer(number) {
        return integer.to_string();
    }
    let value = number.as_f64().expect("finite JSON number");
    let sign = if value.is_sign_negative() { "-" } else { "" };

    // Exact scientific digits: `d.ddd...e<exp>`.
    let exact = format!("{:.1100e}", value.abs());
    let (mantissa, exp) = exact.split_once('e').expect("LowerExp output");
    let mut exponent: i32 = exp.parse().expect("LowerExp exponent");
    let all_digits: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).collect();

    // Round half-up to six significant digits.
    let mut digits: Vec<u8> = all_digits[..6].to_vec();
    if all_digits[6] >= b'5' {
        let mut i = 5;
        loop {
            if digits[i] == b'9' {
                digits[i] = b'0';
                if i == 0 {
                    digits.insert(0, b'1');
                    digits.pop();
                    exponent += 1;
                    break;
                }
                i -= 1;
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let digits = String::from_utf8(digits).expect("ASCII digits");

    if !(-6..6).contains(&exponent) {
        // Blink retains trailing mantissa zeros in exponential notation.
        return format!("{sign}{}.{}e{exponent:+}", &digits[..1], &digits[1..]);
    }
    let fixed = if exponent < 0 {
        format!("0.{}{digits}", "0".repeat((-exponent - 1) as usize))
    } else {
        let point = (exponent + 1) as usize;
        if point < digits.len() {
            format!("{}.{}", &digits[..point], &digits[point..])
        } else {
            digits
        }
    };
    let fixed = if fixed.contains('.') {
        fixed.trim_end_matches('0').trim_end_matches('.')
    } else {
        &fixed
    };
    format!("{sign}{fixed}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stringify_matches_chromium_json_values() {
        // Fractional cases from Blink's DtoaTest.ToFixedPrecisionString.
        // JSONBasicValue uses int32 for whole values in range, double otherwise.
        for (input, expected) in [
            ("0.00000123123123", "0.00000123123"),
            ("0.000000123123123", "1.23123e-7"),
            ("123123.123", "123123"),
            ("1231231.23", "1.23123e+6"),
            ("1e-10", "1.00000e-10"),
            ("0.001953125", "0.00195313"),
            ("2147483647", "2147483647"),
            ("5000000000", "5.00000e+9"),
            ("-0.5", "-0.5"),
            ("999999.5", "1.00000e+6"),
        ] {
            let number = serde_json::from_str(input).unwrap();
            assert_eq!(stringify(&number), expected, "{input}");
        }
    }

    #[test]
    fn integer_only_accepts_signed_32_bit_whole_numbers() {
        for (input, expected) in [
            ("-2147483648", Some(i32::MIN)),
            ("2147483647", Some(i32::MAX)),
            ("-1", Some(-1)),
            ("0", Some(0)),
            ("1.0", Some(1)),
            ("2147483648", None),
            ("-2147483649", None),
            ("0.5", None),
        ] {
            let number = serde_json::from_str(input).unwrap();
            assert_eq!(integer(&number), expected, "{input}");
        }
    }
}
