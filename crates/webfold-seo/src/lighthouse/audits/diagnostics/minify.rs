//! The minification estimator of Lighthouse (`core/lib/minification-estimator.js`). It counts the
//! meaningful tokens of CSS or JavaScript: comments and whitespace do not count, while string,
//! regex and license-comment characters do. The share of the source that is not tokens is what
//! minification would remove. Counting is over UTF-16 code units, as JavaScript's `String.length`.

const SPACE: u16 = b' ' as u16;
const TAB: u16 = b'\t' as u16;
const LF: u16 = b'\n' as u16;
const STAR: u16 = b'*' as u16;
const SLASH: u16 = b'/' as u16;
const BANG: u16 = b'!' as u16;
const BACKSLASH: u16 = b'\\' as u16;
const DOLLAR: u16 = b'$' as u16;
const SQUOTE: u16 = b'\'' as u16;
const DQUOTE: u16 = b'"' as u16;
const BACKTICK: u16 = b'`' as u16;
const LBRACE: u16 = b'{' as u16;
const RBRACE: u16 = b'}' as u16;
const LBRACKET: u16 = b'[' as u16;
const RBRACKET: u16 = b']' as u16;

/// The punctuators and keywords after which a `/` starts a regex (`PUNCTUATOR_REGEX` in the
/// source, which matches these at the end of the six characters before the slash).
const PUNCTUATORS: &[&str] = &[
    "return", "case", "else", "{", "(", "[", "...", ";", ",", "<", ">", "<=", ">=", "==", "!=",
    "===", "!==", "+", "-", "*", "%", "**", "++", "--", "<<", ">>", ">>>", "&", "|", "^", "!", "~",
    "&&", "||", "?", ":", "=", "+=", "-=", "*=", "%=", "**=", "<<=", ">>=", ">>>=", "&=", "|=",
    "^=", "=>", "/", "/=", "}",
];

/// The token length of a stylesheet (`computeCSSTokenLength`).
pub(super) fn css_token_length(content: &str) -> usize {
    token_length(&units(content), false, false)
}

/// The token length of a script (`computeJSTokenLength`).
pub(super) fn js_token_length(content: &str) -> usize {
    token_length(&units(content), true, true)
}

fn units(content: &str) -> Vec<u16> {
    content.encode_utf16().collect()
}

/// `hasPunctuatorBefore`: whether a `/` at `start` begins a regex. True at the start of the text.
fn has_punctuator_before(src: &[u16], start: usize) -> bool {
    let mut i = start;
    while i > 0 {
        let c = src[i - 1];
        if c == SPACE || c == LF || c == TAB {
            i -= 1;
            continue;
        }
        let preceding = String::from_utf16_lossy(&src[i.saturating_sub(6)..i]);
        return PUNCTUATORS.iter().any(|p| preceding.ends_with(p));
    }
    true
}

/// `computeTokenLength`. An unterminated comment or string makes the whole text one token run, so
/// that the text is not reported as minifiable.
fn token_length(src: &[u16], singleline_comments: bool, regex: bool) -> usize {
    let at = |i: usize| src.get(i).copied();
    let mut total = 0usize;
    let mut in_single = false;
    let mut in_multi = false;
    let mut in_license = false;
    let mut in_string = false;
    let mut in_regex = false;
    let mut in_class = false;
    let mut string_open = 0u16;
    // One entry per open template-literal brace: `true` for a `${` that returns to the template.
    let mut braces: Vec<bool> = Vec::new();
    let mut i = 0usize;
    while i < src.len() {
        let c = src[i];
        let is_ws = c == SPACE || c == LF || c == TAB;
        let is_quote = c == SQUOTE || c == DQUOTE || c == BACKTICK;
        if in_single {
            if c == LF {
                in_single = false;
            }
        } else if in_multi {
            if in_license {
                total += 1;
            }
            if c == STAR && at(i + 1) == Some(SLASH) {
                if in_license {
                    total += 1;
                }
                in_multi = false;
                i += 1;
            }
        } else if in_string {
            total += 1;
            if string_open == BACKTICK && c == DOLLAR && at(i + 1) == Some(LBRACE) {
                braces.push(true);
                in_string = false;
                total += 1;
                i += 1;
            } else if c == BACKSLASH {
                total += 1;
                i += 1;
            } else if c == string_open {
                in_string = false;
            }
        } else if in_regex {
            total += 1;
            if c == BACKSLASH {
                total += 1;
                i += 1;
            } else if c == LBRACKET {
                in_class = true;
            } else if c == RBRACKET && in_class {
                in_class = false;
            } else if c == SLASH && !in_class {
                in_regex = false;
            }
        } else if c == SLASH && at(i + 1) == Some(STAR) {
            in_multi = true;
            in_license = at(i + 2) == Some(BANG);
            if in_license {
                total += 2;
            }
            i += 1;
        } else if c == SLASH && at(i + 1) == Some(SLASH) && singleline_comments {
            in_single = true;
            in_multi = false;
            in_license = false;
            i += 1;
        } else if c == SLASH && regex && has_punctuator_before(src, i) {
            in_regex = true;
            total += 1;
        } else if c == LBRACE && !braces.is_empty() {
            braces.push(false);
            total += 1;
        } else if c == RBRACE && !braces.is_empty() {
            if braces.last() == Some(&true) {
                in_string = true;
                string_open = BACKTICK;
            }
            braces.pop();
            total += 1;
        } else if is_quote {
            in_string = true;
            string_open = c;
            total += 1;
        } else if !is_ws {
            total += 1;
        }
        i += 1;
    }
    if in_multi || in_string {
        return src.len();
    }
    total
}

#[cfg(test)]
mod tests {
    use super::{css_token_length, js_token_length};

    /// The share of `content` that minification would remove, `1 - tokens / length`.
    fn ratio_css(content: &str) -> f64 {
        1.0 - css_token_length(content) as f64 / content.encode_utf16().count() as f64
    }

    fn ratio_js(content: &str) -> f64 {
        1.0 - js_token_length(content) as f64 / content.encode_utf16().count() as f64
    }

    fn close(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-12,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn css_plain_rule_counts_non_whitespace() {
        // "a { color: red; }" is 17 units; 13 are not whitespace: a { color: red; }.
        assert_eq!(css_token_length("a { color: red; }"), 13);
        close(ratio_css("a { color: red; }"), 4.0 / 17.0);
    }

    #[test]
    fn css_comment_is_not_counted() {
        // "/* c */ a{b:c}" is 14 units; the comment is dropped, leaving a{b:c} (6 tokens).
        assert_eq!(css_token_length("/* c */ a{b:c}"), 6);
        close(ratio_css("/* c */ a{b:c}"), 8.0 / 14.0);
    }

    #[test]
    fn css_license_comment_is_counted_in_full() {
        // "/*! x */a{}" is 11 units; the license comment counts, so every unit is a token.
        assert_eq!(css_token_length("/*! x */a{}"), 11);
        close(ratio_css("/*! x */a{}"), 0.0);
    }

    #[test]
    fn js_plain_statement() {
        // "var a = 1;" is 10 units; 7 are not whitespace.
        assert_eq!(js_token_length("var a = 1;"), 7);
        close(ratio_js("var a = 1;"), 0.3);
    }

    #[test]
    fn js_line_comment_and_string() {
        // "// c\nvar b = 'x';" is 17 units. The comment is dropped; the string's quotes and its
        // content count: var b = 'x'; is 9 tokens.
        assert_eq!(js_token_length("// c\nvar b = 'x';"), 9);
        close(ratio_js("// c\nvar b = 'x';"), 8.0 / 17.0);
    }

    #[test]
    fn js_regex_after_an_operator_counts_in_full() {
        // "var r = /ab+c/g;" is 16 units. The '/' after '=' starts a regex; its body and its
        // closing slash count, then the flag and the semicolon: 13 tokens.
        assert_eq!(js_token_length("var r = /ab+c/g;"), 13);
        close(ratio_js("var r = /ab+c/g;"), 3.0 / 16.0);
    }

    #[test]
    fn unterminated_comment_counts_the_whole_text() {
        assert_eq!(css_token_length("/* open"), "/* open".len());
    }
}
