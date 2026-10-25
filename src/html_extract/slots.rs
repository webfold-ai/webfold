//! Slot projection for declarative shadow DOM, as a rewrite of the source before scanning.
//!
//! A host written as `<x-card><template shadowrootmode="open">…<slot name="a">fallback</slot>…
//! </template><span slot="a">light</span></x-card>` renders the light child *where the slot is*.
//! The scanner reads text in source order, so without this pass the shadow content comes first and
//! every light child after it. The pass rewrites such a host to its composed form: the shadow
//! content with each `<slot>` replaced by the light children assigned to it (the slot's own
//! fallback when none are), `slot="…"` matching by name, unnamed children and text going to the
//! default slot. It runs only when the source mentions a shadow root, and leaves the source
//! untouched, byte for byte, when anything about the host is not understood.
//!
//! Choices, all deliberate: a shadow root with no `<slot>` at all is left alone (light children
//! stay after the shadow content, as before); light children assigned to no slot are appended
//! after the composed content instead of dropped (a browser would not render them, but a reader
//! that loses text is worse than one that keeps it); a `<slot>` inside another slot's fallback is
//! not projected; each name is consumed by its first slot, as in a browser.

use super::scan::{attr_val, find_ci, is_void_tag, rawtext_end, tag_end};
use std::borrow::Cow;

const MAX_DEPTH: usize = 8;

/// The source with every understood slotted host composed; borrowed when nothing changed.
pub(super) fn project(html: &str) -> Cow<'_, str> {
    if !has_shadow_template(html.as_bytes()) {
        return Cow::Borrowed(html);
    }
    let out = project_depth(html, 0);
    if out == html {
        Cow::Borrowed(html)
    } else {
        Cow::Owned(out)
    }
}

/// Whether the source holds a `<template>` that declares a shadow root. A SIMD substring search for
/// the tag opener (lowercase or uppercase, as servers emit it) and a look at each template's own
/// attributes: pages without a template cost one memory-speed pass, not a case-insensitive scan.
fn has_shadow_template(b: &[u8]) -> bool {
    [&b"<template"[..], b"<TEMPLATE"].iter().any(|opener| {
        memchr::memmem::find_iter(b, opener).any(|at| {
            let after = at + opener.len();
            tag_end(b, after).is_some_and(|end| {
                let attrs = &b[after..end];
                !attr_val(attrs, b"shadowrootmode").is_empty()
                    || !attr_val(attrs, b"shadowroot").is_empty()
            })
        })
    })
}

/// One tag found by [`next_tag`].
struct Tag {
    start: usize,
    end: usize,
    name: String,
    close: bool,
    self_close: bool,
}

/// The next element tag at or after `from`, skipping comments, doctypes, text and raw-text bodies.
fn next_tag(b: &[u8], mut from: usize) -> Option<Tag> {
    loop {
        let lt = memchr::memchr(b'<', b.get(from..)?)? + from;
        if b[lt..].starts_with(b"<!--") {
            from = find_ci(b, lt + 4, b"-->").map_or(b.len(), |e| e + 3);
            continue;
        }
        let close = b.get(lt + 1) == Some(&b'/');
        let name_at = lt + 1 + usize::from(close);
        if !b.get(name_at).is_some_and(u8::is_ascii_alphabetic) {
            from = lt + 1;
            continue;
        }
        let mut j = name_at;
        while j < b.len() && !b[j].is_ascii_whitespace() && !matches!(b[j], b'>' | b'/') {
            j += 1;
        }
        let end = tag_end(b, j)?;
        let name = String::from_utf8_lossy(&b[name_at..j]).to_ascii_lowercase();
        let self_close = b[end - 1] == b'/';
        if !close && matches!(name.as_str(), "script" | "style") && !self_close {
            // the body is text, whatever it contains
            let closer: &[u8] = if name == "script" {
                b"</script"
            } else {
                b"</style"
            };
            let stop = rawtext_end(b, end + 1, closer).unwrap_or(b.len());
            return Some(Tag {
                start: lt,
                end: stop.saturating_sub(1).max(end),
                name,
                close,
                self_close: true,
            });
        }
        return Some(Tag {
            start: lt,
            end,
            name,
            close,
            self_close,
        });
    }
}

/// End (exclusive) of the element whose open tag is `open`: the byte after its matching close tag.
fn element_end(b: &[u8], open: &Tag) -> Option<usize> {
    if open.self_close || is_void_tag(open.name.as_bytes()) {
        return Some(open.end + 1);
    }
    let mut depth = 1usize;
    let mut at = open.end + 1;
    while let Some(t) = next_tag(b, at) {
        at = t.end + 1;
        if t.self_close || is_void_tag(t.name.as_bytes()) {
            continue;
        }
        if t.close {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        } else {
            depth += 1;
        }
    }
    None
}

fn is_shadow_template(b: &[u8], t: &Tag) -> bool {
    t.name == "template" && !t.close && {
        let attrs = &b[t.start + 1 + t.name.len()..t.end];
        !attr_val(attrs, b"shadowrootmode").is_empty() || !attr_val(attrs, b"shadowroot").is_empty()
    }
}

/// Light children of a host, each with the slot it names (`""` for the default slot).
fn light_children(html: &str, mut at: usize, host_close: usize) -> Option<Vec<(String, &str)>> {
    let b = html.as_bytes();
    let mut out: Vec<(String, &str)> = Vec::new();
    let mut text_from = at;
    while at < host_close {
        let Some(t) = next_tag(b, at) else { break };
        if t.start >= host_close {
            break;
        }
        if t.close {
            return None; // stray close tag: not a shape we understand
        }
        if text_from < t.start && !html[text_from..t.start].trim().is_empty() {
            out.push((String::new(), &html[text_from..t.start]));
        }
        let end = element_end(b, &t)?;
        if end > host_close {
            return None;
        }
        let attrs = &b[t.start + 1 + t.name.len()..t.end];
        out.push((attr_val(attrs, b"slot"), &html[t.start..end]));
        at = end;
        text_from = end;
    }
    if text_from < host_close && !html[text_from..host_close].trim().is_empty() {
        out.push((String::new(), &html[text_from..host_close]));
    }
    Some(out)
}

fn project_depth(html: &str, depth: usize) -> String {
    let b = html.as_bytes();
    let mut out = String::with_capacity(html.len());
    let mut copied = 0;
    let mut at = 0;
    // open elements, to find the host a shadow template belongs to
    let mut stack: Vec<Tag> = Vec::new();
    while let Some(t) = next_tag(b, at) {
        at = t.end + 1;
        if t.close {
            if let Some(pos) = stack.iter().rposition(|o| o.name == t.name) {
                stack.truncate(pos);
            }
            continue;
        }
        if is_shadow_template(b, &t) && depth < MAX_DEPTH {
            if let (Some(host), Some(tpl_end)) = (stack.last(), element_end(b, &t)) {
                if let Some(rewrite) = compose(html, host, &t, tpl_end, depth) {
                    // `rewrite` replaces everything from the end of the host's open tag to the end of its close tag
                    out.push_str(&html[copied..host.end + 1]);
                    out.push_str(&rewrite.body);
                    copied = rewrite.host_end;
                    at = rewrite.host_end;
                    stack.pop();
                    continue;
                }
            }
        }
        if !t.self_close && !is_void_tag(t.name.as_bytes()) {
            stack.push(t);
        }
    }
    out.push_str(&html[copied..]);
    out
}

struct Composed {
    body: String,
    host_end: usize,
}

/// Compose one host: `host` is its open tag, `tpl` the shadow template (ending at `tpl_end`).
fn compose(html: &str, host: &Tag, tpl: &Tag, tpl_end: usize, depth: usize) -> Option<Composed> {
    let b = html.as_bytes();
    let host_end = element_end(b, host)?;
    // the host's close tag starts at the last `</` before host_end
    let close_at = html[..host_end].rfind("</")?;
    let inner_start = tpl.end + 1;
    let inner_end = html[..tpl_end].rfind("</")?;
    let shadow = &html[inner_start..inner_end];
    if find_ci(shadow.as_bytes(), 0, b"<slot").is_none() {
        return None; // no slot: leave the host exactly as it was
    }
    let mut light = light_children(html, tpl_end, close_at)?;
    let mut body = String::new();
    let sb = shadow.as_bytes();
    let (mut at, mut copied) = (0, 0);
    while let Some(t) = next_tag(sb, at) {
        at = t.end + 1;
        if t.close || t.name != "slot" {
            continue;
        }
        let slot_end = element_end(sb, &t)?;
        let attrs = &sb[t.start + 1 + t.name.len()..t.end];
        let name = attr_val(attrs, b"name");
        body.push_str(&shadow[copied..t.start]);
        let mut assigned = String::new();
        light.retain(|(slot, frag)| {
            let take = *slot == name;
            if take {
                assigned.push_str(frag);
            }
            !take
        });
        if assigned.is_empty() {
            // the fallback is whatever sits between the slot's tags
            let fallback_start = t.end + 1;
            let fallback_end = shadow[..slot_end]
                .rfind("</")
                .filter(|&e| e >= fallback_start)
                .unwrap_or(fallback_start);
            if !t.self_close {
                body.push_str(&shadow[fallback_start..fallback_end]);
            }
        } else {
            body.push_str(&assigned);
        }
        copied = slot_end;
        at = slot_end;
    }
    body.push_str(&shadow[copied..]);
    for (_, frag) in &light {
        body.push_str(frag);
    }
    body.push_str(&html[close_at..host_end]);
    // nested hosts, in the shadow content or in the light children, are composed the same way
    let body = if depth + 1 < MAX_DEPTH {
        project_depth(&body, depth + 1)
    } else {
        body
    };
    Some(Composed { body, host_end })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(html: &str) -> String {
        crate::render(&crate::to_blocks(&project(html), ""), None, 1).0
    }

    #[test]
    fn light_children_land_at_their_slots() {
        let html = r#"<x-card><template shadowrootmode="open"><h1>Title</h1><slot name="body"><p>fallback body</p></slot><div>Foot</div><slot></slot></template><p slot="body">Slotted body</p><p>Default child</p></x-card>"#;
        let md = text(html);
        let (t, b, f, d) = (
            md.find("Title"),
            md.find("Slotted body"),
            md.find("Foot"),
            md.find("Default child"),
        );
        assert!(t < b && b < f && f < d, "{md}");
        assert!(!md.contains("fallback body"), "{md}");
    }

    #[test]
    fn fallback_shows_when_nothing_is_assigned_and_unassigned_light_is_kept() {
        let html = r#"<x-card><template shadowrootmode="open"><slot name="a"><p>fallback A</p></slot></template><p slot="zzz">unassigned light</p></x-card>"#;
        let md = text(html);
        assert!(
            md.contains("fallback A") && md.contains("unassigned light"),
            "{md}"
        );
        assert!(md.find("fallback A") < md.find("unassigned light"));
    }

    #[test]
    fn a_name_is_consumed_by_its_first_slot_and_text_goes_to_the_default_slot() {
        let html = r#"<x-a><template shadowrootmode="open"><slot name="n"></slot>|<slot name="n"><i>second fallback</i></slot>|<slot></slot></template><b slot="n">once</b>loose text</x-a>"#;
        let md = text(html);
        assert_eq!(md.matches("once").count(), 1, "{md}");
        assert!(
            md.contains("second fallback") && md.contains("loose text"),
            "{md}"
        );
    }

    #[test]
    fn nested_hosts_in_shadow_and_light_content_compose_too() {
        let html = r#"<x-outer><template shadowrootmode="open"><h1>Outer</h1><x-inner><template shadowrootmode="open"><slot></slot></template><span>passed through</span></x-inner><slot name="s"></slot></template><p slot="s">outer slotted</p></x-outer>"#;
        let md = text(html);
        assert!(
            md.find("Outer") < md.find("passed through")
                && md.find("passed through") < md.find("outer slotted"),
            "{md}"
        );
    }

    #[test]
    fn hosts_that_are_not_understood_and_pages_without_shadow_roots_are_untouched() {
        let no_slot =
            r#"<x-a><template shadowrootmode="open"><p>shadow</p></template><p>light</p></x-a>"#;
        assert_eq!(project(no_slot), no_slot);
        let plain = "<div><p>nothing to see</p></div>";
        assert!(matches!(project(plain), Cow::Borrowed(_)));
        let broken = r#"<x-a><template shadowrootmode="open"><slot></slot></template><p>unclosed"#;
        assert_eq!(project(broken), broken);
        let script = r#"<script>var s = "<x-a><template shadowrootmode=open><slot></slot></template>";</script><p>x</p>"#;
        assert_eq!(project(script), script);
    }

    #[test]
    fn hostile_depth_terminates() {
        let mut html = String::new();
        for _ in 0..40 {
            html.push_str(r#"<x-a><template shadowrootmode="open"><slot></slot></template>"#);
        }
        html.push_str("<p>deep</p>");
        for _ in 0..40 {
            html.push_str("</x-a>");
        }
        let _ = project(&html);
    }
}
