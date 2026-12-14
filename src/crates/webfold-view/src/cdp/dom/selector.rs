//! The selector engine of `DOM.querySelector[All]`, `DOM.performSearch`, the page's `querySelector`/`matches`
//! and Playwright's `css` locators.
//!
//! It is `crate::css::selector` (the engine style resolution uses), with one difference: a selector it cannot parse is a
//! [`SelectorError`], never an empty match. A selector that silently matches nothing is indistinguishable from "no such
//! element", whereas a stylesheet is allowed to drop the rules it does not understand.

use crate::css::selector::{self as css, MatchState, StateSet};
use crate::dom::Document;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::cdp) struct SelectorError(pub String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::cdp) struct SelectorList(Vec<css::Selector>);

/// Split on `sep` outside `()`, `[]` and quotes.
fn split_top_level(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<char> = None;
    let mut cur = String::new();
    let mut esc = false;
    for c in s.chars() {
        if esc {
            esc = false;
            cur.push(c);
            continue;
        }
        match quote {
            Some(q) => {
                if c == '\\' {
                    esc = true;
                } else if c == q {
                    quote = None;
                }
                cur.push(c);
            }
            None => match c {
                '\\' => {
                    esc = true;
                    cur.push(c);
                }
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
                c => cur.push(c),
            },
        }
    }
    out.push(cur);
    out
}

pub(in crate::cdp) fn parse(selector: &str) -> Result<SelectorList, SelectorError> {
    let mut list = Vec::new();
    for member in split_top_level(selector, ',') {
        let member = member.trim();
        if member.is_empty() {
            return Err(SelectorError(format!("empty selector in {selector:?}")));
        }
        let (mut parsed, dropped) = css::parse_selector_list_checked(member);
        if !dropped.is_empty() || parsed.len() != 1 {
            return Err(SelectorError(format!(
                "unsupported or malformed selector {member:?}"
            )));
        }
        list.push(parsed.remove(0));
    }
    if list.is_empty() {
        return Err(SelectorError("empty selector".to_string()));
    }
    Ok(SelectorList(list))
}

#[derive(Clone, Copy)]
pub(in crate::cdp) struct Ctx<'a> {
    pub doc: &'a Document,
    pub focused: Option<usize>,
}

impl Ctx<'_> {
    fn state(&self, scope: Option<usize>) -> MatchState {
        let mut ms = match self.focused {
            Some(f) => MatchState::forced(
                f,
                StateSet {
                    focus: true,
                    ..StateSet::NONE
                },
            ),
            None => MatchState::NONE,
        };
        ms.scope = scope;
        ms
    }
}

impl SelectorList {
    pub(in crate::cdp) fn matches(&self, cx: Ctx<'_>, idx: usize) -> bool {
        // `el.matches(':scope')` is about the element itself
        self.matches_scoped(cx, idx, Some(idx))
    }

    fn matches_scoped(&self, cx: Ctx<'_>, idx: usize, scope: Option<usize>) -> bool {
        let ms = cx.state(scope);
        self.0
            .iter()
            .any(|s| css::selector_matches_with(cx.doc, idx, s, &ms))
    }

    /// Every descendant of `root` (document order) matching the list.
    pub(in crate::cdp) fn select_all(&self, cx: Ctx<'_>, root: Option<usize>) -> Vec<usize> {
        let mut out = Vec::new();
        let start = root.or(cx.doc.document_element);
        let Some(start) = start else { return out };
        let scope = root.or(cx.doc.document_element);
        if root.is_none() && self.matches_scoped(cx, start, scope) {
            out.push(start);
        }
        cx.doc.walk_children(start, &mut |idx, _| {
            if self.matches_scoped(cx, idx, scope) {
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
        for bad in ["p::before", "", "a,", "> p", "p >", "[x"] {
            assert!(parse(bad).is_err(), "{bad:?} must be rejected");
        }
    }
}
