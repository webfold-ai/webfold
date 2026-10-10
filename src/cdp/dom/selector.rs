//! A small CSS selector engine for `DOM.querySelector[All]`, `DOM.performSearch` and
//! Playwright's `css` locators.
//!
//! Supported: type, `*`, `#id`, `.class`, attribute selectors (`[a]`, `[a=v]`, `~=`, `|=`, `^=`,
//! `$=`, `*=`, quoted values, the `i` flag), the combinators descendant / `>` / `+` / `~`,
//! selector lists, and the pseudo-classes `:first-child :last-child :only-child :nth-child()
//! :nth-last-child() :nth-of-type() :first-of-type :last-of-type :not() :checked :disabled
//! :enabled :empty :root :focus`.
//!
//! Anything else (`:hover`, `::before`, `:has()`, `:is()`, namespaces, escapes, ...) is a
//! [`SelectorError`], never an empty match: a selector that silently matches nothing is
//! indistinguishable from "no such element". `crate::css::select_all` drops members it cannot
//! parse, which is why the CDP layer does not delegate to it.

use crate::dom::{ChildRef, Document};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::cdp) struct SelectorError(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Comb {
    Descendant,
    Child,
    Adjacent,
    Sibling,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AttrOp {
    Exists,
    Equals,
    Includes,
    DashMatch,
    Prefix,
    Suffix,
    Substring,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AttrSel {
    name: String,
    op: AttrOp,
    value: String,
    ignore_case: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Pseudo {
    FirstChild,
    LastChild,
    OnlyChild,
    NthChild(i64, i64),
    NthLastChild(i64, i64),
    NthOfType(i64, i64),
    FirstOfType,
    LastOfType,
    Not(Vec<Compound>),
    Checked,
    Disabled,
    Enabled,
    Empty,
    Root,
    Focus,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Compound {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    attrs: Vec<AttrSel>,
    pseudos: Vec<Pseudo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Complex {
    /// `parts[0].0` is unused; later parts carry the combinator joining them to the previous.
    parts: Vec<(Comb, Compound)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::cdp) struct SelectorList(Vec<Complex>);

pub(in crate::cdp) fn parse(selector: &str) -> Result<SelectorList, SelectorError> {
    let mut list = Vec::new();
    for member in split_top_level(selector, ',') {
        let member = member.trim();
        if member.is_empty() {
            return Err(SelectorError(format!("empty selector in {selector:?}")));
        }
        list.push(parse_complex(member)?);
    }
    if list.is_empty() {
        return Err(SelectorError("empty selector".to_string()));
    }
    Ok(SelectorList(list))
}

/// Split on `sep` outside `()`, `[]` and quotes.
fn split_top_level(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut cur = String::new();
    for c in s.chars() {
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
                cur.push(c);
            }
            None => match c {
                '"' | '\'' => {
                    quote = Some(c);
                    cur.push(c);
                }
                '(' | '[' => {
                    depth += 1;
                    cur.push(c);
                }
                ')' | ']' => {
                    depth -= 1;
                    cur.push(c);
                }
                c if c == sep && depth == 0 => out.push(std::mem::take(&mut cur)),
                _ => cur.push(c),
            },
        }
    }
    out.push(cur);
    out
}

fn parse_complex(s: &str) -> Result<Complex, SelectorError> {
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut parts: Vec<(Comb, Compound)> = Vec::new();
    let mut pending = Comb::Descendant;
    loop {
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        if matches!(chars[i], '>' | '+' | '~') {
            if parts.is_empty() {
                return Err(SelectorError(format!("leading combinator in {s:?}")));
            }
            pending = match chars[i] {
                '>' => Comb::Child,
                '+' => Comb::Adjacent,
                _ => Comb::Sibling,
            };
            i += 1;
            while i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            if i >= chars.len() {
                return Err(SelectorError(format!("trailing combinator in {s:?}")));
            }
        }
        let (compound, next) = parse_compound(&chars, i, s)?;
        parts.push((pending, compound));
        pending = Comb::Descendant;
        i = next;
    }
    if parts.is_empty() {
        return Err(SelectorError("empty selector".to_string()));
    }
    Ok(Complex { parts })
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_'
}

fn read_ident(chars: &[char], mut i: usize) -> (String, usize) {
    let start = i;
    while i < chars.len() && is_ident(chars[i]) {
        i += 1;
    }
    (chars[start..i].iter().collect(), i)
}

fn parse_compound(
    chars: &[char],
    mut i: usize,
    whole: &str,
) -> Result<(Compound, usize), SelectorError> {
    let mut c = Compound::default();
    let start = i;
    if i < chars.len() && chars[i] == '*' {
        i += 1;
    } else if i < chars.len() && (chars[i].is_ascii_alphabetic() || chars[i] == '_') {
        let (ident, next) = read_ident(chars, i);
        c.tag = Some(ident.to_ascii_lowercase());
        i = next;
    }
    while i < chars.len() {
        match chars[i] {
            '#' => {
                let (ident, next) = read_ident(chars, i + 1);
                if ident.is_empty() {
                    return Err(SelectorError(format!("bare # in {whole:?}")));
                }
                c.id = Some(ident);
                i = next;
            }
            '.' => {
                let (ident, next) = read_ident(chars, i + 1);
                if ident.is_empty() {
                    return Err(SelectorError(format!("bare . in {whole:?}")));
                }
                c.classes.push(ident);
                i = next;
            }
            '[' => {
                let close = chars[i..]
                    .iter()
                    .position(|&ch| ch == ']')
                    .ok_or_else(|| SelectorError(format!("unterminated [ in {whole:?}")))?;
                let inner: String = chars[i + 1..i + close].iter().collect();
                c.attrs.push(parse_attr(&inner, whole)?);
                i += close + 1;
            }
            ':' => {
                if chars.get(i + 1) == Some(&':') {
                    return Err(SelectorError(format!(
                        "pseudo-elements are not selectable: {whole:?}"
                    )));
                }
                let (name, next) = read_ident(chars, i + 1);
                let (arg, after) = if chars.get(next) == Some(&'(') {
                    let mut depth = 0;
                    let mut j = next;
                    loop {
                        match chars.get(j) {
                            Some('(') => depth += 1,
                            Some(')') => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            Some(_) => {}
                            None => {
                                return Err(SelectorError(format!("unterminated ( in {whole:?}")))
                            }
                        }
                        j += 1;
                    }
                    (Some(chars[next + 1..j].iter().collect::<String>()), j + 1)
                } else {
                    (None, next)
                };
                c.pseudos.push(parse_pseudo(&name, arg.as_deref(), whole)?);
                i = after;
            }
            _ => break,
        }
    }
    if i == start {
        return Err(SelectorError(format!(
            "unexpected {:?} in {whole:?}",
            chars.get(i)
        )));
    }
    Ok((c, i))
}

fn parse_attr(inner: &str, whole: &str) -> Result<AttrSel, SelectorError> {
    let inner = inner.trim();
    let ops = [
        ("~=", AttrOp::Includes),
        ("|=", AttrOp::DashMatch),
        ("^=", AttrOp::Prefix),
        ("$=", AttrOp::Suffix),
        ("*=", AttrOp::Substring),
        ("=", AttrOp::Equals),
    ];
    for (tok, op) in ops {
        if let Some(pos) = inner.find(tok) {
            let name = inner[..pos].trim().to_ascii_lowercase();
            let mut value = inner[pos + tok.len()..].trim().to_string();
            let mut ignore_case = false;
            if let Some(stripped) = value
                .strip_suffix(" i")
                .or_else(|| value.strip_suffix(" I"))
            {
                ignore_case = true;
                value = stripped.trim_end().to_string();
            }
            let value = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
                .unwrap_or(&value)
                .to_string();
            if name.is_empty() || !name.chars().all(|c| is_ident(c) || c == ':') {
                return Err(SelectorError(format!("bad attribute name in {whole:?}")));
            }
            return Ok(AttrSel {
                name,
                op,
                value,
                ignore_case,
            });
        }
    }
    if inner.is_empty() || !inner.chars().all(|c| is_ident(c) || c == ':') {
        return Err(SelectorError(format!(
            "bad attribute selector in {whole:?}"
        )));
    }
    Ok(AttrSel {
        name: inner.to_ascii_lowercase(),
        op: AttrOp::Exists,
        value: String::new(),
        ignore_case: false,
    })
}

/// `an+b` (also `odd`, `even`, `n`, `-n+3`, a bare integer) as `(a, b)`.
fn parse_nth(arg: &str, whole: &str) -> Result<(i64, i64), SelectorError> {
    let s: String = arg.chars().filter(|c| !c.is_whitespace()).collect();
    let s = s.to_ascii_lowercase();
    let bad = || SelectorError(format!("bad an+b in {whole:?}"));
    match s.as_str() {
        "odd" => return Ok((2, 1)),
        "even" => return Ok((2, 0)),
        _ => {}
    }
    if let Some(pos) = s.find('n') {
        let a = match &s[..pos] {
            "" | "+" => 1,
            "-" => -1,
            v => v.parse::<i64>().map_err(|_| bad())?,
        };
        let rest = &s[pos + 1..];
        let b = if rest.is_empty() {
            0
        } else {
            rest.trim_start_matches('+')
                .parse::<i64>()
                .map_err(|_| bad())?
        };
        Ok((a, b))
    } else {
        Ok((0, s.parse::<i64>().map_err(|_| bad())?))
    }
}

fn parse_pseudo(name: &str, arg: Option<&str>, whole: &str) -> Result<Pseudo, SelectorError> {
    fn need<'a>(a: Option<&'a str>, name: &str, whole: &str) -> Result<&'a str, SelectorError> {
        a.ok_or_else(|| SelectorError(format!(":{name} needs an argument in {whole:?}")))
    }
    Ok(match name.to_ascii_lowercase().as_str() {
        "first-child" => Pseudo::FirstChild,
        "last-child" => Pseudo::LastChild,
        "only-child" => Pseudo::OnlyChild,
        "first-of-type" => Pseudo::FirstOfType,
        "last-of-type" => Pseudo::LastOfType,
        "nth-child" => {
            let (a, b) = parse_nth(need(arg, name, whole)?, whole)?;
            Pseudo::NthChild(a, b)
        }
        "nth-last-child" => {
            let (a, b) = parse_nth(need(arg, name, whole)?, whole)?;
            Pseudo::NthLastChild(a, b)
        }
        "nth-of-type" => {
            let (a, b) = parse_nth(need(arg, name, whole)?, whole)?;
            Pseudo::NthOfType(a, b)
        }
        "not" => {
            let inner = need(arg, name, whole)?;
            let mut compounds = Vec::new();
            for member in split_top_level(inner, ',') {
                let chars: Vec<char> = member.trim().chars().collect();
                let (c, end) = parse_compound(&chars, 0, whole)?;
                if end != chars.len() {
                    return Err(SelectorError(format!(
                        ":not() takes simple selectors only: {whole:?}"
                    )));
                }
                compounds.push(c);
            }
            Pseudo::Not(compounds)
        }
        "checked" => Pseudo::Checked,
        "disabled" => Pseudo::Disabled,
        "enabled" => Pseudo::Enabled,
        "empty" => Pseudo::Empty,
        "root" => Pseudo::Root,
        "focus" => Pseudo::Focus,
        other => {
            return Err(SelectorError(format!(
                "unsupported pseudo-class :{other} in {whole:?}"
            )))
        }
    })
}

/// Everything matching needs besides the document.
#[derive(Clone, Copy)]
pub(in crate::cdp) struct Ctx<'a> {
    pub doc: &'a Document,
    pub focused: Option<usize>,
}

fn parent_of(doc: &Document, idx: usize) -> Option<usize> {
    doc.elements.get(idx)?.node.parent
}

fn element_siblings(doc: &Document, idx: usize) -> Vec<usize> {
    match parent_of(doc, idx).and_then(|p| doc.elements.get(p)) {
        Some(p) => p
            .node
            .children
            .iter()
            .filter_map(|c| match c {
                ChildRef::Element(e) => Some(*e),
                ChildRef::Text(_) => None,
            })
            .collect(),
        None => vec![idx],
    }
}

fn nth_matches(a: i64, b: i64, position: i64) -> bool {
    if a == 0 {
        return position == b;
    }
    let diff = position - b;
    diff % a == 0 && diff / a >= 0
}

fn attr_matches(sel: &AttrSel, value: Option<&str>) -> bool {
    let Some(v) = value else { return false };
    if sel.op == AttrOp::Exists {
        return true;
    }
    let (v, want) = if sel.ignore_case {
        (v.to_ascii_lowercase(), sel.value.to_ascii_lowercase())
    } else {
        (v.to_string(), sel.value.clone())
    };
    match sel.op {
        AttrOp::Exists => true,
        AttrOp::Equals => v == want,
        AttrOp::Includes => v.split_whitespace().any(|t| t == want),
        AttrOp::DashMatch => v == want || v.starts_with(&format!("{want}-")),
        AttrOp::Prefix => !want.is_empty() && v.starts_with(&want),
        AttrOp::Suffix => !want.is_empty() && v.ends_with(&want),
        AttrOp::Substring => !want.is_empty() && v.contains(&want),
    }
}

fn compound_matches(cx: Ctx<'_>, idx: usize, c: &Compound) -> bool {
    let doc = cx.doc;
    let Some(el) = doc.elements.get(idx) else {
        return false;
    };
    if let Some(t) = &c.tag {
        if !el.tag_name.eq_ignore_ascii_case(t) {
            return false;
        }
    }
    if let Some(id) = &c.id {
        if el.attr("id") != Some(id.as_str()) && el.id.as_deref() != Some(id.as_str()) {
            return false;
        }
    }
    let class_attr = el.attr("class").unwrap_or("");
    for class in &c.classes {
        if !class_attr.split_whitespace().any(|t| t == class) && !el.has_class(class) {
            return false;
        }
    }
    for a in &c.attrs {
        let value = if a.name == "id" {
            el.id.as_deref().or_else(|| el.attr("id"))
        } else {
            el.attr(&a.name)
        };
        if !attr_matches(a, value) {
            return false;
        }
    }
    c.pseudos.iter().all(|p| pseudo_matches(cx, idx, p))
}

fn pseudo_matches(cx: Ctx<'_>, idx: usize, p: &Pseudo) -> bool {
    let doc = cx.doc;
    let Some(el) = doc.elements.get(idx) else {
        return false;
    };
    let sibs = element_siblings(doc, idx);
    let pos = sibs
        .iter()
        .position(|&s| s == idx)
        .map_or(1, |p| p as i64 + 1);
    let total = sibs.len() as i64;
    let same_type: Vec<usize> = sibs
        .iter()
        .copied()
        .filter(|&s| {
            doc.elements
                .get(s)
                .is_some_and(|e| e.tag_name.eq_ignore_ascii_case(&el.tag_name))
        })
        .collect();
    let type_pos = same_type
        .iter()
        .position(|&s| s == idx)
        .map_or(1, |p| p as i64 + 1);
    let type_total = same_type.len() as i64;
    match p {
        Pseudo::FirstChild => pos == 1,
        Pseudo::LastChild => pos == total,
        Pseudo::OnlyChild => total == 1,
        Pseudo::NthChild(a, b) => nth_matches(*a, *b, pos),
        Pseudo::NthLastChild(a, b) => nth_matches(*a, *b, total - pos + 1),
        Pseudo::NthOfType(a, b) => nth_matches(*a, *b, type_pos),
        Pseudo::FirstOfType => type_pos == 1,
        Pseudo::LastOfType => type_pos == type_total,
        Pseudo::Not(list) => !list.iter().any(|c| compound_matches(cx, idx, c)),
        Pseudo::Checked => el.attr("checked").is_some() || el.attr("selected").is_some(),
        Pseudo::Disabled => el.attr("disabled").is_some(),
        Pseudo::Enabled => {
            matches!(
                el.tag_name.to_ascii_lowercase().as_str(),
                "input" | "button" | "select" | "textarea" | "option" | "optgroup" | "fieldset"
            ) && el.attr("disabled").is_none()
        }
        Pseudo::Empty => el.node.children.is_empty(),
        Pseudo::Root => doc.document_element == Some(idx),
        Pseudo::Focus => cx.focused == Some(idx),
    }
}

fn complex_matches(cx: Ctx<'_>, idx: usize, cx_sel: &Complex) -> bool {
    match_from(cx, idx, &cx_sel.parts, cx_sel.parts.len() - 1)
}

fn match_from(cx: Ctx<'_>, idx: usize, parts: &[(Comb, Compound)], at: usize) -> bool {
    if !compound_matches(cx, idx, &parts[at].1) {
        return false;
    }
    if at == 0 {
        return true;
    }
    let doc = cx.doc;
    match parts[at].0 {
        Comb::Child => parent_of(doc, idx).is_some_and(|p| match_from(cx, p, parts, at - 1)),
        Comb::Descendant => {
            let mut cur = parent_of(doc, idx);
            while let Some(p) = cur {
                if match_from(cx, p, parts, at - 1) {
                    return true;
                }
                cur = parent_of(doc, p);
            }
            false
        }
        Comb::Adjacent => {
            let sibs = element_siblings(doc, idx);
            sibs.iter()
                .position(|&s| s == idx)
                .and_then(|p| p.checked_sub(1))
                .and_then(|p| sibs.get(p))
                .is_some_and(|&prev| match_from(cx, prev, parts, at - 1))
        }
        Comb::Sibling => {
            let sibs = element_siblings(doc, idx);
            let pos = sibs.iter().position(|&s| s == idx).unwrap_or(0);
            sibs[..pos]
                .iter()
                .any(|&prev| match_from(cx, prev, parts, at - 1))
        }
    }
}

impl SelectorList {
    pub(in crate::cdp) fn matches(&self, cx: Ctx<'_>, idx: usize) -> bool {
        self.0.iter().any(|c| complex_matches(cx, idx, c))
    }

    /// Every descendant of `root` (document order) matching the list.
    pub(in crate::cdp) fn select_all(&self, cx: Ctx<'_>, root: Option<usize>) -> Vec<usize> {
        let mut out = Vec::new();
        let start = root.or(cx.doc.document_element);
        let Some(start) = start else { return out };
        if root.is_none() && self.matches(cx, start) {
            out.push(start);
        }
        cx.doc.walk_children(start, &mut |idx, _| {
            if self.matches(cx, idx) {
                out.push(idx);
            }
        });
        out
    }
}

pub(in crate::cdp) fn select_all(
    cx: Ctx<'_>,
    root: Option<usize>,
    selector: &str,
) -> Result<Vec<usize>, SelectorError> {
    Ok(parse(selector)?.select_all(cx, root))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> Document {
        crate::headless::build_dom_tree(
            r#"<html><body>
<ul id="l"><li class="a first">1</li><li class="a">2</li><li>3</li></ul>
<a href="https://x.test/p" data-k="v w" id="lnk">x</a>
<input id="c" type="checkbox" checked><input id="d" type="text" disabled>
<div><p>one</p><span>s</span><p>two</p></div>
</body></html>"#,
            "about:blank",
        )
    }

    fn q(d: &Document, sel: &str) -> Vec<String> {
        let cx = Ctx {
            doc: d,
            focused: None,
        };
        select_all(cx, None, sel)
            .unwrap()
            .into_iter()
            .map(|i| {
                let e = &d.elements[i];
                format!(
                    "{}{}",
                    e.tag_name,
                    e.id.as_deref().map(|x| format!("#{x}")).unwrap_or_default()
                )
            })
            .collect()
    }

    #[test]
    fn supports_attributes_pseudos_and_combinators() {
        let d = doc();
        assert_eq!(q(&d, "a[href]"), ["a#lnk"]);
        assert_eq!(q(&d, "a[href^='https://x']"), ["a#lnk"]);
        assert_eq!(q(&d, "a[data-k~=w]"), ["a#lnk"]);
        assert_eq!(q(&d, "a[href=\"nope\"]"), Vec::<String>::new());
        assert_eq!(q(&d, "li:nth-child(2)"), ["li"]);
        assert_eq!(q(&d, "li:first-child, li:last-child").len(), 2);
        assert_eq!(q(&d, "ul > li.a").len(), 2);
        assert_eq!(q(&d, "li.first + li").len(), 1);
        assert_eq!(q(&d, "li.first ~ li").len(), 2);
        assert_eq!(q(&d, "p:nth-of-type(2)").len(), 1);
        assert_eq!(q(&d, "li:not(.a)").len(), 1);
        assert_eq!(q(&d, "li:nth-child(-n+2)").len(), 2);
        assert_eq!(
            q(&d, "body > li").len(),
            0,
            "li is a child of ul, not of body"
        );
        assert_eq!(q(&d, "ul > li").len(), 3);
        assert_eq!(q(&d, "input:checked"), ["input#c"]);
        assert_eq!(q(&d, "input:disabled"), ["input#d"]);
        assert_eq!(q(&d, "div p").len(), 2);
        assert_eq!(q(&d, "*").len() > 8, true);
    }

    #[test]
    fn unsupported_syntax_is_an_error_not_an_empty_match() {
        for bad in [
            "a:hover",
            "p::before",
            "div:has(p)",
            "a:is(b)",
            "",
            "a,",
            "> p",
            "p >",
            "[x",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} must be rejected");
        }
    }
}
