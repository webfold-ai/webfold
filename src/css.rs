//! webfold CSS — a real, bounded selector + cascade engine.
//!
//! This is the module `layout.rs` used to say didn't exist. It owns three things:
//!   1. A hand-rolled CSS parser (`parse_stylesheet`): comma-separated selector lists,
//!      semicolon-separated declarations, `/* ... */` comments stripped, `@`-rules (media
//!      queries, `@import`, ...) skipped wholesale rather than crashing on them.
//!   2. A selector matcher (`selector_matches`) over a **compound + combinator** subset:
//!      type (`div`), class (`.foo`), id (`#foo`), universal (`*`), compound selectors
//!      combining any of those on one element (`div.foo#bar`), the descendant combinator
//!      (`div p`) and the child combinator (`div > p`).
//!   3. Real CSS specificity (`Selector::specificity`, the standard (id, class, type) tuple)
//!      and cascade ordering (`cascade_declarations`: sort matched rules by specificity, then
//!      source order as the tiebreaker, then flatten their declarations in that order so a
//!      plain sequential "later write wins" merge — which is what `layout::apply_declaration`
//!      already does per property — produces the correct final value).
//!
//! **Explicitly out of scope** (rejected — a selector using one of these fails to parse and
//! so never matches, rather than silently matching too much or too little):
//!   - Pseudo-classes/pseudo-elements (`:hover`, `::before`, ...).
//!   - Attribute selectors (`[href]`, `[type="text"]`).
//!   - Sibling combinators (`+`, `~`) — only descendant (space) and child (`>`) are implemented.
//!   - `@media`/`@supports`/any other at-rule — parsed just enough to skip past balanced
//!     `{ }` (or to the next `;` for a bodyless at-rule like `@import`) without corrupting the
//!     rules around it; its interior rules are never applied.
//!   - External stylesheets via `<link rel="stylesheet">` — only inline `<style>` blocks are
//!     collected (`collect_stylesheet`).
//!   - `!important` — the token is parsed and stripped (so `color: red !important` still
//!     resolves to red) but its cascade-overriding precedence is not implemented; such a
//!     declaration cascades exactly like an ordinary one of its selector's specificity.
//!
//! Selector matching is the one implementation used by both the layout cascade
//! (`resolve_style` in `layout.rs`) and DOM automation (`select_first`/`select_all`, used by
//! `headless::query_selector` and `cdp::query_selector_idx`) — CDP `querySelector`/`click`
//! sees exactly the same compound/combinator semantics real CSS rendering does.

use crate::dom::Document;

// ─────────────────────────────────────────────────────────────────────────────
// §1. SELECTORS — compound simple-selectors chained by descendant/child combinators.
// ─────────────────────────────────────────────────────────────────────────────

/// One compound selector: all the simple selectors that must match the *same* element
/// (`div.foo#bar` → type "div" + class "foo" + id "bar"). `universal` (`*`) imposes no
/// constraint of its own — it exists as a variant so `parse_compound` can tell "no
/// constraints at all" (a bare `*`) apart from "empty/malformed token" and reject the latter.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Compound {
    pub type_name: Option<String>,
    pub universal: bool,
    pub id: Option<String>,
    pub classes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Combinator {
    /// Space: `div p` — any ancestor, not just the immediate parent.
    Descendant,
    /// `>` — the immediate parent only.
    Child,
}

/// A full selector: `compounds[0] combinators[0] compounds[1] combinators[1] ... compounds[n]`.
/// `compounds` is never empty; `combinators.len() == compounds.len() - 1`. The **last** compound
/// is the "subject" — the element a match actually returns/styles; every earlier compound
/// constrains that subject's ancestor chain.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selector {
    pub compounds: Vec<Compound>,
    pub combinators: Vec<Combinator>,
}

/// CSS specificity as the standard (id-count, class-count, type-count) tuple. Field-order
/// derives `Ord` lexicographically, which is exactly the spec's comparison rule: id count
/// dominates, then class/attribute/pseudo-class count, then type/pseudo-element count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Specificity(pub u32, pub u32, pub u32);

impl Selector {
    pub fn specificity(&self) -> Specificity {
        let mut sp = Specificity::default();
        for c in &self.compounds {
            if c.id.is_some() {
                sp.0 += 1;
            }
            sp.1 += c.classes.len() as u32;
            if c.type_name.is_some() {
                sp.2 += 1;
            }
        }
        sp
    }
}

/// Parse a comma-separated selector list (`h1, h2.big`). Each member is parsed independently;
/// a member that uses an out-of-scope feature (attribute selector, pseudo-class, sibling
/// combinator, ...) is dropped from the list rather than aborting the whole rule — matching
/// this engine's "unsupported declaration/selector is silently ignored" stance used throughout
/// `layout.rs`.
pub fn parse_selector_list(s: &str) -> Vec<Selector> {
    s.split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .filter_map(parse_selector)
        .collect()
}

/// Parse one selector (no commas) into its compound/combinator chain. `>` is tokenized by
/// padding it with spaces first (compound-selector syntax never itself contains `>`), so
/// `div>p`, `div > p`, and `div>  p` all tokenize identically.
fn parse_selector(s: &str) -> Option<Selector> {
    let spaced = s.replace('>', " > ");
    let tokens: Vec<&str> = spaced.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }
    let mut compounds = Vec::new();
    let mut combinators = Vec::new();
    let mut expect_compound = true;
    for tok in tokens {
        if expect_compound {
            if tok == ">" || tok == "+" || tok == "~" {
                return None; // combinator where a compound was expected — malformed
            }
            compounds.push(parse_compound(tok)?);
            expect_compound = false;
        } else if tok == ">" {
            combinators.push(Combinator::Child);
            expect_compound = true;
        } else if tok == "+" || tok == "~" {
            // Sibling combinators: explicitly out of scope (see module doc). Reject the whole
            // selector rather than mis-treating it as descendant, which would over-match.
            return None;
        } else {
            // Two compounds separated by bare whitespace — the descendant combinator.
            combinators.push(Combinator::Descendant);
            compounds.push(parse_compound(tok)?);
        }
    }
    if expect_compound {
        return None; // trailing combinator with nothing after it — malformed
    }
    Some(Selector {
        compounds,
        combinators,
    })
}

/// Parse one compound selector token (`div.foo#bar`, `.foo`, `#bar`, `*`). Any byte this
/// engine doesn't understand as a type/class/id/universal component (`[`, `:`, ...) rejects the
/// *entire* token — pseudo-classes and attribute selectors are out of scope, not
/// half-implemented (see module doc).
fn parse_compound(tok: &str) -> Option<Compound> {
    if tok.is_empty() {
        return None;
    }
    let mut c = Compound::default();
    let bytes = tok.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    if bytes[0] == b'*' {
        c.universal = true;
        i = 1;
    } else if bytes[0].is_ascii_alphabetic() || bytes[0] == b'_' {
        let start = i;
        while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_') {
            i += 1;
        }
        c.type_name = Some(tok[start..i].to_ascii_lowercase());
    }
    while i < n {
        match bytes[i] {
            b'.' => {
                i += 1;
                let start = i;
                while i < n
                    && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
                {
                    i += 1;
                }
                if start == i {
                    return None; // bare '.' — malformed
                }
                c.classes.push(tok[start..i].to_string());
            }
            b'#' => {
                i += 1;
                let start = i;
                while i < n
                    && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-' || bytes[i] == b'_')
                {
                    i += 1;
                }
                if start == i {
                    return None; // bare '#' — malformed
                }
                c.id = Some(tok[start..i].to_string());
            }
            _ => return None, // `[`, `:`, or anything else unsupported — reject, don't half-match
        }
    }
    if c.type_name.is_none() && !c.universal && c.id.is_none() && c.classes.is_empty() {
        return None; // nothing was actually parsed
    }
    Some(c)
}

/// Does `el_idx` alone satisfy every simple selector in `c` (ignoring ancestry)?
fn compound_matches(doc: &Document, el_idx: usize, c: &Compound) -> bool {
    let Some(el) = doc.elements.get(el_idx) else {
        return false;
    };
    if let Some(ref t) = c.type_name {
        if !el.tag_name.eq_ignore_ascii_case(t) {
            return false;
        }
    }
    if let Some(ref id) = c.id {
        if el.id.as_deref() != Some(id.as_str()) {
            return false;
        }
    }
    for class in &c.classes {
        if !el.has_class(class) {
            return false;
        }
    }
    true
}

/// Does `el_idx` match the full selector — its own compound (the subject, always
/// `compounds.last()`) plus every ancestor constraint walking back through the combinator
/// chain? A DOM element has exactly one parent chain, so this is a straight linear walk, no
/// backtracking: descendant combinators scan upward until a matching ancestor is found (or the
/// root is exhausted), child combinators check exactly the immediate parent.
pub fn selector_matches(doc: &Document, el_idx: usize, sel: &Selector) -> bool {
    let Some(subject) = sel.compounds.last() else {
        return false;
    };
    if !compound_matches(doc, el_idx, subject) {
        return false;
    }
    let mut current = el_idx;
    for k in (0..sel.combinators.len()).rev() {
        let compound = &sel.compounds[k];
        match sel.combinators[k] {
            Combinator::Child => {
                let parent = doc.elements.get(current).and_then(|e| e.node.parent);
                let Some(parent) = parent else {
                    return false;
                };
                if !compound_matches(doc, parent, compound) {
                    return false;
                }
                current = parent;
            }
            Combinator::Descendant => {
                let mut cursor = doc.elements.get(current).and_then(|e| e.node.parent);
                let mut found = None;
                while let Some(anc) = cursor {
                    if compound_matches(doc, anc, compound) {
                        found = Some(anc);
                        break;
                    }
                    cursor = doc.elements.get(anc).and_then(|e| e.node.parent);
                }
                let Some(anc) = found else {
                    return false;
                };
                current = anc;
            }
        }
    }
    true
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. STYLESHEET — parsed `<style>` text: rules, each a selector list + declaration list.
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct Rule {
    pub selectors: Vec<Selector>,
    pub declarations: Vec<(String, String)>,
    /// Position among rules in this stylesheet, in source (document) order — the cascade's
    /// tiebreaker when two rules share specificity (later wins).
    pub source_order: usize,
}

#[derive(Debug, Clone, Default)]
pub struct Stylesheet {
    pub rules: Vec<Rule>,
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

/// Strip a trailing `!important` (case-insensitive) off a declaration value. See module doc:
/// the value still parses normally; only the cascade-precedence override is unimplemented.
fn strip_important(val: &str) -> &str {
    let lower = val.to_ascii_lowercase();
    match lower.find("!important") {
        Some(idx) => val[..idx].trim_end(),
        None => val,
    }
}

fn parse_declarations(body: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for decl in body.split(';') {
        let decl = decl.trim();
        if decl.is_empty() {
            continue;
        }
        let Some((prop, val)) = decl.split_once(':') else {
            continue;
        };
        let prop = prop.trim().to_ascii_lowercase();
        let val = strip_important(val.trim()).trim();
        if prop.is_empty() || val.is_empty() {
            continue;
        }
        out.push((prop, val.to_string()));
    }
    out
}

/// Parse a full stylesheet: `selector-list { declarations } selector-list { declarations } ...`.
/// An `@`-rule (`@media`, `@import`, `@font-face`, ...) is skipped wholesale — its selector
/// text starts with `@`, so it's detected before selector parsing ever runs, and the scanner
/// jumps past its balanced `{ }` block (or to the next top-level `;` for a bodyless at-rule)
/// without ever looking inside it. A rule whose selector list or declaration list ends up
/// empty (everything in it was unsupported syntax) is dropped rather than kept as a no-op.
pub fn parse_stylesheet(css: &str) -> Stylesheet {
    let css = strip_css_comments(css);
    let n = css.len();
    let mut i = 0;
    let mut rules = Vec::new();
    let mut source_order = 0usize;
    let bytes = css.as_bytes();
    while i < n {
        while i < n && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n {
            break;
        }
        if bytes[i] == b'@' {
            let mut j = i;
            let mut depth = 0i32;
            let mut opened = false;
            while j < n {
                match bytes[j] {
                    b'{' => {
                        depth += 1;
                        opened = true;
                        j += 1;
                    }
                    b'}' => {
                        depth -= 1;
                        j += 1;
                        if opened && depth <= 0 {
                            break;
                        }
                    }
                    b';' if !opened => {
                        j += 1;
                        break;
                    }
                    _ => j += 1,
                }
            }
            i = j;
            continue;
        }
        let Some(brace_rel) = css[i..].find('{') else {
            break; // trailing garbage with no rule body — stop
        };
        let sel_text = &css[i..i + brace_rel];
        let body_start = i + brace_rel + 1;
        let Some(close_rel) = css[body_start..].find('}') else {
            break; // unterminated rule — stop rather than misparse the rest as one giant body
        };
        let body = &css[body_start..body_start + close_rel];
        i = body_start + close_rel + 1;

        let selectors = parse_selector_list(sel_text);
        let declarations = parse_declarations(body);
        if !selectors.is_empty() && !declarations.is_empty() {
            rules.push(Rule {
                selectors,
                declarations,
                source_order,
            });
            source_order += 1;
        }
    }
    Stylesheet { rules }
}

/// Walk the whole document for every `<style>` element's text content, concatenate it in
/// document order, and parse it as one stylesheet — so a rule's `source_order` (and therefore
/// its tiebreak position in the cascade) reflects true document position across multiple
/// `<style>` blocks, not just position within its own block. No external stylesheets: a
/// `<link rel="stylesheet">` contributes nothing (see module doc).
pub fn collect_stylesheet(doc: &Document) -> Stylesheet {
    let mut css = String::new();
    if let Some(root) = doc.document_element {
        if doc
            .elements
            .get(root)
            .is_some_and(|el| el.tag_name.eq_ignore_ascii_case("style"))
        {
            css.push_str(&doc.inner_text(root));
            css.push('\n');
        }
        doc.walk_children(root, &mut |idx, el| {
            if el.tag_name.eq_ignore_ascii_case("style") {
                css.push_str(&doc.inner_text(idx));
                css.push('\n');
            }
        });
    }
    parse_stylesheet(&css)
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. CASCADE — match + sort + flatten, ready for sequential "last write wins" application.
// ─────────────────────────────────────────────────────────────────────────────

struct MatchedRule<'a> {
    specificity: Specificity,
    source_order: usize,
    declarations: &'a [(String, String)],
}

/// Every rule in `sheet` that matches `el_idx`, one entry per rule. When more than one selector
/// in the same comma-separated group matches, the group's *highest* specificity among the
/// matching members governs (each selector in a group is an independent rule for specificity
/// purposes — CSS Cascading §Specificity — but they all share one declaration block).
fn matching_rules<'a>(
    doc: &Document,
    el_idx: usize,
    sheet: &'a Stylesheet,
) -> Vec<MatchedRule<'a>> {
    let mut out = Vec::new();
    for rule in &sheet.rules {
        let mut best: Option<Specificity> = None;
        for sel in &rule.selectors {
            if selector_matches(doc, el_idx, sel) {
                let sp = sel.specificity();
                best = Some(match best {
                    Some(b) if b >= sp => b,
                    _ => sp,
                });
            }
        }
        if let Some(specificity) = best {
            out.push(MatchedRule {
                specificity,
                source_order: rule.source_order,
                declarations: &rule.declarations,
            });
        }
    }
    out
}

/// The real cascade, minus the final inline-style overlay (that's `layout::resolve_style`'s
/// job — it has no business in a module that doesn't know what `BoxStyle` is): every matching
/// declaration from `sheet` for `el_idx`, in application order — lowest specificity first,
/// source order breaking ties (a later same-specificity rule sorts after, so it's applied
/// after, so it wins). Applying these sequentially with "last write per property wins" (which
/// is exactly how `layout::apply_declaration` already treats a single declaration list)
/// reproduces the CSS cascade with no separate merge step needed.
pub fn cascade_declarations<'a>(
    doc: &Document,
    el_idx: usize,
    sheet: &'a Stylesheet,
) -> Vec<(&'a str, &'a str)> {
    let mut matched = matching_rules(doc, el_idx, sheet);
    matched.sort_by(|a, b| {
        a.specificity
            .cmp(&b.specificity)
            .then(a.source_order.cmp(&b.source_order))
    });
    let mut out = Vec::new();
    for m in matched {
        for (p, v) in m.declarations {
            out.push((p.as_str(), v.as_str()));
        }
    }
    out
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
    fn sibling_combinators_are_rejected_not_mismatched() {
        assert!(parse_selector_list("div + p").is_empty());
        assert!(parse_selector_list("div ~ p").is_empty());
    }

    #[test]
    fn pseudo_class_and_attribute_selectors_are_rejected() {
        assert!(parse_selector_list("a:hover").is_empty());
        assert!(parse_selector_list("input[type=text]").is_empty());
    }

    #[test]
    fn at_rules_are_skipped_without_corrupting_surrounding_rules() {
        let sheet = parse_stylesheet(
            "@media (max-width: 600px) { div { color: red; } } p { color: blue; }",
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
    fn cascade_declarations_breaks_specificity_ties_with_source_order() {
        let doc = doc_for("<html><body><div class=\"foo\">hi</div></body></html>");
        let sheet = parse_stylesheet(".zzz, .foo { color: green; } .foo { color: purple; }");
        let div_idx = doc.get_elements_by_tag_name("div")[0];
        let decls = cascade_declarations(&doc, div_idx, &sheet);
        assert_eq!(decls.last(), Some(&("color", "purple")));
    }
}
