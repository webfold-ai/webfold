//! UAX #14 line-break opportunities inside a word, for the vector text layout.
//!
//! The layout wraps between atoms, and a word is a run of characters with no white space
//! between them. Such a run still has break opportunities: after a hyphen, between two
//! ideographs, after an ideographic punctuation mark, between a Latin letter and a wide opening
//! bracket. [`break_pieces`] splits a word at every one of them, so each piece becomes its own
//! atom and the line breaker can wrap there. The opportunities come from `unicode-linebreak`
//! (Unicode 15.0.0 pair table, default resolution of SA to AL) plus the one rule of the table
//! that depends on East Asian Width, LB30, which the table does not encode.

use unicode_linebreak::{break_property, linebreaks, BreakClass};
use unicode_width::UnicodeWidthChar;

/// `word` split at its UAX #14 break opportunities, in order. The pieces concatenate back to
/// `word`; an empty word has no pieces.
pub(super) fn break_pieces(word: &str) -> Vec<&str> {
    if word.is_empty() {
        return Vec::new();
    }
    let breaks = break_positions(word);
    let mut out = Vec::with_capacity(breaks.len() + 1);
    let mut start = 0;
    for pos in breaks {
        if pos > start {
            out.push(&word[start..pos]);
            start = pos;
        }
    }
    out.push(&word[start..]);
    out
}

/// The UAX #14 break opportunities of `text`, as byte offsets in increasing order: the offsets
/// where a line may begin, strictly inside the text. The pair table of `unicode-linebreak` gives
/// most of them, [`context_breaks`] the rest.
pub(super) fn break_positions(text: &str) -> Vec<usize> {
    let mut breaks: Vec<usize> = linebreaks(text)
        .map(|(pos, _)| pos)
        .filter(|&pos| pos > 0 && pos < text.len())
        .collect();
    breaks.extend(
        context_breaks(text)
            .into_iter()
            .filter(|&pos| pos > 0 && pos < text.len()),
    );
    breaks.sort_unstable();
    breaks.dedup();
    breaks
}

/// The break opportunities the pair table of `unicode-linebreak` does not give, from the two
/// rules it encodes without their context.
///
/// Rule LB30 forbids a break between a letter or number and an opening mark only when the mark is
/// not wide (East Asian Width F, W or H): a wide opening bracket (U+2329, U+3008, U+FF08, ...)
/// after a letter or number is a break opportunity, as in Chromium. Rule LB25 keeps the numeric
/// punctuation together only in numeric context: the pairs `(CL|CP) × (PO|PR)`, `(PR|PO) × OP`
/// and `(IS|SY) × NU` break unless the regular expression of LB25 matches around them.
fn context_breaks(word: &str) -> Vec<usize> {
    // The base units of the word: a combining mark (LB9) or a zero-width joiner joins the unit it
    // follows. LB10 makes a mark that starts the text, or follows a break or a space, an AL.
    // (class, byte offset, wide): wide is East Asian Width F or W (width 2).
    let mut units: Vec<(BreakClass, usize, bool)> = Vec::new();
    let mut base: Option<BreakClass> = None;
    for (pos, c) in word.char_indices() {
        let cls = break_property(c as u32);
        match cls {
            BreakClass::CombiningMark => {
                if matches!(
                    base,
                    None | Some(
                        BreakClass::Mandatory
                            | BreakClass::CarriageReturn
                            | BreakClass::LineFeed
                            | BreakClass::NextLine
                            | BreakClass::Space
                            | BreakClass::ZeroWidthSpace
                    )
                ) {
                    units.push((BreakClass::Alphabetic, pos, false));
                    base = Some(BreakClass::Alphabetic);
                } else if base == Some(BreakClass::ZeroWidthJoiner) {
                    // A mark after a joiner makes the pair a unit of its own, with class AL (LB10).
                    if let Some(last) = units.last_mut() {
                        last.0 = BreakClass::Alphabetic;
                    }
                    base = Some(BreakClass::Alphabetic);
                }
            }
            _ => {
                units.push((cls, pos, UnicodeWidthChar::width(c) == Some(2)));
                base = Some(cls);
            }
        }
    }
    let class = |i: usize| units[i].0;
    let is_nu_run_char = |c: BreakClass| {
        matches!(
            c,
            BreakClass::Numeric | BreakClass::Symbol | BreakClass::InfixSeparator
        )
    };
    // `NU (NU | SY | IS)*` ends just before unit `end`: the run of NU, SY and IS units that ends
    // there contains a NU.
    let nu_run_before = |end: usize| {
        let mut j = end;
        while j > 0 && is_nu_run_char(class(j - 1)) {
            if class(j - 1) == BreakClass::Numeric {
                return true;
            }
            j -= 1;
        }
        false
    };
    let mut out = Vec::new();
    for i in 1..units.len() {
        let allowed = match (class(i - 1), class(i)) {
            (
                BreakClass::ClosePunctuation | BreakClass::CloseParenthesis,
                BreakClass::Postfix | BreakClass::Prefix,
            ) => !nu_run_before(i - 1),
            (BreakClass::Postfix | BreakClass::Prefix, BreakClass::OpenPunctuation) => {
                !(i + 1 < units.len() && class(i + 1) == BreakClass::Numeric)
            }
            (BreakClass::InfixSeparator | BreakClass::Symbol, BreakClass::Numeric) => {
                !nu_run_before(i)
            }
            // LB30: a wide opening mark after a letter or a number.
            (
                BreakClass::Alphabetic
                | BreakClass::HebrewLetter
                | BreakClass::Numeric
                | BreakClass::Ambiguous
                | BreakClass::ComplexContext
                | BreakClass::Unknown,
                BreakClass::OpenPunctuation,
            ) => units[i].2,
            _ => false,
        };
        if allowed {
            out.push(units[i].1);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFORMANCE: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tests/fixtures/text/LineBreakTest-15.0.0.txt"
    );

    /// The vectors that [`break_pieces`] does not reproduce, each with its reason. Rule LB30b
    /// (an emoji modifier after an emoji, which is Extended_Pictographic) needs the
    /// Extended_Pictographic property of an unassigned code point, which neither
    /// `unicode-linebreak` nor `unicode-width` carries; the pair table breaks before the modifier.
    const EXCLUDED: &[&str] = &["× 1F02C × 1F3FF ÷"];

    /// Every vector of the Unicode 15.0.0 `LineBreakTest.txt`, run through [`break_pieces`]: the
    /// break opportunities between the characters must be exactly the `÷` markers of the vector
    /// (the start and end of the text are not counted), except the vectors in [`EXCLUDED`],
    /// which must fail, so the list cannot go stale.
    #[test]
    fn line_break_test_vectors_all_pass() {
        let data = std::fs::read_to_string(CONFORMANCE).expect("LineBreakTest fixture");
        let mut vectors = 0usize;
        let mut failures: Vec<String> = Vec::new();
        for line in data.lines() {
            let body = line.split('#').next().unwrap_or("");
            if body.trim().is_empty() {
                continue;
            }
            let mut text = String::new();
            // Character gaps (0 = before the first character) that carry a `÷`.
            let mut want: Vec<usize> = Vec::new();
            for tok in body.split_whitespace() {
                match tok {
                    "×" => {}
                    "÷" => want.push(text.chars().count()),
                    hex => text.push(
                        char::from_u32(u32::from_str_radix(hex, 16).expect("code point hex"))
                            .expect("scalar value"),
                    ),
                }
            }
            let n = text.chars().count();
            let want: Vec<usize> = want.into_iter().filter(|&g| 0 < g && g < n).collect();
            let pieces = break_pieces(&text);
            let mut got = Vec::new();
            let mut at = 0usize;
            for p in &pieces[..pieces.len().saturating_sub(1)] {
                at += p.chars().count();
                got.push(at);
            }
            vectors += 1;
            if got != want {
                failures.push(body.trim().to_string());
            }
        }
        assert!(
            vectors > 7_000,
            "fixture holds the full vector set, got {vectors}"
        );
        let unexpected: Vec<&String> = failures
            .iter()
            .filter(|f| !EXCLUDED.contains(&f.as_str()))
            .collect();
        let stale: Vec<&&str> = EXCLUDED
            .iter()
            .filter(|e| !failures.iter().any(|f| f == *e))
            .collect();
        assert!(
            unexpected.is_empty() && stale.is_empty(),
            "of {vectors} vectors: unexpected failures {unexpected:?}, excluded but passing {stale:?}"
        );
    }

    /// Ideographs with no white space between them wrap one by one, as Chromium breaks them.
    #[test]
    fn ideographs_wrap_between_each_character() {
        let runs =
            crate::layout::tests::drawn_runs_at("<p>\u{6f22}\u{5b57}\u{6f22}\u{5b57}</p>", 1);
        let texts: Vec<&str> = runs.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(texts, ["\u{6f22}", "\u{5b57}", "\u{6f22}", "\u{5b57}"]);
        assert!(
            runs.windows(2).all(|p| p[0].1 < p[1].1),
            "each ideograph on its own line: {runs:?}"
        );
    }

    /// Latin and ideographs mixed with no space: the break falls between the letters and the
    /// ideographs, and never inside a Latin word.
    #[test]
    fn latin_and_cjk_mixed_break_at_uax14_opportunities() {
        let runs = crate::layout::tests::drawn_runs_at("<p>abc\u{6f22}\u{5b57}def</p>", 1);
        let texts: Vec<&str> = runs.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(texts, ["abc", "\u{6f22}", "\u{5b57}", "def"]);
    }

    /// A wide opening bracket after Latin text is a break opportunity (LB30 applies only to
    /// narrow opening marks), and the bracket stays with the text that follows it.
    #[test]
    fn wide_bracket_after_latin_breaks_before_it() {
        let runs = crate::layout::tests::drawn_runs_at("<p>abc\u{ff08}def</p>", 1);
        let texts: Vec<&str> = runs.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(texts, ["abc", "\u{ff08}def"]);
    }

    /// A hyphen is a break opportunity after it.
    #[test]
    fn word_breaks_after_a_hyphen() {
        let runs = crate::layout::tests::drawn_runs_at("<p>well-known</p>", 1);
        let texts: Vec<&str> = runs.iter().map(|(s, _)| s.as_str()).collect();
        assert_eq!(texts, ["well-", "known"]);
    }
}
