//! Tokenizer for the JavaScript subset the injected-script interpreter understands.

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Tok {
    Num(f64),
    /// A BigInt literal (`1n`, `0xffn`, `0o7n`, `0b11n`): its decimal text, without the `n`.
    BigInt(String),
    Str(String),
    /// Template literal: the cooked string chunks, the source of each `${}` expression, and the raw string chunks.
    Template(Vec<String>, Vec<String>, Vec<String>),
    Regex(String, String),
    Ident(String),
    Punct(&'static str),
    Eof,
}

#[derive(Debug, Clone)]
pub(super) struct Token {
    pub tok: Tok,
    /// A line terminator separates this token from the previous one (automatic semicolons).
    pub nl_before: bool,
    /// Character offsets of the token's first and one-past-last character in the source.
    pub start: usize,
    pub end: usize,
}

const PUNCTS: &[&str] = &[
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=",
    "<=", ">=", "&&", "||", "??", "?.", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=",
    "<<", ">>", "**", "{", "}", "(", ")", "[", "]", ";", ",", "<", ">", "+", "-", "*", "/", "%",
    "&", "|", "^", "!", "~", "?", ":", "=", ".",
];

/// Whether a script has a BigInt literal (or one malformed, which is a SyntaxError). The lifter's values hold
/// no BigInt, so such a script must not be handed to it.
pub(super) fn has_bigint_literal(src: &str) -> bool {
    match tokenize(src) {
        Ok(toks) => toks.iter().any(|t| matches!(t.tok, Tok::BigInt(_))),
        Err(e) => e.starts_with(SYNTAX_ERROR),
    }
}

pub(super) fn tokenize(src: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = src.chars().collect();
    let mut out: Vec<Token> = Vec::new();
    let mut i = 0;
    let mut nl = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' || c == '\r' || c == '\u{2028}' || c == '\u{2029}' {
            nl = true;
            i += 1;
            continue;
        }
        if c.is_whitespace() || c == '\u{feff}' {
            i += 1;
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                if chars[i] == '\n' {
                    nl = true;
                }
                i += 1;
            }
            i += 2;
            continue;
        }
        let tok_start = i;
        let tok = if c.is_ascii_digit()
            || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit))
        {
            if let Some(lit) = read_bigint(&chars, i) {
                let (text, j) = lit?;
                i = j;
                Tok::BigInt(text)
            } else {
                let (n, j) = read_number(&chars, i)?;
                if chars.get(j) == Some(&'n') {
                    // `1.5n`, `1e3n`: a BigInt literal is an integer
                    return Err(format!("{SYNTAX_ERROR}Invalid or unexpected token"));
                }
                i = j;
                Tok::Num(n)
            }
        } else if c == '"' || c == '\'' {
            let (s, j) = read_string(&chars, i)?;
            i = j;
            Tok::Str(s)
        } else if c == '`' {
            let (t, j) = read_template(&chars, i)?;
            i = j;
            t
        } else if c.is_alphabetic() || c == '_' || c == '$' || c == '#' {
            let start = i;
            i += 1;
            while i < chars.len()
                && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$')
            {
                i += 1;
            }
            Tok::Ident(chars[start..i].iter().collect())
        } else if c == '/' && regex_allowed(out.last()) {
            let (re, flags, j) = read_regex(&chars, i)?;
            i = j;
            Tok::Regex(re, flags)
        } else {
            let rest: String = chars[i..chars.len().min(i + 4)].iter().collect();
            let Some(p) = PUNCTS.iter().find(|p| rest.starts_with(**p)) else {
                return Err(format!("unexpected character {c:?}"));
            };
            i += p.chars().count();
            Tok::Punct(p)
        };
        out.push(Token {
            tok,
            nl_before: nl,
            start: tok_start,
            end: i,
        });
        nl = false;
    }
    out.push(Token {
        tok: Tok::Eof,
        nl_before: nl,
        start: chars.len(),
        end: chars.len(),
    });
    Ok(out)
}

fn regex_allowed(prev: Option<&Token>) -> bool {
    match prev.map(|t| &t.tok) {
        None => true,
        Some(Tok::Num(_) | Tok::BigInt(_) | Tok::Str(_) | Tok::Template(..) | Tok::Regex(..)) => {
            false
        }
        Some(Tok::Ident(s)) => matches!(
            s.as_str(),
            "return"
                | "typeof"
                | "case"
                | "in"
                | "of"
                | "delete"
                | "void"
                | "throw"
                | "new"
                | "else"
        ),
        Some(Tok::Punct(p)) => !matches!(*p, ")" | "]" | "}"),
        Some(Tok::Eof) => true,
    }
}

/// Prefix of a lexer error that is a JavaScript `SyntaxError` (the evaluator throws it as one; other
/// lexer errors leave the script to the fallback path).
pub(super) const SYNTAX_ERROR: &str = "SyntaxError:";

/// A BigInt literal at `start`: `Some(Ok((decimal text, index after the n)))`. `None` when the
/// characters are not an integer followed by `n` (the number reader handles them). `Some(Err)` for an
/// `n` suffix on a malformed integer (`01n`, `1_n`, `0bn`).
fn read_bigint(chars: &[char], start: usize) -> Option<Result<(String, usize), String>> {
    let (radix, body) = match (chars[start], chars.get(start + 1)) {
        ('0', Some('x' | 'X')) => (16, start + 2),
        ('0', Some('o' | 'O')) => (8, start + 2),
        ('0', Some('b' | 'B')) => (2, start + 2),
        _ => (10, start),
    };
    let mut j = body;
    while j < chars.len() && (chars[j] == '_' || chars[j].is_digit(radix)) {
        j += 1;
    }
    if chars.get(j) != Some(&'n') {
        return None;
    }
    let raw = &chars[body..j];
    let bad = || Some(Err(format!("{SYNTAX_ERROR}Invalid or unexpected token")));
    if raw.is_empty()
        || raw[0] == '_'
        || raw[raw.len() - 1] == '_'
        || raw.windows(2).any(|w| w[0] == '_' && w[1] == '_')
    {
        return bad();
    }
    if radix == 10 && raw.len() > 1 && raw[0] == '0' {
        return bad(); // legacy octal and leading zeros are not BigInt literals
    }
    let digits: String = raw.iter().filter(|c| **c != '_').collect();
    match super::bigint::BigInt::parse(&digits, radix) {
        Ok(v) => Some(Ok((v.to_string(), j + 1))),
        Err(_) => bad(),
    }
}

fn read_number(chars: &[char], start: usize) -> Result<(f64, usize), String> {
    let mut i = start;
    if chars[i] == '0' && matches!(chars.get(i + 1), Some('x' | 'X')) {
        i += 2;
        let s = i;
        while i < chars.len() && chars[i].is_ascii_hexdigit() {
            i += 1;
        }
        let t: String = chars[s..i].iter().collect();
        return u64::from_str_radix(&t, 16)
            .map(|n| (n as f64, i))
            .map_err(|e| e.to_string());
    }
    while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == '_') {
        i += 1;
    }
    if matches!(chars.get(i), Some('e' | 'E')) {
        i += 1;
        if matches!(chars.get(i), Some('+' | '-')) {
            i += 1;
        }
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
    }
    let t: String = chars[start..i].iter().filter(|c| **c != '_').collect();
    t.parse::<f64>()
        .map(|n| (n, i))
        .map_err(|_| format!("bad number {t}"))
}

fn read_escape(chars: &[char], i: &mut usize, out: &mut String) -> Result<(), String> {
    // chars[*i] is the character after the backslash
    let c = *chars.get(*i).ok_or("unterminated escape")?;
    *i += 1;
    match c {
        'n' => out.push('\n'),
        't' => out.push('\t'),
        'r' => out.push('\r'),
        'b' => out.push('\u{8}'),
        'f' => out.push('\u{c}'),
        'v' => out.push('\u{b}'),
        '0' => out.push('\0'),
        '\n' => {}
        'x' => {
            let h: String = chars
                .get(*i..*i + 2)
                .ok_or("bad \\x escape")?
                .iter()
                .collect();
            *i += 2;
            let n = u32::from_str_radix(&h, 16).map_err(|e| e.to_string())?;
            out.push(char::from_u32(n).unwrap_or('\u{fffd}'));
        }
        'u' => {
            let n = if chars.get(*i) == Some(&'{') {
                let end = chars[*i..]
                    .iter()
                    .position(|c| *c == '}')
                    .ok_or("bad \\u{ escape")?;
                let h: String = chars[*i + 1..*i + end].iter().collect();
                *i += end + 1;
                u32::from_str_radix(&h, 16).map_err(|e| e.to_string())?
            } else {
                let h: String = chars
                    .get(*i..*i + 4)
                    .ok_or("bad \\u escape")?
                    .iter()
                    .collect();
                *i += 4;
                u32::from_str_radix(&h, 16).map_err(|e| e.to_string())?
            };
            out.push(char::from_u32(n).unwrap_or('\u{fffd}'));
        }
        other => out.push(other),
    }
    Ok(())
}

fn read_string(chars: &[char], start: usize) -> Result<(String, usize), String> {
    let quote = chars[start];
    let mut i = start + 1;
    let mut out = String::new();
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if c == quote {
            return Ok((out, i));
        }
        if c == '\\' {
            read_escape(chars, &mut i, &mut out)?;
        } else {
            out.push(c);
        }
    }
    Err("unterminated string".into())
}

fn read_template(chars: &[char], start: usize) -> Result<(Tok, usize), String> {
    let mut i = start + 1;
    let mut strs = Vec::new();
    let mut raws = Vec::new();
    let mut exprs = Vec::new();
    let mut cur = String::new();
    let mut raw = String::new();
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        match c {
            '`' => {
                strs.push(cur);
                raws.push(raw);
                return Ok((Tok::Template(strs, exprs, raws), i));
            }
            '\\' => {
                let from = i - 1;
                read_escape(chars, &mut i, &mut cur)?;
                raw.extend(chars[from..i].iter());
            }
            '$' if chars.get(i) == Some(&'{') => {
                i += 1;
                let begin = i;
                let mut depth = 1;
                while i < chars.len() && depth > 0 {
                    match chars[i] {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        '`' => {
                            // nested template: skip it whole
                            let (_, j) = read_template(chars, i)?;
                            i = j;
                            continue;
                        }
                        '"' | '\'' => {
                            let (_, j) = read_string(chars, i)?;
                            i = j;
                            continue;
                        }
                        _ => {}
                    }
                    i += 1;
                }
                if depth != 0 {
                    return Err("unterminated template expression".into());
                }
                exprs.push(chars[begin..i - 1].iter().collect());
                strs.push(std::mem::take(&mut cur));
                raws.push(std::mem::take(&mut raw));
            }
            other => {
                cur.push(other);
                raw.push(other);
            }
        }
    }
    Err("unterminated template".into())
}

fn read_regex(chars: &[char], start: usize) -> Result<(String, String, usize), String> {
    let mut i = start + 1;
    let mut in_class = false;
    let mut body = String::new();
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        match c {
            '\\' => {
                body.push(c);
                if let Some(n) = chars.get(i) {
                    body.push(*n);
                    i += 1;
                }
            }
            '[' => {
                in_class = true;
                body.push(c);
            }
            ']' => {
                in_class = false;
                body.push(c);
            }
            '/' if !in_class => {
                let fs = i;
                while i < chars.len() && chars[i].is_ascii_alphabetic() {
                    i += 1;
                }
                return Ok((body, chars[fs..i].iter().collect(), i));
            }
            '\n' => return Err("unterminated regex".into()),
            other => body.push(other),
        }
    }
    Err("unterminated regex".into())
}
