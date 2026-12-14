//! `@media` condition parsing and evaluation against an explicit [`MediaFeatures`] value.
//!
//! The renderer/CDP layer can emulate a medium (`Emulation.setEmulatedMedia`, viewport) by
//! setting `Stylesheet::media`; nothing here reads global state.
//!
//! Supported: media types `all`/`screen`/`print` (others never match), `only`/`not`, `and`,
//! `or`, comma lists, parenthesised conditions, and the features `width`, `height`
//! (with `min-`/`max-` prefixes and Media Queries 4 range syntax `(width >= 600px)`,
//! `(400px <= width <= 700px)`), `orientation`, `prefers-color-scheme`,
//! `prefers-reduced-motion`, `forced-colors`, `color`, `hover`/`any-hover`, `pointer`/
//! `any-pointer`, `prefers-contrast: no-preference`. An unknown feature or malformed query
//! evaluates to false, as the specification requires.

use super::color::parse_length_px;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorScheme {
    #[default]
    Light,
    Dark,
}

/// The medium a stylesheet is evaluated against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MediaFeatures {
    pub width: u32,
    pub height: u32,
    pub color_scheme: ColorScheme,
    pub reduced_motion: bool,
    pub forced_colors: bool,
    /// `true` evaluates as the `print` medium, `false` as `screen`.
    pub print: bool,
}

impl Default for MediaFeatures {
    fn default() -> Self {
        MediaFeatures {
            width: 1280,
            height: 720,
            color_scheme: ColorScheme::Light,
            reduced_motion: false,
            forced_colors: false,
            print: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cmp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dim {
    Width,
    Height,
}

#[derive(Debug, Clone, PartialEq)]
enum Feature {
    Range(Dim, Cmp, f64),
    Orientation {
        portrait: bool,
    },
    ColorScheme(ColorScheme),
    ReducedMotion(bool),
    ForcedColors(bool),
    Color,
    Hover(bool),
    Pointer(bool),
    ContrastNoPreference,
    /// Unknown feature, or a malformed expression: evaluates to false.
    Never,
}

#[derive(Debug, Clone, PartialEq)]
enum Cond {
    Feature(Feature),
    Not(Box<Cond>),
    And(Vec<Cond>),
    Or(Vec<Cond>),
}

#[derive(Debug, Clone, PartialEq)]
enum MediaType {
    All,
    Screen,
    Print,
    Other,
}

#[derive(Debug, Clone, PartialEq)]
struct MediaQuery {
    negated: bool,
    media_type: MediaType,
    cond: Option<Cond>,
}

/// A parsed `@media` prelude: a comma-separated list of queries (any may match).
#[derive(Debug, Clone, PartialEq)]
pub struct MediaQueryList(Vec<MediaQuery>);

impl MediaQueryList {
    /// Parse the text between `@media` and `{`. Never fails; malformed queries never match.
    pub fn parse(prelude: &str) -> MediaQueryList {
        let t = prelude.trim();
        if t.is_empty() {
            return MediaQueryList(vec![MediaQuery {
                negated: false,
                media_type: MediaType::All,
                cond: None,
            }]);
        }
        MediaQueryList(split_commas(t).into_iter().map(parse_query).collect())
    }

    pub fn matches(&self, m: &MediaFeatures) -> bool {
        self.0.iter().any(|q| eval_query(q, m))
    }
}

fn split_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

/// Tokenise into words and balanced parenthesised groups.
fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    for c in s.chars() {
        match c {
            '(' => {
                if depth == 0 && !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                depth += 1;
                cur.push(c);
            }
            ')' => {
                depth -= 1;
                cur.push(c);
                if depth == 0 {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c if c.is_whitespace() && depth == 0 => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn never_query() -> MediaQuery {
    MediaQuery {
        negated: false,
        media_type: MediaType::Other,
        cond: None,
    }
}

fn parse_query(q: &str) -> MediaQuery {
    let toks = tokens(&q.trim().to_ascii_lowercase());
    if toks.is_empty() {
        return never_query();
    }
    let mut i = 0;
    let mut negated = false;
    if toks[i] == "not" && toks.get(i + 1).is_some_and(|t| !t.starts_with('(')) {
        negated = true;
        i += 1;
    } else if toks[i] == "only" {
        i += 1;
    }
    let (media_type, cond_toks) = match toks.get(i) {
        Some(t) if !t.starts_with('(') && t != "not" => {
            let mt = match t.as_str() {
                "all" => MediaType::All,
                "screen" => MediaType::Screen,
                "print" => MediaType::Print,
                _ => MediaType::Other,
            };
            let rest = &toks[i + 1..];
            if rest.is_empty() {
                (mt, None)
            } else if rest[0] == "and" {
                (mt, Some(&rest[1..]))
            } else {
                return never_query();
            }
        }
        Some(_) => (MediaType::All, Some(&toks[i..])),
        None => return never_query(),
    };
    let cond = match cond_toks {
        None => None,
        Some(ts) => match parse_cond(ts) {
            Some(c) => Some(c),
            None => {
                return MediaQuery {
                    negated: false,
                    media_type: MediaType::Other,
                    cond: None,
                }
            }
        },
    };
    MediaQuery {
        negated,
        media_type,
        cond,
    }
}

/// `not X` | `X (and X)*` | `X (or X)*` where X is a parenthesised group.
fn parse_cond(ts: &[String]) -> Option<Cond> {
    if ts.is_empty() {
        return None;
    }
    if ts[0] == "not" {
        return Some(Cond::Not(Box::new(parse_cond_term(ts.get(1)?)?)));
    }
    let first = parse_cond_term(&ts[0])?;
    if ts.len() == 1 {
        return Some(first);
    }
    let op = ts[1].as_str();
    if op != "and" && op != "or" {
        return None;
    }
    let mut terms = vec![first];
    let mut i = 1;
    while i < ts.len() {
        if ts[i] != op {
            return None; // mixing and/or without parentheses is invalid
        }
        terms.push(parse_cond_term(ts.get(i + 1)?)?);
        i += 2;
    }
    Some(if op == "and" {
        Cond::And(terms)
    } else {
        Cond::Or(terms)
    })
}

fn parse_cond_term(tok: &str) -> Option<Cond> {
    let inner = tok.strip_prefix('(')?.strip_suffix(')')?.trim();
    // A nested condition begins with `(` or `not`.
    if inner.starts_with('(') || inner.starts_with("not ") {
        return parse_cond(&tokens(inner));
    }
    Some(parse_feature(inner))
}

fn length(s: &str) -> Option<f64> {
    parse_length_px(s, 16.0)
}

fn parse_cmp_prefix(s: &str) -> Option<(Cmp, &str)> {
    let s = s.trim_start();
    for (p, c) in [
        ("<=", Cmp::Le),
        (">=", Cmp::Ge),
        ("<", Cmp::Lt),
        (">", Cmp::Gt),
        ("=", Cmp::Eq),
    ] {
        if let Some(r) = s.strip_prefix(p) {
            return Some((c, r));
        }
    }
    None
}

fn dim_of(name: &str) -> Option<Dim> {
    match name.trim() {
        "width" => Some(Dim::Width),
        "height" => Some(Dim::Height),
        _ => None,
    }
}

fn flip(c: Cmp) -> Cmp {
    match c {
        Cmp::Lt => Cmp::Gt,
        Cmp::Le => Cmp::Ge,
        Cmp::Gt => Cmp::Lt,
        Cmp::Ge => Cmp::Le,
        Cmp::Eq => Cmp::Eq,
    }
}

fn parse_feature(inner: &str) -> Cond {
    if let Some((name, value)) = inner.split_once(':') {
        let (name, value) = (name.trim(), value.trim());
        return Cond::Feature(match name {
            "width" | "height" => dim_of(name)
                .zip(length(value))
                .map_or(Feature::Never, |(d, v)| Feature::Range(d, Cmp::Eq, v)),
            "min-width" | "min-height" | "max-width" | "max-height" => {
                let dim = if name.ends_with("width") {
                    Dim::Width
                } else {
                    Dim::Height
                };
                let cmp = if name.starts_with("min") {
                    Cmp::Ge
                } else {
                    Cmp::Le
                };
                length(value).map_or(Feature::Never, |v| Feature::Range(dim, cmp, v))
            }
            "orientation" => match value {
                "portrait" => Feature::Orientation { portrait: true },
                "landscape" => Feature::Orientation { portrait: false },
                _ => Feature::Never,
            },
            "prefers-color-scheme" => match value {
                "dark" => Feature::ColorScheme(ColorScheme::Dark),
                "light" => Feature::ColorScheme(ColorScheme::Light),
                _ => Feature::Never,
            },
            "prefers-reduced-motion" => match value {
                "reduce" => Feature::ReducedMotion(true),
                "no-preference" => Feature::ReducedMotion(false),
                _ => Feature::Never,
            },
            "forced-colors" => match value {
                "active" => Feature::ForcedColors(true),
                "none" => Feature::ForcedColors(false),
                _ => Feature::Never,
            },
            "hover" | "any-hover" => match value {
                "hover" => Feature::Hover(true),
                "none" => Feature::Hover(false),
                _ => Feature::Never,
            },
            "pointer" | "any-pointer" => match value {
                "fine" => Feature::Pointer(true),
                "coarse" | "none" => Feature::Pointer(false),
                _ => Feature::Never,
            },
            "prefers-contrast" if value == "no-preference" => Feature::ContrastNoPreference,
            _ => Feature::Never,
        });
    }
    if inner.trim() == "color" {
        return Cond::Feature(Feature::Color);
    }
    // Range syntax: `width >= 600px`, `600px <= width`, `400px <= width <= 700px`.
    parse_range(inner).unwrap_or(Cond::Feature(Feature::Never))
}

fn parse_range(inner: &str) -> Option<Cond> {
    let op_at = inner.find(['<', '>', '='])?;
    let left = &inner[..op_at];
    let (cmp1, rest) = parse_cmp_prefix(&inner[op_at..])?;
    if let Some(d) = dim_of(left) {
        // `width >= 600px`
        let v = length(rest.trim())?;
        return Some(Cond::Feature(Feature::Range(d, cmp1, v)));
    }
    // `600px <= width [<= 700px]`
    let lv = length(left.trim())?;
    match rest.find(['<', '>', '=']) {
        None => {
            let d = dim_of(rest)?;
            Some(Cond::Feature(Feature::Range(d, flip(cmp1), lv)))
        }
        Some(p2) => {
            let d = dim_of(&rest[..p2])?;
            let (cmp2, rest2) = parse_cmp_prefix(&rest[p2..])?;
            let rv = length(rest2.trim())?;
            Some(Cond::And(vec![
                Cond::Feature(Feature::Range(d, flip(cmp1), lv)),
                Cond::Feature(Feature::Range(d, cmp2, rv)),
            ]))
        }
    }
}

fn eval_cmp(actual: f64, cmp: Cmp, want: f64) -> bool {
    match cmp {
        Cmp::Lt => actual < want,
        Cmp::Le => actual <= want,
        Cmp::Gt => actual > want,
        Cmp::Ge => actual >= want,
        Cmp::Eq => (actual - want).abs() < 0.5,
    }
}

fn eval_feature(f: &Feature, m: &MediaFeatures) -> bool {
    match f {
        Feature::Range(d, cmp, v) => {
            let actual = match d {
                Dim::Width => f64::from(m.width),
                Dim::Height => f64::from(m.height),
            };
            eval_cmp(actual, *cmp, *v)
        }
        Feature::Orientation { portrait } => (m.height >= m.width) == *portrait,
        Feature::ColorScheme(s) => m.color_scheme == *s,
        Feature::ReducedMotion(b) => m.reduced_motion == *b,
        Feature::ForcedColors(b) => m.forced_colors == *b,
        Feature::Color => true,
        Feature::Hover(b) => !m.print == *b,
        Feature::Pointer(b) => !m.print == *b,
        Feature::ContrastNoPreference => true,
        Feature::Never => false,
    }
}

fn eval_cond(c: &Cond, m: &MediaFeatures) -> bool {
    match c {
        Cond::Feature(f) => eval_feature(f, m),
        Cond::Not(c) => !eval_cond(c, m),
        Cond::And(cs) => cs.iter().all(|c| eval_cond(c, m)),
        Cond::Or(cs) => cs.iter().any(|c| eval_cond(c, m)),
    }
}

fn eval_query(q: &MediaQuery, m: &MediaFeatures) -> bool {
    let type_ok = match q.media_type {
        MediaType::All => true,
        MediaType::Screen => !m.print,
        MediaType::Print => m.print,
        MediaType::Other => false,
    };
    let cond_ok = q.cond.as_ref().is_none_or(|c| eval_cond(c, m));
    (type_ok && cond_ok) != q.negated
}
