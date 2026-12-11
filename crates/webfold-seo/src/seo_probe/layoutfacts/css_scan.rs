//! Facts read from raw stylesheet text: block splitting, `@media` flattening, `@font-face`, rule bytes,
//! unused rules, colours, focus styles. The cascade itself is `crate::css`; this module only reads text.

use super::elements::{own_text_chars, Views};
use super::{CssFacts, FontFaceFact};
use crate::css::media::MediaQueryList;
use crate::css::selector::{
    parse_selector_list_checked, selector_matches, Combinator, PseudoClass, Selector,
};
use crate::css::{parse_css_color, parse_declaration_block, MediaFeatures, Rgba};
use crate::dom::Document;

/// Nesting depth followed in `@media` and other grouping rules.
pub(super) const MAX_DEPTH: usize = 8;
/// At-rules with a block whose body holds ordinary rules (besides `@media`, which is flattened).
const GROUPING: [&str; 6] = [
    "@supports",
    "@layer",
    "@container",
    "@scope",
    "@document",
    "@starting-style",
];
/// Selector-to-element match attempts for the unused-rule check, per page.
const UNUSED_BUDGET: usize = 3_000_000;
const MAX_COLORS: usize = 500;
const MAX_FOCUS_SELECTORS: usize = 200;

/// One statement (`@import ...;`) or block (`sel { ... }`) of a rule list.
pub(super) struct Item<'a> {
    pub prelude: &'a str,
    pub body: Option<&'a str>,
    /// Bytes the item occupies in the source, prelude and block included.
    pub len: usize,
}

/// Remove `/* ... */` comments. An unterminated comment runs to the end of the text.
pub(super) fn strip_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    loop {
        let Some(at) = rest.find("/*") else { break };
        out.push_str(&rest[..at]);
        match rest[at + 2..].find("*/") {
            Some(end) => rest = &rest[at + 2 + end + 2..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Index just past the closing quote of the string starting at `i`, or the end of the text.
fn skip_string(b: &[u8], mut i: usize) -> usize {
    let q = b[i];
    i += 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            c if c == q => return i + 1,
            _ => i += 1,
        }
    }
    b.len()
}

/// Index just past the `}` that closes the `{` at `open`, or `None` when it never closes.
pub(super) fn block_end(b: &[u8], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                i = skip_string(b, i);
                continue;
            }
            b'\\' => {
                i += 2;
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The trimmed text of `css[start..end]` and the number of leading bytes trimmed.
fn trimmed(css: &str, start: usize, end: usize) -> (&str, usize) {
    let raw = &css[start..end];
    let text = raw.trim();
    let lead = raw.len() - raw.trim_start().len();
    (text, lead)
}

/// Split a rule list into its top-level items. Strings, parentheses and nested blocks are respected.
/// `css` must be comment-free.
pub(super) fn items(css: &str) -> Vec<Item<'_>> {
    let b = css.as_bytes();
    let mut out = Vec::new();
    let (mut i, mut start, mut paren) = (0usize, 0usize, 0i32);
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                i = skip_string(b, i);
                continue;
            }
            b'\\' => {
                i += 2;
                continue;
            }
            b'(' => paren += 1,
            b')' => paren = (paren - 1).max(0),
            b';' if paren == 0 => {
                let (prelude, lead) = trimmed(css, start, i);
                out.push(Item {
                    prelude,
                    body: None,
                    len: i + 1 - (start + lead),
                });
                start = i + 1;
            }
            b'{' if paren == 0 => {
                let Some(end) = block_end(b, i) else { break };
                let (prelude, lead) = trimmed(css, start, i);
                out.push(Item {
                    prelude,
                    body: Some(&css[i + 1..end - 1]),
                    len: end - (start + lead),
                });
                start = end;
                i = end;
                continue;
            }
            b'}' if paren == 0 => start = i + 1,
            _ => {}
        }
        i += 1;
    }
    out
}

/// The lower-case keyword of a prelude: `@media` for `@media (x) {`, the first word otherwise.
pub(super) fn keyword(prelude: &str) -> String {
    prelude
        .split(|c: char| c.is_whitespace() || c == '(' || c == '{')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn nests(prelude: &str) -> bool {
    let kw = keyword(prelude);
    kw == "@media" || GROUPING.contains(&kw.as_str())
}

/// A statement or block found by [`walk`].
pub(super) struct Found<'a> {
    pub prelude: &'a str,
    pub body: Option<&'a str>,
    pub len: usize,
}

impl Found<'_> {
    /// True for a style rule (a block whose prelude is a selector list).
    fn is_style_rule(&self) -> bool {
        self.body.is_some() && !self.prelude.is_empty() && !self.prelude.starts_with('@')
    }
}

/// Every item of `css`, nested `@media` and grouping rules included, in source order.
pub(super) fn walk(css: &str) -> Vec<Found<'_>> {
    let mut out = Vec::new();
    walk_into(css, 0, &mut out);
    out
}

fn walk_into<'a>(css: &'a str, depth: usize, out: &mut Vec<Found<'a>>) {
    if depth > MAX_DEPTH {
        return;
    }
    for it in items(css) {
        out.push(Found {
            prelude: it.prelude,
            body: it.body,
            len: it.len,
        });
        match it.body {
            Some(body) if it.prelude.starts_with('@') && nests(it.prelude) => {
                walk_into(body, depth + 1, out);
            }
            _ => {}
        }
    }
}

/// The media features that `@media` conditions are resolved against for one viewport.
pub(super) fn media_for(width: i64, height: i64) -> MediaFeatures {
    MediaFeatures {
        width: u32::try_from(width).unwrap_or(0),
        height: u32::try_from(height).unwrap_or(0),
        ..MediaFeatures::default()
    }
}

/// `css` with every `@media` block resolved against `media`: blocks that match are kept (their rules
/// unwrapped), the others are dropped. Grouping rules keep their prelude; other at-rules and style
/// rules are copied verbatim. The result has no `@media` left, so one sheet serves the viewport.
pub(super) fn flatten_media(css: &str, media: &MediaFeatures, depth: usize) -> String {
    let mut out = String::new();
    if depth > MAX_DEPTH {
        return out;
    }
    for it in items(css) {
        let Some(body) = it.body else {
            if !it.prelude.is_empty() {
                out.push_str(it.prelude);
                out.push_str(";\n");
            }
            continue;
        };
        let kw = keyword(it.prelude);
        if kw == "@media" {
            let cond = &it.prelude["@media".len()..];
            if MediaQueryList::parse(cond).matches(media) {
                out.push_str(&flatten_media(body, media, depth + 1));
            }
        } else if GROUPING.contains(&kw.as_str()) {
            out.push_str(it.prelude);
            out.push('{');
            out.push_str(&flatten_media(body, media, depth + 1));
            out.push_str("}\n");
        } else {
            out.push_str(it.prelude);
            out.push('{');
            out.push_str(body);
            out.push_str("}\n");
        }
    }
    out
}

/// The URL of an `@import` prelude: `url(...)` or a quoted string, quotes removed.
pub(super) fn import_url(prelude: &str) -> Option<String> {
    if keyword(prelude) != "@import" {
        return None;
    }
    let rest = prelude["@import".len()..].trim();
    let raw = if let Some(inner) = rest.strip_prefix("url(") {
        inner.split(')').next().unwrap_or("")
    } else if rest.starts_with(['"', '\'']) {
        rest[1..].split(['"', '\'']).next().unwrap_or("")
    } else {
        return None;
    };
    let url = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    (!url.is_empty()).then(|| url.to_string())
}

/// Top-level tokens of a declaration value: split on whitespace, `,` and `/` outside parentheses.
fn tokens(value: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start: Option<usize> = None;
    for (i, c) in value.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = (depth - 1).max(0),
            c if depth == 0 && (c.is_whitespace() || c == ',' || c == '/') => {
                if let Some(s) = start.take() {
                    out.push(&value[s..i]);
                }
                continue;
            }
            _ => {}
        }
        if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        out.push(&value[s..]);
    }
    out
}

/// `#rrggbb`, or `#rrggbbaa` when the colour is not opaque.
fn hex_of(c: Rgba) -> String {
    let a = (c.a.clamp(0.0, 1.0) * 255.0).round() as u8;
    if a == 255 {
        super::hex_rgb(c.r, c.g, c.b)
    } else {
        format!("{}{a:02x}", super::hex_rgb(c.r, c.g, c.b))
    }
}

fn is_color_prop(p: &str) -> bool {
    p.contains("color")
        || p.starts_with("border")
        || p.starts_with("outline")
        || p.starts_with("background")
        || matches!(p, "box-shadow" | "text-shadow" | "fill" | "stroke")
}

fn push_colors(value: &str, out: &mut Vec<String>) {
    for t in tokens(value) {
        let shown = if let Some(c) = parse_css_color(t) {
            hex_of(c)
        } else if t.starts_with("var(") {
            t.to_string()
        } else {
            continue;
        };
        if out.len() < MAX_COLORS && !out.contains(&shown) {
            out.push(shown);
        }
    }
}

/// The first `url(...)` in a value, quotes removed; the whole value when it has none.
fn first_url(value: &str) -> String {
    let lower = value.to_ascii_lowercase();
    match lower.find("url(") {
        Some(at) => value[at + 4..]
            .split(')')
            .next()
            .unwrap_or("")
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .to_string(),
        None => value.trim().to_string(),
    }
}

fn font_face(body: &str) -> FontFaceFact {
    let mut fact = FontFaceFact::default();
    for (prop, value, _) in parse_declaration_block(body) {
        match prop.as_str() {
            "font-family" => {
                fact.family = value
                    .trim()
                    .trim_matches(|c| c == '"' || c == '\'')
                    .to_string();
            }
            "src" => fact.src = Some(first_url(&value)),
            "font-display" => fact.font_display = Some(value.trim().to_string()),
            _ => {}
        }
    }
    fact
}

/// Selector text for reports: the compounds joined by their combinators.
pub(super) fn selector_text(sel: &Selector) -> String {
    let mut s = String::new();
    for (i, c) in sel.compounds.iter().enumerate() {
        if i > 0 {
            s.push_str(match sel.combinators.get(i - 1) {
                Some(Combinator::Child) => " > ",
                Some(Combinator::NextSibling) => " + ",
                Some(Combinator::SubsequentSibling) => " ~ ",
                _ => " ",
            });
        }
        match &c.type_raw {
            Some(t) => s.push_str(t),
            None if c.universal || (c.id.is_none() && c.classes.is_empty()) => s.push('*'),
            None => {}
        }
        if let Some(id) = &c.id {
            s.push('#');
            s.push_str(id);
        }
        for class in &c.classes {
            s.push('.');
            s.push_str(class);
        }
        for a in &c.attrs {
            s.push('[');
            s.push_str(&a.name);
            s.push(']');
        }
        for p in &c.pseudos {
            s.push(':');
            s.push_str(pseudo_name(p));
        }
    }
    s
}

fn pseudo_name(p: &PseudoClass) -> &'static str {
    match p {
        PseudoClass::Hover => "hover",
        PseudoClass::Active => "active",
        PseudoClass::Focus => "focus",
        PseudoClass::FocusVisible => "focus-visible",
        PseudoClass::FocusWithin => "focus-within",
        PseudoClass::Checked => "checked",
        PseudoClass::Disabled => "disabled",
        PseudoClass::Visited => "visited",
        PseudoClass::FirstChild => "first-child",
        PseudoClass::LastChild => "last-child",
        PseudoClass::Root => "root",
        _ => "other",
    }
}

/// Pseudo-classes that depend on the user or the page state. They are dropped before the unused check.
fn is_dynamic(p: &PseudoClass) -> bool {
    matches!(
        p,
        PseudoClass::Hover
            | PseudoClass::Active
            | PseudoClass::Focus
            | PseudoClass::FocusVisible
            | PseudoClass::FocusWithin
            | PseudoClass::Visited
            | PseudoClass::Target
            | PseudoClass::Checked
            | PseudoClass::Indeterminate
            | PseudoClass::PlaceholderShown
            | PseudoClass::Default
            | PseudoClass::Disabled
            | PseudoClass::Enabled
            | PseudoClass::Required
            | PseudoClass::Optional
            | PseudoClass::ReadOnly
            | PseudoClass::ReadWrite
            | PseudoClass::Defined
    )
}

/// True when a selector can match an element no static document shows (`Never`) or depends on
/// state inside a functional pseudo-class.
fn has_unknowable(sel: &Selector) -> bool {
    sel.compounds.iter().any(|c| {
        c.pseudos.iter().any(|p| {
            matches!(p, PseudoClass::Never)
                || is_dynamic(p)
                || match p {
                    PseudoClass::Is(v) | PseudoClass::Where(v) | PseudoClass::Not(v) => {
                        v.iter().any(has_unknowable)
                    }
                    PseudoClass::NthChildOf(_, v, _) => v.iter().any(has_unknowable),
                    PseudoClass::Has(v) => v.iter().any(|(_, s)| has_unknowable(s)),
                    _ => false,
                }
        })
    })
}

/// The selector with its top-level dynamic pseudo-classes removed, or `None` when it cannot be judged
/// statically.
fn static_part(sel: &Selector) -> Option<Selector> {
    if has_unknowable(sel) {
        return None;
    }
    let mut out = sel.clone();
    for c in &mut out.compounds {
        c.pseudos.retain(|p| !is_dynamic(p));
    }
    Some(out)
}

/// True when a style rule's selectors match no element. Only the first `budget` attempts run; once the
/// budget is spent `truncated` is set and the rule counts as used.
fn rule_unused(
    doc: &Document,
    elements: &[usize],
    prelude: &str,
    budget: &mut usize,
    truncated: &mut bool,
) -> bool {
    let (sels, dropped) = parse_selector_list_checked(prelude);
    if !dropped.is_empty() || sels.is_empty() {
        return false;
    }
    let mut parts = Vec::with_capacity(sels.len());
    for s in &sels {
        match static_part(s) {
            Some(p) => parts.push(p),
            None => return false,
        }
    }
    for part in &parts {
        for &el in elements {
            if *budget == 0 {
                *truncated = true;
                return false;
            }
            *budget -= 1;
            if selector_matches(doc, el, part) {
                return false;
            }
        }
    }
    true
}

/// Byte offset of the slice `part` inside `whole` (`part` must borrow from `whole`).
fn offset_in(whole: &str, part: &str) -> usize {
    (part.as_ptr() as usize).saturating_sub(whole.as_ptr() as usize)
}

/// The first `url(...)` of a declared value, quotes removed. `None` when the value has none (`none`,
/// gradients, plain keywords).
pub(super) fn css_url(value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    let at = lower.find("url(")?;
    let inner = value[at + 4..].split(')').next().unwrap_or("");
    let url = inner.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    (!url.is_empty()).then(|| url.to_string())
}

/// Collect the stylesheet facts. `raw` is the comment-stripped text in cascade order, `order` the
/// elements in document order. `spans` are the byte ranges of the sheets in `raw`, in the order the caller
/// lists them. Returns the facts and, per span, the bytes of its rules that match no element (the same
/// pass that fills `CssFacts::unused_rule_bytes`).
pub(super) fn css_facts(
    v: &Views<'_>,
    raw: &str,
    order: &[usize],
    import_depth: usize,
    spans: &[(usize, usize)],
) -> (CssFacts, Vec<usize>) {
    let found = walk(raw);
    let mut facts = CssFacts {
        import_chain_depth: import_depth,
        ..CssFacts::default()
    };
    let mut media_seen: Vec<String> = Vec::new();
    // (prelude, len, byte offset in raw) of every style rule.
    let mut rules: Vec<(&str, usize, usize)> = Vec::new();
    let mut families: Vec<String> = Vec::new();
    // (selector text, selectors, declarations) of each style rule, for the focus checks.
    let mut focus_rules: Vec<(Vec<String>, Vec<Selector>, Vec<(String, String)>)> = Vec::new();
    for f in &found {
        if keyword(f.prelude) == "@media" {
            let cond = f.prelude["@media".len()..].trim().to_string();
            if cond.to_ascii_lowercase().contains("prefers-reduced-motion") {
                facts.has_reduced_motion_query = true;
            }
            if !media_seen.contains(&cond) && media_seen.len() < 200 {
                media_seen.push(cond);
            }
        }
        if let (Some(body), "@font-face") = (f.body, keyword(f.prelude).as_str()) {
            if facts.font_face.len() < 200 {
                facts.font_face.push(font_face(body));
            }
            continue;
        }
        if !f.is_style_rule() {
            continue;
        }
        facts.total_rule_bytes += f.len;
        rules.push((f.prelude, f.len, offset_in(raw, f.prelude)));
        let decls: Vec<(String, String, bool)> = parse_declaration_block(f.body.unwrap_or(""));
        for (prop, value, _) in &decls {
            if prop.starts_with("animation") || prop.starts_with("transition") {
                facts.has_animation_or_transition = true;
            }
            if is_color_prop(prop) {
                push_colors(value, &mut facts.colors);
            }
            if prop == "font-family" {
                for name in value.split(',') {
                    let name = name.trim().trim_matches(|c| c == '"' || c == '\'').trim();
                    if !name.is_empty() && !families.iter().any(|f| f == name) {
                        families.push(name.to_string());
                    }
                }
            }
        }
        let (sels, _) = parse_selector_list_checked(f.prelude);
        let texts = sels.iter().map(selector_text).collect();
        let plain: Vec<(String, String)> = decls.into_iter().map(|(p, v, _)| (p, v)).collect();
        focus_rules.push((texts, sels, plain));
    }
    facts.media_queries = media_seen;
    facts.font_families = families;
    facts.focus_outline_removed = focus_outline_removed(&focus_rules);
    facts.link_decoration_removed = link_decoration_removed(v, order);
    let mut budget = UNUSED_BUDGET;
    let mut truncated = false;
    let flags: Vec<bool> = rules
        .iter()
        .map(|&(prelude, _, _)| {
            !truncated && rule_unused(v.doc, order, prelude, &mut budget, &mut truncated)
        })
        .collect();
    facts.unused_rule_bytes = rules
        .iter()
        .zip(&flags)
        .filter(|(_, unused)| **unused)
        .map(|((_, len, _), _)| *len)
        .sum();
    facts.unused_check_truncated = truncated;
    let per_span = spans
        .iter()
        .map(|&(start, end)| {
            rules
                .iter()
                .zip(&flags)
                .filter(|((_, _, at), unused)| **unused && *at >= start && *at < end)
                .map(|((_, len, _), _)| *len)
                .sum()
        })
        .collect();
    (facts, per_span)
}

fn has_pseudo(sels: &[Selector], want: fn(&PseudoClass) -> bool) -> bool {
    sels.iter()
        .any(|s| s.compounds.iter().any(|c| c.pseudos.iter().any(want)))
}

fn removes_outline(decls: &[(String, String)]) -> bool {
    decls.iter().any(|(p, v)| {
        let v = v.trim().to_ascii_lowercase();
        match p.as_str() {
            "outline" => matches!(v.as_str(), "none" | "0" | "0px"),
            "outline-style" => v == "none",
            "outline-width" => matches!(v.as_str(), "0" | "0px"),
            _ => false,
        }
    })
}

fn replaces_focus(decls: &[(String, String)]) -> bool {
    decls.iter().any(|(p, v)| match p.as_str() {
        "box-shadow" | "border" | "border-color" | "background" | "background-color" => true,
        "outline" => !matches!(v.trim().to_ascii_lowercase().as_str(), "none" | "0" | "0px"),
        _ => false,
    })
}

fn focus_outline_removed(
    rules: &[(Vec<String>, Vec<Selector>, Vec<(String, String)>)],
) -> Vec<String> {
    let replaced = rules.iter().any(|(_, sels, decls)| {
        has_pseudo(sels, |p| {
            matches!(p, PseudoClass::Focus | PseudoClass::FocusVisible)
        }) && replaces_focus(decls)
    });
    if replaced {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for (texts, sels, decls) in rules {
        if has_pseudo(sels, |p| matches!(p, PseudoClass::Focus)) && removes_outline(decls) {
            let text = texts.join(", ");
            if out.len() < MAX_FOCUS_SELECTORS && !out.contains(&text) {
                out.push(text);
            }
        }
    }
    out
}

/// True when some link with text computes `text-decoration` (or `-line`) to `none`.
fn link_decoration_removed(v: &Views<'_>, order: &[usize]) -> bool {
    order.iter().any(|&idx| {
        let el = &v.doc.elements[idx];
        if !el.tag_name.eq_ignore_ascii_case("a") || el.attr("href").is_none() {
            return false;
        }
        if own_text_chars(v.doc, idx) == 0 {
            return false;
        }
        let cs = v.desk.style(idx);
        ["text-decoration-line", "text-decoration"]
            .iter()
            .any(|p| cs.get(p).is_some_and(|val| val.contains("none")))
    })
}
