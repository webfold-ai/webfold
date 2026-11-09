//! A CSS subset: tag/class/id selectors, descendant/child/adjacent/general
//! sibling combinators, and the structural pseudo-classes spreadsheet exports
//! actually use (`:first-child`/`:last-child`/`:nth-child`). Interactive
//! pseudo-classes (`:hover`/`:focus`/`:active`) never match — there is no user
//! in a static PDF render, so a rule that needs one is simply inert, not an
//! error.

use crate::htmlfold::dom::{Dom, NodeId};
use apeiron::map::hashtrinity::Table;

#[derive(Clone, Debug, Default)]
pub struct Declarations(pub Vec<(String, String)>);

impl Declarations {
    pub fn get(&self, prop: &str) -> Option<&str> {
        // Last declaration of a given property wins (source order within one
        // rule) — the same rule CSS itself uses.
        self.0
            .iter()
            .rev()
            .find(|(k, _)| k == prop)
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Combinator {
    Descendant,
    Child,
    Adjacent,
    General,
}

#[derive(Clone, Debug, Default)]
struct Compound {
    tag: Option<String>,
    classes: Vec<String>,
    id: Option<String>,
    /// Pseudo-classes this compound requires. Only structural ones can ever
    /// be satisfied; anything else makes the whole selector permanently inert
    /// (never matches), rather than silently matching too broadly.
    pseudo: Vec<Pseudo>,
}

#[derive(Clone, Debug, PartialEq)]
enum Pseudo {
    FirstChild,
    LastChild,
    NthChild(i32, i32), // an, b  (matches 1-based child index i where i = an + b for some n >= 0)
    Unsupported,
}

/// A selector, stored subject-first: `parts[0]` is the compound that must
/// match the element itself; each following entry is (combinator, compound)
/// read walking outward from the subject (toward ancestors/preceding
/// siblings) — the natural direction for matching starting at a concrete
/// element.
#[derive(Clone, Debug)]
struct Selector {
    subject: Compound,
    context: Vec<(Combinator, Compound)>,
}

pub struct Rule {
    selector: Selector,
    pub declarations: Declarations,
    specificity: (u32, u32, u32), // (ids, classes, tags)
    source_order: u32,
}

pub struct Stylesheet {
    rules: Vec<Rule>,
    by_tag: Table<String, Vec<usize>>,
    by_class: Table<String, Vec<usize>>,
    by_id: Table<String, Vec<usize>>,
    universal: Vec<usize>,
    /// True if any selector's subject or context depends on the element's own
    /// identity/position beyond what a (tag, classes, matched-rule-set) key
    /// can represent — currently just `#id`-subject rules and `nth-child`.
    /// Those elements skip the shared cache entirely (see `cascade.rs`).
    pub needs_precise_match_ids: bool,
    /// The first `@page { ... }` rule's declarations, if any — `size:
    /// landscape`, `margin*`. `@page` is captured separately from the
    /// general at-rule skip in `split_rules` (which deliberately ignores
    /// conditional at-rules like `@media`): page geometry isn't conditional,
    /// it's a real declaration block this engine should honor.
    pub page: Declarations,
}

impl Stylesheet {
    pub fn parse(css: &str) -> Stylesheet {
        let mut rules = Vec::new();
        let mut by_tag: Table<String, Vec<usize>> = Table::new();
        let mut by_class: Table<String, Vec<usize>> = Table::new();
        let mut by_id: Table<String, Vec<usize>> = Table::new();
        let mut universal = Vec::new();
        let mut needs_precise_match_ids = false;

        for (selector_text, decl_text) in split_rules(css) {
            let declarations = parse_declarations(decl_text);
            if declarations.0.is_empty() {
                continue;
            }
            for one in selector_text.split(',') {
                let Some(selector) = parse_selector(one.trim()) else {
                    continue;
                };
                let specificity = selector_specificity(&selector);
                let index = rules.len();
                if selector.subject.id.is_some()
                    || selector
                        .subject
                        .pseudo
                        .iter()
                        .any(|p| matches!(p, Pseudo::NthChild(..)))
                {
                    needs_precise_match_ids = true;
                }
                match (
                    &selector.subject.tag,
                    selector.subject.classes.first(),
                    &selector.subject.id,
                ) {
                    (_, _, Some(id)) => by_id.push(id.clone(), index),
                    (_, Some(class), _) => by_class.push(class.clone(), index),
                    (Some(tag), None, _) => by_tag.push(tag.clone(), index),
                    (None, None, _) => universal.push(index),
                }
                rules.push(Rule {
                    selector,
                    declarations: declarations.clone(),
                    specificity,
                    source_order: index as u32,
                });
            }
        }

        let page = extract_page_rule(css).unwrap_or_default();

        Stylesheet {
            rules,
            by_tag,
            by_class,
            by_id,
            universal,
            needs_precise_match_ids,
            page,
        }
    }

    /// Every rule whose subject *could* match `id` (tag/class/id/universal
    /// indexes narrow the candidate set to O(1) lookups instead of scanning
    /// every rule for every element), then verifies context (ancestors/
    /// siblings/pseudo) for each candidate. Returns candidates in cascade
    /// order (specificity, then source order) so the caller can fold
    /// declarations in winning order without re-sorting.
    pub fn matching_rules(&self, dom: &Dom, id: NodeId) -> Vec<usize> {
        let node = dom.node(id);
        let Some(tag) = node.tag() else {
            return Vec::new();
        };

        let mut candidates: Vec<usize> = self.universal.clone();
        if let Some(indices) = self.by_tag.get(&tag.to_string()) {
            candidates.extend(indices);
        }
        for class in node.classes() {
            if let Some(indices) = self.by_class.get(&class.to_string()) {
                candidates.extend(indices);
            }
        }
        if let Some(node_id) = node.attr("id") {
            if let Some(indices) = self.by_id.get(&node_id.to_string()) {
                candidates.extend(indices);
            }
        }

        let mut matched: Vec<usize> = candidates
            .into_iter()
            .filter(|&i| self.rule_matches(dom, id, &self.rules[i].selector))
            .collect();
        matched.sort_unstable();
        matched.dedup();
        matched.sort_by_key(|&i| (self.rules[i].specificity, self.rules[i].source_order));
        matched
    }

    pub fn rule(&self, index: usize) -> &Rule {
        &self.rules[index]
    }

    fn rule_matches(&self, dom: &Dom, id: NodeId, selector: &Selector) -> bool {
        if !compound_matches(dom, id, &selector.subject) {
            return false;
        }
        let mut cursor = id;
        for (combinator, compound) in &selector.context {
            match combinator {
                Combinator::Descendant => {
                    let mut found = false;
                    let mut walk = dom.node(cursor).parent;
                    while let Some(anc) = walk {
                        if compound_matches(dom, anc, compound) {
                            cursor = anc;
                            found = true;
                            break;
                        }
                        walk = dom.node(anc).parent;
                    }
                    if !found {
                        return false;
                    }
                }
                Combinator::Child => {
                    let Some(parent) = dom.node(cursor).parent else {
                        return false;
                    };
                    if !compound_matches(dom, parent, compound) {
                        return false;
                    }
                    cursor = parent;
                }
                Combinator::Adjacent => {
                    let Some(prev) = prev_element_sibling(dom, cursor) else {
                        return false;
                    };
                    if !compound_matches(dom, prev, compound) {
                        return false;
                    }
                    cursor = prev;
                }
                Combinator::General => {
                    let mut found = false;
                    let mut walk = prev_element_sibling(dom, cursor);
                    while let Some(sib) = walk {
                        if compound_matches(dom, sib, compound) {
                            cursor = sib;
                            found = true;
                            break;
                        }
                        walk = prev_element_sibling(dom, sib);
                    }
                    if !found {
                        return false;
                    }
                }
            }
        }
        true
    }
}

fn prev_element_sibling(dom: &Dom, id: NodeId) -> Option<NodeId> {
    let parent = dom.node(id).parent?;
    let siblings = &dom.node(parent).children;
    let position = siblings.iter().position(|&c| c == id)?;
    siblings[..position]
        .iter()
        .rev()
        .copied()
        .find(|&s| dom.node(s).tag().is_some())
}

fn compound_matches(dom: &Dom, id: NodeId, compound: &Compound) -> bool {
    let node = dom.node(id);
    let Some(tag) = node.tag() else { return false };
    if let Some(want) = &compound.tag {
        if want != tag {
            return false;
        }
    }
    if let Some(want) = &compound.id {
        if node.attr("id") != Some(want.as_str()) {
            return false;
        }
    }
    for want in &compound.classes {
        if !node.classes().any(|c| c == want) {
            return false;
        }
    }
    for pseudo in &compound.pseudo {
        if !pseudo_matches(dom, id, pseudo) {
            return false;
        }
    }
    true
}

fn pseudo_matches(dom: &Dom, id: NodeId, pseudo: &Pseudo) -> bool {
    match pseudo {
        Pseudo::Unsupported => false,
        Pseudo::FirstChild => element_index(dom, id) == Some(0),
        Pseudo::LastChild => {
            let Some(parent) = dom.node(id).parent else {
                return false;
            };
            let siblings: Vec<NodeId> = dom
                .node(parent)
                .children
                .iter()
                .copied()
                .filter(|&c| dom.node(c).tag().is_some())
                .collect();
            siblings.last() == Some(&id)
        }
        Pseudo::NthChild(a, b) => {
            let Some(index0) = element_index(dom, id) else {
                return false;
            };
            let i = index0 as i32 + 1;
            if *a == 0 {
                i == *b
            } else {
                let n = i - b;
                n % a == 0 && n / a >= 0
            }
        }
    }
}

fn element_index(dom: &Dom, id: NodeId) -> Option<usize> {
    let parent = dom.node(id).parent?;
    dom.node(parent)
        .children
        .iter()
        .filter(|&&c| dom.node(c).tag().is_some())
        .position(|&c| c == id)
}

fn selector_specificity(selector: &Selector) -> (u32, u32, u32) {
    let mut ids = 0;
    let mut classes = 0;
    let mut tags = 0;
    let mut count = |c: &Compound| {
        ids += c.id.is_some() as u32;
        classes += c.classes.len() as u32 + c.pseudo.len() as u32;
        tags += c.tag.is_some() as u32;
    };
    count(&selector.subject);
    for (_, c) in &selector.context {
        count(c);
    }
    (ids, classes, tags)
}

/// Finds the first `@page { ... }` (optionally named, `@page name { ... }`,
/// and tolerant of nested `@top-left`-style margin-box blocks inside it —
/// those get skipped, not misparsed as page declarations) and returns its
/// top-level declarations.
fn extract_page_rule(css: &str) -> Option<Declarations> {
    let at = find_word(css, "@page")?;
    let after = &css[at + 5..];
    let open_rel = after.find('{')?;
    let open = at + 5 + open_rel;
    let bytes = css.as_bytes();
    let mut depth = 1i32;
    let mut j = open + 1;
    let mut decls = Vec::new();
    let mut in_nested = false;
    let mut decl_start = j;
    while j < bytes.len() && depth > 0 {
        match bytes[j] {
            b'{' => {
                depth += 1;
                if depth == 2 {
                    in_nested = true;
                }
            }
            b'}' => {
                depth -= 1;
                if depth == 1 {
                    in_nested = false;
                    decl_start = j + 1;
                } else if depth == 0 {
                    if !in_nested {
                        decls.extend(parse_declarations(&css[decl_start..j]).0);
                    }
                }
            }
            b';' if depth == 1 && !in_nested => {
                decls.extend(parse_declarations(&css[decl_start..j]).0);
                decl_start = j + 1;
            }
            _ => {}
        }
        j += 1;
    }
    Some(Declarations(decls))
}

/// Finds `word` as a standalone token (not a substring of a longer
/// identifier) — so `@page` doesn't false-match inside e.g. a comment
/// mentioning "homepage".
fn find_word(haystack: &str, word: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(rel) = haystack[from..].find(word) {
        let pos = from + rel;
        let before_ok = pos == 0 || !haystack.as_bytes()[pos - 1].is_ascii_alphanumeric();
        let after = pos + word.len();
        let after_ok = after >= haystack.len()
            || !(haystack.as_bytes()[after].is_ascii_alphanumeric()
                || haystack.as_bytes()[after] == b'-');
        if before_ok && after_ok {
            return Some(pos);
        }
        from = pos + word.len();
    }
    None
}

fn split_rules(css: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let bytes = css.as_bytes();
    let mut i = 0;
    let mut depth = 0i32;
    let mut at_rule_depth: Option<i32> = None;
    while i < bytes.len() {
        // Skip comments so `/* .foo { ... } */` isn't parsed as a rule.
        if css[i..].starts_with("/*") {
            i = css[i..]
                .find("*/")
                .map(|p| i + p + 2)
                .unwrap_or(bytes.len());
            continue;
        }
        if bytes[i] == b'@' {
            // `@media`/`@page`/`@font-face`/etc: skip the prelude, and if it
            // opens a `{ }` block, skip the whole block (its rules are inside
            // a condition this engine doesn't evaluate — safer to ignore the
            // block than to apply its rules unconditionally).
            let brace = css[i..].find(|c| c == '{' || c == ';').map(|p| i + p);
            match brace {
                Some(p) if bytes[p] == b';' => i = p + 1,
                Some(p) => {
                    let mut d = 0i32;
                    let mut j = p;
                    loop {
                        if j >= bytes.len() {
                            break;
                        }
                        if bytes[j] == b'{' {
                            d += 1;
                        } else if bytes[j] == b'}' {
                            d -= 1;
                            if d == 0 {
                                j += 1;
                                break;
                            }
                        }
                        j += 1;
                    }
                    i = j;
                }
                None => i = bytes.len(),
            }
            continue;
        }
        let Some(open) = css[i..].find('{').map(|p| i + p) else {
            break;
        };
        let selector = &css[i..open];
        let mut d = 1i32;
        let mut j = open + 1;
        while j < bytes.len() && d > 0 {
            match bytes[j] {
                b'{' => d += 1,
                b'}' => d -= 1,
                _ => {}
            }
            j += 1;
        }
        let body = &css[open + 1..(j - 1).max(open + 1)];
        out.push((selector, body));
        i = j;
        let _ = (&mut depth, &mut at_rule_depth);
    }
    out
}

fn parse_declarations(body: &str) -> Declarations {
    let mut out = Vec::new();
    for decl in body.split(';') {
        let Some((prop, value)) = decl.split_once(':') else {
            continue;
        };
        let prop = prop.trim().to_ascii_lowercase();
        let value = value.trim().to_string();
        if !prop.is_empty() && !value.is_empty() {
            out.push((prop, value));
        }
    }
    Declarations(out)
}

fn parse_selector(text: &str) -> Option<Selector> {
    if text.is_empty() {
        return None;
    }
    // Tokenize into compounds and the combinator preceding each (implicit
    // whitespace = descendant unless an explicit `>`/`+`/`~` is found).
    let mut tokens: Vec<(Option<Combinator>, String)> = Vec::new();
    let mut current = String::new();
    let mut pending_combinator: Option<Combinator> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '>' | '+' | '~' => {
                if !current.trim().is_empty() {
                    tokens.push((pending_combinator.take(), current.trim().to_string()));
                    current.clear();
                }
                pending_combinator = Some(match c {
                    '>' => Combinator::Child,
                    '+' => Combinator::Adjacent,
                    _ => Combinator::General,
                });
            }
            c if c.is_whitespace() => {
                if !current.trim().is_empty() {
                    tokens.push((pending_combinator.take(), current.trim().to_string()));
                    current.clear();
                    pending_combinator.get_or_insert(Combinator::Descendant);
                }
            }
            _ => current.push(c),
        }
    }
    if !current.trim().is_empty() {
        tokens.push((pending_combinator.take(), current.trim().to_string()));
    }
    if tokens.is_empty() {
        return None;
    }

    let compounds: Vec<(Option<Combinator>, Compound)> = tokens
        .into_iter()
        .map(|(comb, text)| (comb, parse_compound(&text)))
        .collect();

    // Reverse so `[0]` is the subject (rightmost in source), matching the
    // natural "start at the element, walk toward ancestors" match direction.
    //
    // A compound's stored combinator is "what precedes it in *source* order"
    // (e.g. in `.a + .b`, `.b`'s combinator is Adjacent). After reversing,
    // that combinator describes the step from THIS entry to the NEXT one —
    // i.e. `rev[i]`'s combinator pairs with `rev[i+1]`'s compound, not its
    // own. A naive `rev.remove(0)` + straight zip drops that shift and pairs
    // each combinator with the wrong compound.
    let rev: Vec<(Option<Combinator>, Compound)> = compounds.into_iter().rev().collect();
    let subject = rev[0].1.clone();
    let context = (0..rev.len().saturating_sub(1))
        .map(|i| {
            (
                rev[i].0.unwrap_or(Combinator::Descendant),
                rev[i + 1].1.clone(),
            )
        })
        .collect();
    Some(Selector { subject, context })
}

fn parse_compound(text: &str) -> Compound {
    let mut compound = Compound::default();
    let mut chars = text.char_indices().peekable();
    let mut mode: Option<char> = None;
    let mut start = 0;
    let bytes = text.as_bytes();

    macro_rules! flush {
        ($end:expr) => {
            if let Some(m) = mode {
                let token = &text[start..$end];
                if !token.is_empty() {
                    match m {
                        '.' => compound.classes.push(token.to_string()),
                        '#' => compound.id = Some(token.to_string()),
                        ':' => compound.pseudo.push(parse_pseudo(token)),
                        _ => {}
                    }
                }
            }
        };
    }

    while let Some(&(i, c)) = chars.peek() {
        match c {
            '.' | '#' => {
                flush!(i);
                mode = Some(c);
                start = i + 1;
                chars.next();
            }
            ':' => {
                flush!(i);
                mode = Some(':');
                start = i + 1;
                chars.next();
                // Consume a `:nth-child(...)`-style argument list so the
                // parens' contents don't get split on the next token.
                if text[start..].starts_with("nth-child(")
                    || text[start..].starts_with("nth-of-type(")
                {
                    while let Some(&(j, cc)) = chars.peek() {
                        chars.next();
                        if cc == ')' {
                            flush!(j + 1);
                            mode = None;
                            break;
                        }
                    }
                }
            }
            '*' => {
                chars.next();
            }
            _ => {
                if mode.is_none() {
                    start = i;
                    mode = Some('t');
                }
                chars.next();
            }
        }
    }
    let end = bytes.len();
    if mode == Some('t') {
        compound.tag = Some(text[start..end].to_ascii_lowercase());
    } else {
        flush!(end);
    }
    compound
}

fn parse_pseudo(token: &str) -> Pseudo {
    if token == "first-child" {
        return Pseudo::FirstChild;
    }
    if token == "last-child" {
        return Pseudo::LastChild;
    }
    if let Some(inner) = token
        .strip_prefix("nth-child(")
        .and_then(|s| s.strip_suffix(')'))
    {
        let inner = inner.trim();
        if inner == "odd" {
            return Pseudo::NthChild(2, 1);
        }
        if inner == "even" {
            return Pseudo::NthChild(2, 0);
        }
        if let Ok(n) = inner.parse::<i32>() {
            return Pseudo::NthChild(0, n);
        }
        if let Some((a, b)) = parse_an_plus_b(inner) {
            return Pseudo::NthChild(a, b);
        }
    }
    Pseudo::Unsupported
}

fn parse_an_plus_b(s: &str) -> Option<(i32, i32)> {
    let s = s.replace(' ', "");
    let (a_part, b_part) = match s.split_once('n') {
        Some((a, b)) => (a, b),
        None => return None,
    };
    let a = match a_part {
        "" => 1,
        "-" => -1,
        other => other.parse().ok()?,
    };
    let b = if b_part.is_empty() {
        0
    } else {
        b_part.parse().ok()?
    };
    Some((a, b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::htmlfold::dom;

    #[test]
    fn class_selector_matches_and_cascades_by_specificity() {
        let dom = dom::parse(r#"<td class="a b">x</td>"#);
        let css = Stylesheet::parse(".a { color: red; } .b { color: blue; }");
        let td = dom
            .nodes
            .iter()
            .position(|n| n.tag() == Some("td"))
            .unwrap();
        let matched = css.matching_rules(&dom, td);
        // Same specificity (one class each); later rule (.b) wins in cascade order.
        assert_eq!(matched.len(), 2);
        assert_eq!(
            css.rule(*matched.last().unwrap()).declarations.get("color"),
            Some("blue")
        );
    }

    #[test]
    fn id_beats_class_beats_tag() {
        let dom = dom::parse(r#"<td id="x" class="c">y</td>"#);
        let css = Stylesheet::parse("td { color: black; } .c { color: green; } #x { color: red; }");
        let td = dom
            .nodes
            .iter()
            .position(|n| n.tag() == Some("td"))
            .unwrap();
        let matched = css.matching_rules(&dom, td);
        assert_eq!(
            css.rule(*matched.last().unwrap()).declarations.get("color"),
            Some("red")
        );
    }

    #[test]
    fn adjacent_sibling_combinator() {
        let dom = dom::parse(r#"<div><p class="a">1</p><p class="b">2</p></div>"#);
        let css = Stylesheet::parse(".a + .b { color: red; }");
        let b = dom
            .nodes
            .iter()
            .position(|n| n.attr("class") == Some("b"))
            .unwrap();
        assert_eq!(css.matching_rules(&dom, b).len(), 1);
    }

    #[test]
    fn irrelevant_class_does_not_affect_matching() {
        // Two elements with different, CSS-irrelevant classes but matching
        // the same rule set must resolve identically — the exact case that
        // broke the earlier fork attempt tonight.
        let dom = dom::parse(
            r#"<tr class="row0"><td class="c">a</td></tr><tr class="row1"><td class="c">b</td></tr>"#,
        );
        let css = Stylesheet::parse("tr { color: black; } .c { font-weight: bold; }");
        let cells: Vec<NodeId> = dom
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| n.tag() == Some("td"))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(cells.len(), 2);
        let m0 = css.matching_rules(&dom, cells[0]);
        let m1 = css.matching_rules(&dom, cells[1]);
        assert_eq!(
            m0, m1,
            "rowN noise class must not change which rules match a descendant cell"
        );
    }

    #[test]
    fn page_rule_declarations_are_captured() {
        let css = Stylesheet::parse(
            "@page page0 { margin-left: 0.25in; margin-right: 0.25in; margin-top: 0.75in; margin-bottom: 0.75in; size: landscape; }\n\
             td { color: red; }",
        );
        assert_eq!(css.page.get("size"), Some("landscape"));
        assert_eq!(css.page.get("margin-top"), Some("0.75in"));
        // The regular rule after @page must still parse normally — the
        // @page extraction pass must not desync split_rules's own scan.
        assert_eq!(css.rules.len(), 1);
    }

    #[test]
    fn margin_box_nested_in_page_rule_is_not_mistaken_for_a_page_declaration() {
        let css = Stylesheet::parse(
            "@page { size: a4; @top-center { content: \"header\"; color: blue; } margin: 1in; }",
        );
        assert_eq!(css.page.get("size"), Some("a4"));
        assert_eq!(css.page.get("margin"), Some("1in"));
        assert_eq!(
            css.page.get("content"),
            None,
            "margin-box content must not leak into page declarations"
        );
    }

    #[test]
    fn unsupported_pseudo_class_never_matches() {
        let dom = dom::parse(r#"<a class="x">link</a>"#);
        let css = Stylesheet::parse("a.x:hover { color: red; }");
        let a = dom.nodes.iter().position(|n| n.tag() == Some("a")).unwrap();
        assert!(css.matching_rules(&dom, a).is_empty());
    }

    #[test]
    fn at_rule_block_is_skipped_not_applied_unconditionally() {
        let dom = dom::parse(r#"<td class="x">y</td>"#);
        let css = Stylesheet::parse("@media print { .x { color: red; } } .x { color: blue; }");
        let td = dom
            .nodes
            .iter()
            .position(|n| n.tag() == Some("td"))
            .unwrap();
        let matched = css.matching_rules(&dom, td);
        assert_eq!(matched.len(), 1);
        assert_eq!(css.rule(matched[0]).declarations.get("color"), Some("blue"));
    }
}
