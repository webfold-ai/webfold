//! webfold CSS — a bounded selector + cascade engine.
//!
//! This module owns:
//!   1. A hand-rolled CSS parser (`parse_stylesheet`): top-level-aware declaration splitting
//!      (`;` inside `url(data:...;base64,...)` or strings does not split), `/* */` comments
//!      stripped, `!important` recorded, custom properties (`--x`) preserved, and the at-rules
//!      `@media` (evaluated, see [`media`]) and `@layer` (ordered) understood. Every other
//!      at-rule (`@import`, `@supports`, `@font-face`, `@keyframes`, `@container`, ...) is
//!      skipped wholesale without corrupting the rules around it.
//!   2. Selector matching ([`selector`]): compound selectors, attribute selectors, the four
//!      combinators with backtracking, and the structural / state pseudo-classes listed there.
//!      `:hover`, `:focus`, `:focus-visible`, `:active` only match when the caller forces them
//!      through a [`StateSet`] (see [`computed_style_with_state`]).
//!   3. The cascade ([`cascade_declarations`], [`cascade_full`]): origin and importance
//!      (`UA normal < author normal < inline normal < author !important < inline !important <
//!      UA !important`), cascade layers (unlayered beats layered for normal declarations, the
//!      order inverts for `!important`), specificity, then source order.
//!   4. Computed style ([`computed`]): shorthand expansion, inheritance, `var()`, relative
//!      `font-size`, plus a small user-agent stylesheet ([`ua_stylesheet`]).
//!
//! **Explicitly out of scope** (documented, not silently approximated):
//!   - Pseudo-elements (`::before`), `:has()`, CSS nesting (`&`) — such selectors fail to parse
//!     and are recorded in `Stylesheet::dropped_selectors`; nested rules inside a declaration
//!     block are discarded.
//!   - `@supports`, `@container`, `@scope`, `@import` (including one inside a fetched
//!     stylesheet) — [`collect_stylesheet`] reads `<style>` blocks and the fetched text of
//!     `<link rel="stylesheet">` elements, nothing more.
//!   - Sub-layer ordering relative to siblings (nested layers are ordered by first appearance).
//!   - `layout.rs` consumes [`cascade_declarations`] but then applies the inline `style=""`
//!     attribute last, so there an author `!important` rule cannot beat a *normal* inline
//!     declaration. [`computed_style`] (used by `a11y`) orders inline correctly.
//!
//! Selector matching is the one implementation used by the layout cascade, DOM automation
//! (`select_first`/`select_all`, used by `headless::query_selector` and
//! `cdp::query_selector_idx`) and the accessibility audit.

use crate::dom::Document;
use std::sync::OnceLock;

pub mod color;
pub mod computed;
pub mod initial;
pub mod media;
pub mod selector;

pub use color::{parse_css_color, parse_length_px, Rgba};
pub use computed::{
    computed_style, computed_style_matching, computed_style_with_state, ComputedStyle,
    StyleResolver, VISUAL_PROPERTIES,
};
pub use media::{ColorScheme, MediaFeatures, MediaQueryList};
pub use selector::{
    natively_disabled, parse_selector_list, parse_selector_list_checked, selector_matches,
    selector_matches_with, AttrOp, AttrSelector, Combinator, Compound, MatchState, Nth,
    PseudoClass, Selector, Specificity, StateSet,
};

// ─────────────────────────────────────────────────────────────────────────────
// §1. STYLESHEET — parsed `<style>` text: rules, each a selector list + declaration list.
// ─────────────────────────────────────────────────────────────────────────────

/// Where a stylesheet sits in the cascade. The user origin is not modelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Origin {
    UserAgent,
    #[default]
    Author,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<(String, String)>,
    /// Position among rules in this stylesheet, in source (document) order — the cascade's
    /// tiebreaker when two rules share specificity (later wins).
    pub source_order: usize,
    /// `important[i]` is true when `declarations[i]` carried `!important`.
    pub important: Vec<bool>,
    /// Every enclosing `@media` condition; the rule applies only if all of them match.
    pub media: Vec<MediaQueryList>,
    /// Index into `Stylesheet::layers` for rules inside `@layer`, `None` when unlayered.
    pub layer: Option<usize>,
}

#[derive(Debug, Clone, Default)]
pub struct Stylesheet {
    pub rules: Vec<Rule>,
    /// `@property` registrations (and, after `collect_stylesheet`, `CSS.registerProperty` ones).
    pub properties: Vec<PropertyDef>,
    /// The medium `@media` conditions are evaluated against. Set this to thread an emulated
    /// medium (`Emulation.setEmulatedMedia`, viewport size) through the cascade.
    pub media: MediaFeatures,
    pub origin: Origin,
    /// Selector-list members that failed to parse (unsupported syntax), verbatim.
    pub dropped_selectors: Vec<String>,
    /// Layer names in order of first appearance.
    pub layers: Vec<String>,
}

impl Stylesheet {
    /// Builder: evaluate this sheet's `@media` rules against `media`.
    pub fn with_media(mut self, media: MediaFeatures) -> Stylesheet {
        self.media = media;
        self
    }
}

/// Strip `/* ... */` comments. Copies whole `&str` slices between comment boundaries rather
/// than rebuilding byte-by-byte, so multi-byte UTF-8 content survives untouched — the only
/// bytes this function inspects (`/`, `*`) are single-byte ASCII, so slicing at their offsets
/// is always on a valid UTF-8 boundary regardless of what other bytes are in the string.
fn strip_css_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let bytes = css.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    let mut chunk_start = 0;
    while i < n {
        if i + 1 < n && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            out.push_str(&css[chunk_start..i]);
            let mut j = i + 2;
            while j + 1 < n && !(bytes[j] == b'*' && bytes[j + 1] == b'/') {
                j += 1;
            }
            i = (j + 2).min(n);
            chunk_start = i;
        } else {
            i += 1;
        }
    }
    out.push_str(&css[chunk_start..n]);
    out
}

/// Index just past the `}` matching the `{` at `open_at`, honouring strings, parentheses and
/// nested braces. `None` when the block never closes.
fn matching_brace(css: &str, open_at: usize) -> Option<usize> {
    let b = css.as_bytes();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut i = open_at;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == b'\\' {
                i += 1;
            } else if c == q {
                quote = None;
            }
        } else {
            match c {
                b'"' | b'\'' => quote = Some(c),
                b'\\' => i += 1,
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i + 1);
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

/// Split a declaration block body into `(property, value, important)` triples. Splits only on
/// top-level `;` (not inside `()`/strings) and discards nested `{ ... }` blocks.
pub fn parse_declaration_block(body: &str) -> Vec<(String, String, bool)> {
    let b = body.as_bytes();
    let mut out = Vec::new();
    let mut paren = 0i32;
    let mut quote: Option<u8> = None;
    let mut start = 0;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == b'\\' {
                i += 1;
            } else if c == q {
                quote = None;
            }
        } else {
            match c {
                b'"' | b'\'' => quote = Some(c),
                b'\\' => i += 1,
                b'(' => paren += 1,
                b')' => paren -= 1,
                b'{' if paren <= 0 => {
                    // Nested rule: drop it and the selector text before it.
                    match matching_brace(body, i) {
                        Some(end) => {
                            i = end;
                            start = end;
                            continue;
                        }
                        None => return out,
                    }
                }
                b';' if paren <= 0 => {
                    out.extend(parse_one_declaration(&body[start..i]));
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    out.extend(parse_one_declaration(&body[start..]));
    out
}

fn parse_one_declaration(seg: &str) -> Option<(String, String, bool)> {
    let seg = seg.trim();
    if seg.is_empty() {
        return None;
    }
    let (prop, val) = seg.split_once(':')?;
    let prop = prop.trim();
    if prop.is_empty() {
        return None;
    }
    let prop = if prop.starts_with("--") {
        prop.to_string()
    } else {
        prop.to_ascii_lowercase()
    };
    let mut val = val.trim();
    let mut important = false;
    if let Some(bang) = val.rfind('!') {
        if val[bang + 1..].trim().eq_ignore_ascii_case("important") {
            important = true;
            val = val[..bang].trim_end();
        }
    }
    if val.is_empty() {
        return None;
    }
    Some((prop, val.to_string(), important))
}

/// A registered custom property: its syntax, whether it inherits and its initial value.
#[derive(Debug, Clone, PartialEq)]
pub struct PropertyDef {
    pub name: String,
    pub syntax: String,
    pub inherits: bool,
    pub initial: Option<String>,
}

struct ParseCtx {
    properties: Vec<PropertyDef>,
    origin: Origin,
    source_order: usize,
    layers: Vec<String>,
    dropped: Vec<String>,
}

impl ParseCtx {
    fn layer_index(&mut self, name: &str, parent: Option<usize>) -> usize {
        let full = match parent {
            Some(p) => format!("{}.{}", self.layers[p], name),
            None => name.to_string(),
        };
        if let Some(i) = self.layers.iter().position(|l| *l == full) {
            return i;
        }
        self.layers.push(full);
        self.layers.len() - 1
    }
}

/// Scan the prelude of an at-rule starting at `at` up to its `{` or `;`. Returns
/// `(prelude, body, next_index)`; `body` is `None` for a statement at-rule.
fn scan_at_rule(css: &str, at: usize) -> (&str, Option<&str>, usize) {
    let b = css.as_bytes();
    let mut paren = 0i32;
    let mut quote: Option<u8> = None;
    let mut i = at;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == b'\\' {
                i += 1;
            } else if c == q {
                quote = None;
            }
        } else {
            match c {
                b'"' | b'\'' => quote = Some(c),
                b'(' => paren += 1,
                b')' => paren -= 1,
                b';' if paren <= 0 => return (&css[at..i], None, i + 1),
                b'{' if paren <= 0 => {
                    return match matching_brace(css, i) {
                        Some(end) => (&css[at..i], Some(&css[i + 1..end - 1]), end),
                        None => (&css[at..i], None, css.len()),
                    };
                }
                _ => {}
            }
        }
        i += 1;
    }
    (&css[at..], None, css.len())
}

fn parse_block(
    css: &str,
    ctx: &mut ParseCtx,
    media: &[MediaQueryList],
    layer: Option<usize>,
    rules: &mut Vec<Rule>,
) {
    let b = css.as_bytes();
    let n = b.len();
    let mut i = 0;
    while i < n {
        while i < n && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n {
            break;
        }
        if b[i] == b'@' {
            let (prelude, body, next) = scan_at_rule(css, i);
            i = next;
            let lower = prelude.to_ascii_lowercase();
            let (name, rest) = match lower.split_once(|c: char| c.is_whitespace() || c == '(') {
                Some((nm, _)) => (nm.to_string(), prelude[nm.len()..].trim()),
                None => (lower.clone(), ""),
            };
            match (name.as_str(), body) {
                ("@media", Some(body)) => {
                    let mut stack = media.to_vec();
                    stack.push(MediaQueryList::parse(rest));
                    parse_block(body, ctx, &stack, layer, rules);
                }
                ("@property", Some(body)) => {
                    let mut def = PropertyDef {
                        name: rest.trim().to_string(),
                        syntax: "*".into(),
                        inherits: false,
                        initial: None,
                    };
                    for (p, v, _) in parse_declaration_block(body) {
                        let v = v.trim().trim_matches(|c| c == '"' || c == '\'').to_string();
                        match p.as_str() {
                            "syntax" => def.syntax = v,
                            "inherits" => def.inherits = v.eq_ignore_ascii_case("true"),
                            "initial-value" => def.initial = Some(v),
                            _ => {}
                        }
                    }
                    if def.name.starts_with("--") {
                        ctx.properties.push(def);
                    }
                }
                ("@layer", None) => {
                    for nm in rest.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        ctx.layer_index(nm, layer);
                    }
                }
                ("@layer", Some(body)) => {
                    let idx = if rest.is_empty() {
                        let anon = format!("<anonymous#{}>", ctx.layers.len());
                        ctx.layer_index(&anon, layer)
                    } else {
                        ctx.layer_index(rest, layer)
                    };
                    parse_block(body, ctx, media, Some(idx), rules);
                }
                _ => {} // every other at-rule is skipped wholesale
            }
            continue;
        }
        let Some(brace_rel) = css[i..].find('{') else {
            break; // trailing garbage with no rule body — stop
        };
        let sel_text = &css[i..i + brace_rel];
        let open = i + brace_rel;
        let Some(end) = matching_brace(css, open) else {
            break; // unterminated rule — stop rather than misparse the rest as one giant body
        };
        let body = &css[open + 1..end - 1];
        i = end;

        let (selectors, dropped) = selector::parse_selector_list_checked(sel_text);
        ctx.dropped.extend(dropped);
        let parsed = parse_declaration_block(body);
        if selectors.is_empty() || parsed.is_empty() {
            continue;
        }
        let mut declarations = Vec::with_capacity(parsed.len());
        let mut important = Vec::with_capacity(parsed.len());
        for (p, v, imp) in parsed {
            declarations.push((p, v));
            important.push(imp);
        }
        rules.push(Rule {
            selectors,
            declarations,
            source_order: ctx.source_order,
            important,
            media: media.to_vec(),
            layer,
        });
        ctx.source_order += 1;
    }
}

/// Parse a full author stylesheet. See the module doc for what is understood.
pub fn parse_stylesheet(css: &str) -> Stylesheet {
    parse_stylesheet_with_origin(css, Origin::Author)
}

pub fn parse_stylesheet_with_origin(css: &str, origin: Origin) -> Stylesheet {
    let css = strip_css_comments(css);
    let mut ctx = ParseCtx {
        properties: Vec::new(),
        origin,
        source_order: 0,
        layers: Vec::new(),
        dropped: Vec::new(),
    };
    let mut rules = Vec::new();
    parse_block(&css, &mut ctx, &[], None, &mut rules);
    Stylesheet {
        rules,
        properties: ctx.properties,
        media: MediaFeatures::default(),
        origin: ctx.origin,
        dropped_selectors: ctx.dropped,
        layers: ctx.layers,
    }
}

/// The document's author CSS text in document order: each `<style>` element's text content and
/// the fetched text of each `<link rel="stylesheet">` (stored on the document when the link
/// loaded, see `Document::linked_styles`). Interleaving by document position is what makes a
/// rule's `source_order` (and therefore its tiebreak position in the cascade) true across
/// mixed `<style>` and `<link>` sources.
pub fn collected_css(doc: &Document) -> String {
    // Element index -> linked sheet, so a document with many links does not make every
    // element's visit scan the whole list.
    let linked: std::collections::HashMap<usize, &crate::dom::LinkedStyle> =
        doc.linked_styles.iter().map(|(i, s)| (*i, s)).collect();
    fn push(
        doc: &Document,
        idx: usize,
        el: &crate::dom::Element,
        linked: &std::collections::HashMap<usize, &crate::dom::LinkedStyle>,
        css: &mut String,
    ) {
        if el.tag_name.eq_ignore_ascii_case("style") {
            css.push_str(&doc.inner_text(idx));
            css.push('\n');
            return;
        }
        let Some(sheet) = linked.get(&idx) else {
            return;
        };
        if !sheet.meta.applies() {
            return;
        }
        // The `media` attribute becomes an `@media` block, so every consumer evaluates it against
        // its own (emulated) medium rather than this collector guessing one.
        if sheet.meta.media.is_empty() {
            css.push_str(&sheet.css);
            css.push('\n');
        } else {
            css.push_str("@media ");
            css.push_str(&sheet.meta.media);
            css.push_str(" {\n");
            css.push_str(&sheet.css);
            css.push_str("\n}\n");
        }
    }
    let mut css = String::new();
    if let Some(root) = doc.document_element {
        if let Some(el) = doc.elements.get(root) {
            push(doc, root, el, &linked, &mut css);
        }
        doc.walk_children(root, &mut |idx, el| push(doc, idx, el, &linked, &mut css));
    }
    css
}

/// [`collected_css`] parsed as one stylesheet.
pub fn collect_stylesheet(doc: &Document) -> Stylesheet {
    let css = collected_css(doc);
    let mut sheet = parse_stylesheet(&css);
    sheet
        .properties
        .extend(doc.registered_props.iter().cloned());
    sheet
}

/// Does `value` match the registered `syntax` (a `*`, or `|`-separated `<type>` and keyword alternatives)?
pub fn matches_syntax(syntax: &str, value: &str) -> bool {
    let v = value.trim();
    let syn = syntax.trim();
    if syn == "*" || syn.is_empty() {
        return true;
    }
    syn.split('|').any(|alt| {
        let alt = alt.trim();
        let (alt, multi) = alt.strip_suffix('+').map_or((alt, false), |a| (a, true));
        let one = |s: &str| -> bool {
            let s = s.trim();
            match alt {
                "<length>" => color::parse_length_px(s, 16.0).is_some() && !s.ends_with('%'),
                "<number>" => s.parse::<f64>().is_ok(),
                "<integer>" => s.parse::<i64>().is_ok(),
                "<percentage>" => s
                    .strip_suffix('%')
                    .is_some_and(|n| n.trim().parse::<f64>().is_ok()),
                "<length-percentage>" => {
                    (color::parse_length_px(s, 16.0).is_some())
                        || s.strip_suffix('%')
                            .is_some_and(|n| n.trim().parse::<f64>().is_ok())
                }
                "<color>" => color::parse_css_color(s).is_some(),
                "<angle>" => ["deg", "rad", "grad", "turn"]
                    .iter()
                    .any(|u| s.strip_suffix(u).is_some_and(|n| n.parse::<f64>().is_ok())),
                "<time>" => ["ms", "s"]
                    .iter()
                    .any(|u| s.strip_suffix(u).is_some_and(|n| n.parse::<f64>().is_ok())),
                "<url>" => s.starts_with("url("),
                "<image>" => s.starts_with("url(") || s.contains("gradient("),
                "<string>" => {
                    (s.starts_with('"') && s.ends_with('"') && s.len() >= 2)
                        || (s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2)
                }
                "<custom-ident>" => {
                    !s.is_empty()
                        && s.chars()
                            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
                }
                kw => kw.eq_ignore_ascii_case(s),
            }
        };
        if multi {
            v.split_whitespace().all(one) && !v.is_empty()
        } else {
            one(v)
        }
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. USER-AGENT STYLESHEET — the slice of Chromium's html.css that accessibility and
// `getComputedStyle` need. The `display` rules are computed-style only: layout takes its default
// boxes from `layout::display_for` and cascades the author sheet without this one.
// ─────────────────────────────────────────────────────────────────────────────

const UA_CSS: &str = r#"
[hidden], area, base, datalist, head, link, meta, noembed, noframes, param, rp, script, style,
template, title { display: none }
dialog:not([open]) { display: none }
html, body, address, article, aside, blockquote, center, dd, details, dialog, dir, div, dl, dt,
fieldset, figcaption, figure, footer, form, h1, h2, h3, h4, h5, h6, header, hgroup, hr, legend,
listing, main, menu, nav, ol, optgroup, option, p, plaintext, pre, search, section, summary, ul,
xmp { display: block }
li { display: list-item }
table { display: table }
caption { display: table-caption }
colgroup { display: table-column-group }
col { display: table-column }
thead { display: table-header-group }
tbody { display: table-row-group }
tfoot { display: table-footer-group }
tr { display: table-row }
td, th { display: table-cell }
button, input, meter, progress, select, textarea { display: inline-block }
input[type=hidden] { display: none }
ruby { display: ruby }
rt { display: ruby-text }
h1 { font-size: 2em; font-weight: bold }
h2 { font-size: 1.5em; font-weight: bold }
h3 { font-size: 1.17em; font-weight: bold }
h4 { font-size: 1em; font-weight: bold }
h5 { font-size: 0.83em; font-weight: bold }
h6 { font-size: 0.67em; font-weight: bold }
b, strong, th { font-weight: bold }
small, sub, sup { font-size: 0.83em }
a:any-link { color: #0000ee; text-decoration: underline }
mark { background-color: yellow; color: black }
button, input[type=button], input[type=submit], input[type=reset] {
  background-color: #efefef; color: black; border: 2px outset #767676 }
input:not([type=checkbox]):not([type=radio]):not([type=button]):not([type=submit]):not([type=reset]):not([type=image]):not([type=range]):not([type=color]):not([type=file]):not([type=hidden]),
select, textarea { background-color: white; color: black; border: 2px inset #767676 }
:focus-visible { outline: auto 1px #101010 }
"#;

/// The built-in user-agent stylesheet (parsed once).
pub fn ua_stylesheet() -> &'static Stylesheet {
    static UA: OnceLock<Stylesheet> = OnceLock::new();
    UA.get_or_init(|| parse_stylesheet_with_origin(UA_CSS, Origin::UserAgent))
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. CASCADE — origin, importance, layers, specificity, source order.
// ─────────────────────────────────────────────────────────────────────────────

const TIER_UA_NORMAL: u8 = 0;
const TIER_AUTHOR_NORMAL: u8 = 1;
const TIER_INLINE_NORMAL: u8 = 2;
const TIER_AUTHOR_IMPORTANT: u8 = 3;
const TIER_INLINE_IMPORTANT: u8 = 4;
const TIER_UA_IMPORTANT: u8 = 5;

/// Sort key: `(tier, layer rank, specificity, source order, declaration index)`; larger wins.
type CascadeKey = (u8, i64, Specificity, usize, usize);

struct Candidate<'a> {
    key: CascadeKey,
    property: &'a str,
    value: &'a str,
    important: bool,
}

fn rule_media_matches(rule: &Rule, sheet: &Stylesheet) -> bool {
    rule.media.iter().all(|m| m.matches(&sheet.media))
}

/// The rules of one [`Stylesheet`] bucketed by what each selector's subject compound requires
/// of the element it matches: an id, a class, a tag name, or nothing indexable. A rule can only
/// match an element if one of its selectors' buckets is keyed by the element's id, one of its
/// classes or its tag, or is the unkeyed bucket, so the cascade tests only those rules. Built
/// for one sheet as it is; it does not follow later edits to `rules`.
#[derive(Debug, Default)]
pub struct RuleIndex {
    by_id: std::collections::HashMap<String, Vec<usize>>,
    by_class: std::collections::HashMap<String, Vec<usize>>,
    by_tag: std::collections::HashMap<String, Vec<usize>>,
    unkeyed: Vec<usize>,
}

impl RuleIndex {
    pub fn new(sheet: &Stylesheet) -> RuleIndex {
        let mut index = RuleIndex::default();
        for (ri, rule) in sheet.rules.iter().enumerate() {
            for sel in &rule.selectors {
                let Some(subject) = sel.compounds.last() else {
                    continue; // an empty selector matches nothing
                };
                let bucket = if let Some(id) = &subject.id {
                    index.by_id.entry(id.clone()).or_default()
                } else if let Some(class) = subject.classes.first() {
                    index.by_class.entry(class.clone()).or_default()
                } else if let Some(tag) = &subject.type_name {
                    index.by_tag.entry(tag.to_ascii_lowercase()).or_default()
                } else {
                    &mut index.unkeyed
                };
                if bucket.last() != Some(&ri) {
                    bucket.push(ri);
                }
            }
        }
        index
    }

    /// Indices of the rules that can match `el_idx`, ascending (source order) and unique.
    fn candidates(&self, doc: &Document, el_idx: usize, out: &mut Vec<usize>) {
        out.clear();
        out.extend_from_slice(&self.unkeyed);
        if let Some(el) = doc.elements.get(el_idx) {
            if let Some(rules) = el.id.as_ref().and_then(|id| self.by_id.get(id)) {
                out.extend_from_slice(rules);
            }
            for class in &el.class_list {
                if let Some(rules) = self.by_class.get(class) {
                    out.extend_from_slice(rules);
                }
            }
            if let Some(rules) = self.by_tag.get(&el.tag_name.to_ascii_lowercase()) {
                out.extend_from_slice(rules);
            }
        }
        out.sort_unstable();
        out.dedup();
    }
}

fn collect_candidates<'a>(
    doc: &Document,
    el_idx: usize,
    sheet: &'a Stylesheet,
    index: Option<&RuleIndex>,
    ms: &MatchState,
    out: &mut Vec<Candidate<'a>>,
) {
    let (normal_tier, important_tier) = match sheet.origin {
        Origin::UserAgent => (TIER_UA_NORMAL, TIER_UA_IMPORTANT),
        Origin::Author => (TIER_AUTHOR_NORMAL, TIER_AUTHOR_IMPORTANT),
    };
    let mut picked = Vec::new();
    let rules: Box<dyn Iterator<Item = &'a Rule> + '_> = match index {
        Some(index) => {
            index.candidates(doc, el_idx, &mut picked);
            Box::new(picked.iter().map(|&ri| &sheet.rules[ri]))
        }
        None => Box::new(sheet.rules.iter()),
    };
    for rule in rules {
        if !rule_media_matches(rule, sheet) {
            continue;
        }
        let mut best: Option<Specificity> = None;
        for sel in &rule.selectors {
            if selector_matches_with(doc, el_idx, sel, ms) {
                let sp = sel.specificity();
                best = Some(match best {
                    Some(b) if b >= sp => b,
                    _ => sp,
                });
            }
        }
        let Some(specificity) = best else {
            continue;
        };
        for (di, (p, v)) in rule.declarations.iter().enumerate() {
            let important = rule.important.get(di).copied().unwrap_or(false);
            // Layers: for normal declarations a later layer beats an earlier one and unlayered
            // beats all layers; for `!important` the order inverts.
            let layer_rank = match (sheet.origin, important, rule.layer) {
                (Origin::UserAgent, _, _) => 0,
                (_, false, Some(l)) => l as i64,
                (_, false, None) => i64::MAX,
                (_, true, Some(l)) => -(l as i64),
                (_, true, None) => i64::MIN,
            };
            out.push(Candidate {
                key: (
                    if important {
                        important_tier
                    } else {
                        normal_tier
                    },
                    layer_rank,
                    specificity,
                    rule.source_order,
                    di,
                ),
                property: p,
                value: v,
                important,
            });
        }
    }
}

/// Author-origin declarations that match `el_idx` in its default state, in application order
/// (apply sequentially; the last write per property wins): normal declarations by layer,
/// specificity and source order, followed by `!important` declarations ordered the same way
/// (with layer order inverted). The inline `style` attribute is *not* included — see the module
/// doc.
pub fn cascade_declarations<'a>(
    doc: &Document,
    el_idx: usize,
    sheet: &'a Stylesheet,
) -> Vec<(&'a str, &'a str)> {
    cascade_declarations_with_state(doc, el_idx, sheet, &MatchState::NONE)
}

/// [`cascade_declarations`] with interaction states forced (see [`StateSet`]).
pub fn cascade_declarations_with_state<'a>(
    doc: &Document,
    el_idx: usize,
    sheet: &'a Stylesheet,
    ms: &MatchState,
) -> Vec<(&'a str, &'a str)> {
    cascade_declarations_indexed(doc, el_idx, sheet, None, ms)
}

/// [`cascade_declarations_with_state`] with `index` (built from `sheet`) limiting which rules
/// are tested. The result is identical; only rules that cannot match are skipped.
pub fn cascade_declarations_indexed<'a>(
    doc: &Document,
    el_idx: usize,
    sheet: &'a Stylesheet,
    index: Option<&RuleIndex>,
    ms: &MatchState,
) -> Vec<(&'a str, &'a str)> {
    let mut cands = Vec::new();
    collect_candidates(doc, el_idx, sheet, index, ms, &mut cands);
    cands.sort_by_key(|c| c.key);
    cands.into_iter().map(|c| (c.property, c.value)).collect()
}

/// One declaration of the full cascade, owned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CascadedDecl {
    pub property: String,
    pub value: String,
    pub important: bool,
}

/// The complete cascade for `el_idx`: the UA sheet (when `include_ua`), `author`, then the
/// element's inline `style` attribute, ordered so that applying the result sequentially
/// ("last write wins") yields the correct value for every property.
pub fn cascade_full(
    doc: &Document,
    el_idx: usize,
    author: &Stylesheet,
    ms: &MatchState,
    include_ua: bool,
) -> Vec<CascadedDecl> {
    cascade_full_indexed(doc, el_idx, author, None, ms, include_ua)
}

/// [`cascade_full`] with `author_index` (built from `author`) limiting which author rules are
/// tested. The result is identical; only rules that cannot match are skipped.
pub fn cascade_full_indexed(
    doc: &Document,
    el_idx: usize,
    author: &Stylesheet,
    author_index: Option<&RuleIndex>,
    ms: &MatchState,
    include_ua: bool,
) -> Vec<CascadedDecl> {
    let mut cands: Vec<Candidate<'_>> = Vec::new();
    if include_ua {
        collect_candidates(doc, el_idx, ua_stylesheet(), None, ms, &mut cands);
    }
    collect_candidates(doc, el_idx, author, author_index, ms, &mut cands);
    let inline = doc
        .elements
        .get(el_idx)
        .and_then(|e| e.attr("style"))
        .map(parse_declaration_block)
        .unwrap_or_default();
    let mut owned: Vec<(CascadeKey, CascadedDecl)> = cands
        .into_iter()
        .map(|c| {
            (
                c.key,
                CascadedDecl {
                    property: c.property.to_string(),
                    value: c.value.to_string(),
                    important: c.important,
                },
            )
        })
        .collect();
    for (di, (p, v, imp)) in inline.into_iter().enumerate() {
        let tier = if imp {
            TIER_INLINE_IMPORTANT
        } else {
            TIER_INLINE_NORMAL
        };
        owned.push((
            (tier, 0, Specificity::default(), 0, di),
            CascadedDecl {
                property: p,
                value: v,
                important: imp,
            },
        ));
    }
    owned.sort_by_key(|(k, _)| *k);
    owned.into_iter().map(|(_, d)| d).collect()
}

// ─────────────────────────────────────────────────────────────────────────────
// §4. QUERY — the one selector matcher shared by rendering (via `cascade_declarations`) and
// DOM automation (`headless::query_selector`, `cdp::query_selector_idx`).
// ─────────────────────────────────────────────────────────────────────────────

/// `document.querySelector` semantics: first document-order match of any member of a
/// (possibly comma-separated) selector list, or `None` if the selector doesn't parse at all
/// or nothing matches. Matches `Document::get_elements_by_tag_name`'s existing convention of
/// not considering the root element itself, only its descendants.
pub fn select_first(doc: &Document, selector: &str) -> Option<usize> {
    let selectors = parse_selector_list(selector);
    if selectors.is_empty() {
        return None;
    }
    let root = doc.document_element?;
    let mut found = None;
    doc.walk_children(root, &mut |idx, _el| {
        if found.is_none() && selectors.iter().any(|sel| selector_matches(doc, idx, sel)) {
            found = Some(idx);
        }
    });
    found
}

/// `document.querySelectorAll` semantics: every document-order match.
pub fn select_all(doc: &Document, selector: &str) -> Vec<usize> {
    let selectors = parse_selector_list(selector);
    if selectors.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Some(root) = doc.document_element {
        doc.walk_children(root, &mut |idx, _el| {
            if selectors.iter().any(|sel| selector_matches(doc, idx, sel)) {
                out.push(idx);
            }
        });
    }
    out
}

// ─────────────────────────────────────────────────────────────────────────────
// §5. STATE-TOGGLE VISIBILITY — the one bounded stylesheet pattern the streaming
// content policy evaluates without a DOM.
// ─────────────────────────────────────────────────────────────────────────────

/// True when `classes` contains `wanted` as one whole ASCII-whitespace-separated token,
/// case-insensitively — the same class matching [`selector_matches`] performs.
pub fn has_class(classes: &str, wanted: &str) -> bool {
    classes
        .split_ascii_whitespace()
        .any(|token| token.eq_ignore_ascii_case(wanted))
}

/// Evaluate the bounded child state-toggle selector pattern for one element.
///
/// The pattern is `:not(.show) > .block { display: none }`: the subject is one element,
/// its only tracked ancestor constraint is the immediate parent, and the selector is a
/// child combinator whose left compound is a single `:not()` class. `states` is the
/// caller's finite vocabulary of `(bit, block_class, show_class)`; `parent_shows` is the
/// OR of [`state_shows`] over the parent's class attribute. The element is suppressed
/// when it carries a `block_class` whose paired `show_class` bit the parent lacks.
///
/// This is the subset of stylesheet visibility the byte-stream extractor can decide
/// while scanning. A selector outside this subset is not evaluated by this function;
/// the DOM path's full cascade stays [`cascade_declarations`].
pub fn state_toggle_hidden(
    element_classes: &str,
    parent_shows: u8,
    states: &[(u8, &str, &str)],
) -> bool {
    states
        .iter()
        .any(|(bit, block, _show)| has_class(element_classes, block) && parent_shows & bit == 0)
}

/// The state bits `classes` carries: bit `i` set when the class list contains the
/// `i`-th state's `show_class`. Used as the parent side of [`state_toggle_hidden`].
pub fn state_shows(classes: &str, states: &[(u8, &str, &str)]) -> u8 {
    states.iter().fold(0, |bits, (bit, _block, show)| {
        if has_class(classes, show) {
            bits | bit
        } else {
            bits
        }
    })
}

// Tests build DOM via `headless::build_dom_tree` (the real HTML parser), which is
// native-feature-gated — so these are too, matching `layout.rs`'s tests.
#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::headless::build_dom_tree;

    fn doc_for(html: &str) -> Document {
        build_dom_tree(html, "http://test/")
    }

    #[test]
    fn compound_selector_requires_all_parts_on_the_same_element() {
        let doc = doc_for(
            r#"<html><body><div id="bar" class="foo">a</div><div class="foo">b</div><div id="bar">c</div></body></html>"#,
        );
        let sel = parse_selector_list("div.foo#bar");
        assert_eq!(sel.len(), 1);
        let matches = select_all(&doc, "div.foo#bar");
        assert_eq!(matches.len(), 1);
        assert_eq!(doc.inner_text(matches[0]), "a");
    }

    #[test]
    fn descendant_combinator_matches_any_ancestor_depth() {
        let doc = doc_for(
            "<html><body><div><section><p id=\"x\">deep</p></section></div><p id=\"y\">shallow-but-outside-div</p></body></html>",
        );
        let matches = select_all(&doc, "div p");
        assert_eq!(matches.len(), 1);
        assert_eq!(doc.inner_text(matches[0]), "deep");
    }

    #[test]
    fn child_combinator_rejects_a_grandchild() {
        let doc = doc_for(
            "<html><body><div><section><p id=\"grand\">grandchild</p></section><p id=\"kid\">child</p></div></body></html>",
        );
        let matches = select_all(&doc, "div > p");
        assert_eq!(matches.len(), 1, "only the direct child p should match");
        assert_eq!(doc.inner_text(matches[0]), "child");
    }

    #[test]
    fn specificity_orders_id_over_class_over_type() {
        let a = parse_selector_list("div").remove(0).specificity();
        let b = parse_selector_list(".foo").remove(0).specificity();
        let c = parse_selector_list("#bar").remove(0).specificity();
        assert!(c > b, "id beats class");
        assert!(b > a, "class beats type");
        let compound = parse_selector_list("div.foo#bar").remove(0).specificity();
        assert_eq!(compound, Specificity(1, 1, 1));
    }

    #[test]
    fn malformed_combinator_sequences_are_rejected_not_mismatched() {
        assert!(parse_selector_list("div ++ p").is_empty());
        assert!(parse_selector_list("> p").is_empty());
        assert!(parse_selector_list("div >").is_empty());
    }

    #[test]
    fn pseudo_elements_and_unknown_pseudo_classes_are_rejected() {
        assert!(parse_selector_list("a::before").is_empty());
        assert!(parse_selector_list("a:not-a-real-pseudo").is_empty());
        assert_eq!(
            parse_selector_list("a:has(img)").len(),
            1,
            ":has() is supported"
        );
        assert!(parse_selector_list("a:has(").is_empty());
    }

    #[test]
    fn unsupported_at_rules_are_skipped_without_corrupting_surrounding_rules() {
        let sheet = parse_stylesheet(
            "@supports (display: grid) { div { color: red; } } @import url(x.css); p { color: blue; }",
        );
        assert_eq!(sheet.rules.len(), 1, "only the p rule should survive");
        assert_eq!(
            sheet.rules[0].declarations,
            vec![("color".to_string(), "blue".to_string())]
        );
    }

    #[test]
    fn comments_are_stripped_before_parsing() {
        let sheet = parse_stylesheet("/* comment */ p /* mid */ { color: /* val */ red; }");
        assert_eq!(sheet.rules.len(), 1);
        assert_eq!(
            sheet.rules[0].selectors[0].compounds[0]
                .type_name
                .as_deref(),
            Some("p")
        );
    }

    #[test]
    fn cascade_declarations_orders_by_specificity_then_source() {
        let doc = doc_for("<html><body><div class=\"foo\">hi</div></body></html>");
        let sheet = parse_stylesheet("div { color: blue; } .foo { color: red; }");
        let div_idx = doc.get_elements_by_tag_name("div")[0];
        let decls = cascade_declarations(&doc, div_idx, &sheet);
        // class (higher specificity) must come LAST regardless of appearing first/second in
        // source, since cascade order is specificity-then-source, and callers apply
        // sequentially with "last wins".
        assert_eq!(decls.last(), Some(&("color", "red")));
    }

    #[test]
    fn attributes_serialize_in_source_order() {
        let mut doc = doc_for(
            r#"<html><body><input id="inp" type="text" value="" oninput="a()" onchange="b()" data-z="1" data-a="2"></body></html>"#,
        );
        let i = doc.get_elements_by_tag_name("input")[0];
        let names = |d: &Document| -> Vec<String> {
            d.elements[i].attrs().map(|(k, _)| k.clone()).collect()
        };
        assert_eq!(
            names(&doc),
            ["id", "type", "value", "oninput", "onchange", "data-z", "data-a"]
        );
        // Rewriting a value keeps its place; removing and re-adding moves it to the end.
        doc.set_attribute(i, "type", Some("search"));
        doc.set_attribute(i, "id", None);
        doc.set_attribute(i, "id", Some("again"));
        assert_eq!(
            names(&doc),
            ["type", "value", "oninput", "onchange", "data-z", "data-a", "id"]
        );
    }

    #[test]
    fn computed_display_follows_the_user_agent_sheet() {
        let doc = doc_for(
            r#"<html><head><style>.x{display:flex}</style></head><body><div id="d">a<span>b</span></div>
            <ul><li>c</li></ul><table><tbody><tr><td>d</td></tr></tbody></table><button>e</button>
            <input type="hidden"><p hidden>f</p><section class="x">g</section><dialog>h</dialog></body></html>"#,
        );
        let sheet = parse_stylesheet(".x{display:flex}");
        let display = |tag: &str| {
            let i = doc
                .elements
                .iter()
                .position(|e| e.tag_name.eq_ignore_ascii_case(tag))
                .unwrap_or_else(|| panic!("no <{tag}> in the fixture"));
            initial::value_of(&computed_style(&doc, &sheet, i), "display").unwrap_or_default()
        };
        for (tag, want) in [
            ("html", "block"),
            ("body", "block"),
            ("div", "block"),
            ("span", "inline"),
            ("ul", "block"),
            ("li", "list-item"),
            ("table", "table"),
            ("tbody", "table-row-group"),
            ("tr", "table-row"),
            ("td", "table-cell"),
            ("button", "inline-block"),
            ("input", "none"),
            ("p", "none"),
            ("section", "flex"),
            ("dialog", "none"),
            ("head", "none"),
        ] {
            assert_eq!(display(tag), want, "<{tag}>");
        }
    }

    #[test]
    fn cascade_declarations_breaks_specificity_ties_with_source_order() {
        let doc = doc_for("<html><body><div class=\"foo\">hi</div></body></html>");
        let sheet = parse_stylesheet(".zzz, .foo { color: green; } .foo { color: purple; }");
        let div_idx = doc.get_elements_by_tag_name("div")[0];
        let decls = cascade_declarations(&doc, div_idx, &sheet);
        assert_eq!(decls.last(), Some(&("color", "purple")));
    }
}
