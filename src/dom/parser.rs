//! Shared HTML-to-DOM builder, independent of native acquisition and CDP.
use super::Document;

fn is_doc_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// The deepest element nesting the DOM builder keeps: under the 256 the extraction pass accepts (browsers cap at 512).
pub const MAX_DOM_DEPTH: usize = 250;

/// dup in Node/Element/Document into a generic tag-stack walk.
///
/// HashTrinity faces:
///   4th Graph = parent/child adjacency via insert_with on children Vec
///   B Map    = attributes, id→element
///   NB Set   = class list
pub fn build_dom_tree(html: &str, base_uri: &str) -> Document {
    let mut doc = Document::new(base_uri);
    let b = html.as_bytes();
    let n = b.len();
    let mut i = 0;
    // Stack of element indices (the 4th Graph parent chain)
    let mut stack: Vec<usize> = Vec::new();
    // Document white space seen since the last node was created: it is the space before the next
    // node (see `Node::space_before`).
    let mut pending_ws = false;
    // The whitespace-only text dropped since the last node was created, in source order: it is
    // the `Node::ws_before` of the next node.
    let mut pending_text = String::new();

    while i < n {
        if b[i] == b'<' {
            if i + 3 < n && &b[i + 1..i + 4] == b"!--" {
                let end = find_byte_range(b, i + 4, b"-->");
                i = end.map_or(n, |e| e + 3);
                continue;
            }
            if i + 1 < n && (b[i + 1] == b'!' || b[i + 1] == b'?') {
                if i + 9 <= n && b[i + 1..i + 9].eq_ignore_ascii_case(b"!doctype") {
                    doc.has_doctype = true;
                }
                let end = memchr_byte(b, i, b'>');
                i = end.map_or(n, |e| e + 1);
                continue;
            }

            let close = i + 1 < n && b[i + 1] == b'/';
            let start = i + if close { 2 } else { 1 };

            let mut j = start;
            while j < n && !matches!(b[j], b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/') {
                j += 1;
            }
            let tag = &b[start..j.min(n)];
            let tag_lower = String::from_utf8_lossy(tag).to_lowercase();

            // Find end of tag
            let mut k = j;
            while k < n && b[k] != b'>' {
                k += 1;
            }
            if k >= n {
                break;
            }

            let attr_region = &b[j..k];
            let self_close = k > start && b[k - 1] == b'/';
            i = k + 1;

            // Skip script raw content; a real `<style>` element keeps its CSS text as
            // a text child so `css::collect_stylesheet` can find it (CSS is not HTML
            // markup, so entity-decoding does not apply to it).
            let is_script = tag_lower == "script";
            let is_style = tag_lower == "style";
            if !close && !self_close && (is_script || is_style) {
                let end_pat = if is_script {
                    b"</script" as &[u8]
                } else {
                    b"</style" as &[u8]
                };
                if let Some(e) = find_byte_range_ci(b, i, end_pat) {
                    let text = &html[i..e];
                    // JSON-LD is data, not script: it becomes a real `<script>` element with
                    // its text, so DOM readers (WebMCP `navigation_result`, `querySelector`)
                    // see it. Executable scripts are still not materialized.
                    let json_ld = is_script
                        && std::str::from_utf8(attr_region).is_ok_and(|attrs| {
                            attrs.to_ascii_lowercase().contains("application/ld+json")
                        });
                    if !text.trim().is_empty() {
                        if is_style || json_ld {
                            let el_idx =
                                doc.create_element(if json_ld { "script" } else { "style" });
                            if let Some(ns) =
                                foreign_namespace(&doc, &mut stack, &tag_lower, attr_region)
                            {
                                doc.elements[el_idx].namespace_uri = Some(ns.to_string());
                            }
                            doc.elements[el_idx].node.space_before =
                                std::mem::take(&mut pending_ws);
                            doc.elements[el_idx].node.ws_before = std::mem::take(&mut pending_text);
                            parse_attributes(&mut doc, el_idx, attr_region);
                            if let Some(&parent_idx) = stack.last() {
                                doc.append_child(parent_idx, el_idx);
                            } else {
                                doc.document_element = Some(el_idx);
                            }
                            let text_idx = doc.create_text_node(text.trim());
                            doc.append_text_child(el_idx, text_idx);
                        } else if let Some(&parent) = stack.last() {
                            if parent < doc.elements.len() {
                                if let Some(p) = doc.elements.get_mut(parent) {
                                    p.inner_html.push_str(text.trim());
                                }
                            }
                        }
                    }
                    // Consume the matching close tag too. Falling through to the generic
                    // close-tag branch popped the *parent* off the stack (the `<script>`/`<style>`
                    // element itself is never pushed), so a `<style>` in `<head>` ended `<head>`
                    // early and the following `</head>` ended `<html>`, leaving `<body>` as an
                    // orphan root.
                    i = memchr_byte(b, e, b'>').map_or(n, |gt| gt + 1);
                }
                continue;
            }

            if close {
                // Close tag — pop parent stack (4th Graph: move up)
                if !stack.is_empty() {
                    stack.pop();
                }
            } else {
                // Open tag — HTML, or foreign content (`<svg>`, `<math>` and what they hold)
                let foreign = foreign_namespace(&doc, &mut stack, &tag_lower, attr_region);
                let name = match foreign {
                    Some(crate::dom::SVG_NS) => crate::dom::svg_tag_adjust(&tag_lower).to_string(),
                    _ => tag_lower.clone(),
                };
                let el_idx = doc.create_element(&name);
                if let Some(ns) = foreign {
                    doc.elements[el_idx].namespace_uri = Some(ns.to_string());
                }
                doc.elements[el_idx].node.space_before = std::mem::take(&mut pending_ws);
                doc.elements[el_idx].node.ws_before = std::mem::take(&mut pending_text);

                // Parse attributes into B Map
                parse_attributes(&mut doc, el_idx, attr_region);

                // Wire parent-child adjacency (4th Graph face)
                if let Some(&parent_idx) = stack.last() {
                    doc.append_child(parent_idx, el_idx);
                } else if tag_lower != "template" && tag_lower != "script" {
                    // Root element — skip template/script as root
                    doc.document_element = Some(el_idx);
                }

                if !self_close
                    && (foreign.is_some() || !crate::dom::is_void_tag(tag_lower.as_bytes()))
                {
                    // Nesting is capped as browsers cap it (Blink: 512; here below the 256 of extraction): an element opened at the cap is a child of the
                    // element at the cap, not of the one just opened, and its end tag still pops, so a hostile document of
                    // 100,000 nested <div> or a million unclosed <b> cannot recurse the tree's consumers off the stack.
                    if stack.len() >= MAX_DOM_DEPTH {
                        let top = *stack.last().unwrap_or(&el_idx);
                        stack.push(top);
                    } else {
                        stack.push(el_idx);
                    }
                }
                // A newline right after the start tag of `pre`, `textarea` or `listing` is not
                // content (HTML tree construction, "in body" and "in textarea" insertion modes).
                if !self_close && matches!(tag_lower.as_str(), "pre" | "textarea" | "listing") {
                    if b.get(i) == Some(&b'\r') {
                        i += 1;
                    }
                    if b.get(i) == Some(&b'\n') {
                        i += 1;
                    }
                }
            }
        } else {
            // Text node
            let s = i;
            while i < n && b[i] != b'<' {
                i += 1;
            }
            let text = &html[s..i];
            // Document white space is the four CSS characters; a no-break space is content.
            let from_core = text.trim_start_matches(is_doc_ws);
            let core = from_core.trim_end_matches(is_doc_ws);
            let leading = from_core.len() != text.len();
            let trailing = core.len() != from_core.len();
            let space_before = std::mem::take(&mut pending_ws) || leading;
            if core.is_empty() {
                pending_ws = true;
                pending_text.push_str(text);
            } else {
                pending_ws = trailing;
                let ws_before = std::mem::take(&mut pending_text);
                if let Some(&parent_idx) = stack.last() {
                    let decoded = crate::dom::decode_html_entities(core);
                    let text_idx = doc.create_text_node(&decoded);
                    doc.nodes[text_idx].space_before = space_before;
                    doc.nodes[text_idx].ws_before = ws_before;
                    doc.nodes[text_idx].ws_lead = text[..text.len() - from_core.len()].to_string();
                    doc.nodes[text_idx].ws_trail = from_core[core.len()..].to_string();
                    doc.append_text_child(parent_idx, text_idx);
                    if parent_idx < doc.elements.len() {
                        if let Some(p) = doc.elements.get_mut(parent_idx) {
                            if p.tag_name.eq_ignore_ascii_case("title") {
                                doc.title = decoded.clone();
                            }
                        }
                    }
                }
            }
        }
    }

    doc
}

/// The namespace the start tag `tag` (lowercased, with its raw attributes) is created in: `None` for HTML. The tree
/// builder's "foreign content" rules: `<svg>`/`<math>` start a foreign subtree whose elements take their parent's
/// namespace; an HTML integration point (SVG `foreignObject`/`desc`/`title`, MathML text and `annotation-xml`) hands its
/// children back to HTML, and an HTML-only start tag (`div`, `p`, ...) pops the foreign elements first.
fn foreign_namespace(
    doc: &Document,
    stack: &mut Vec<usize>,
    tag: &str,
    attrs: &[u8],
) -> Option<&'static str> {
    let own = |t: &str| match t {
        "svg" => Some(crate::dom::SVG_NS),
        "math" => Some(crate::dom::MATHML_NS),
        _ => None,
    };
    loop {
        let Some(&top) = stack.last() else {
            return own(tag);
        };
        let Some(p) = doc.elements.get(top) else {
            return own(tag);
        };
        if p.is_html() {
            return own(tag);
        }
        let in_text_ip =
            p.is_mathml_text_integration_point() && !matches!(tag, "mglyph" | "malignmark");
        if in_text_ip || p.is_html_integration_point() {
            return own(tag);
        }
        if p.tag_name == "annotation-xml" && tag == "svg" {
            return Some(crate::dom::SVG_NS);
        }
        let font_attrs = tag == "font" && {
            let a = String::from_utf8_lossy(attrs).to_ascii_lowercase();
            a.contains("color") || a.contains("face") || a.contains("size")
        };
        if !crate::dom::breaks_out_of_foreign(tag, font_attrs) {
            return match p.namespace_uri.as_deref() {
                Some(crate::dom::SVG_NS) => Some(crate::dom::SVG_NS),
                _ => Some(crate::dom::MATHML_NS),
            };
        }
        // leave foreign content: pop until an HTML element or an integration point is current (the root of a fragment
        // parse stands for its context element and stays)
        if p.attr("id") == Some("__wf_frag") {
            return own(tag);
        }
        stack.pop();
    }
}

/// Parse raw attribute bytes into B Map (replace merge). Collapses the ×21
/// `attr_val` / `hasAttribute` / `toggleAttribute` patterns from Lightpanda.
fn parse_attributes(doc: &mut Document, el_idx: usize, attrs: &[u8]) {
    if attrs.is_empty() {
        return;
    }
    let mut pos = 0;
    let n = attrs.len();
    while pos < n {
        // Skip whitespace
        while pos < n && attrs[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= n {
            break;
        }

        // Key
        let ks = pos;
        while pos < n
            && attrs[pos] != b'='
            && !attrs[pos].is_ascii_whitespace()
            && attrs[pos] != b'/'
        {
            pos += 1;
        }
        let key = String::from_utf8_lossy(&attrs[ks..pos]).to_lowercase();
        if key.is_empty() {
            pos += 1;
            continue;
        }

        // A value follows only when the key is followed (after optional whitespace) by `=`;
        // otherwise this is a boolean attribute (`<input readonly value="x">`) and the next
        // token is a separate attribute, not its value.
        let mut after = pos;
        while after < n && attrs[after].is_ascii_whitespace() {
            after += 1;
        }
        let has_value = after < n && attrs[after] == b'=';
        if has_value {
            pos = after + 1;
            while pos < n && attrs[pos].is_ascii_whitespace() {
                pos += 1;
            }
        }

        // Value
        let val = if !has_value {
            "".to_string()
        } else if pos < n && (attrs[pos] == b'"' || attrs[pos] == b'\'') {
            let q = attrs[pos];
            pos += 1;
            let vs = pos;
            while pos < n && attrs[pos] != q {
                pos += 1;
            }
            let v = String::from_utf8_lossy(&attrs[vs..pos]).to_string();
            if pos < n {
                pos += 1;
            }
            v
        } else if pos < n && !attrs[pos].is_ascii_whitespace() && attrs[pos] != b'>' {
            let vs = pos;
            while pos < n && !attrs[pos].is_ascii_whitespace() && attrs[pos] != b'>' {
                pos += 1;
            }
            String::from_utf8_lossy(&attrs[vs..pos]).to_string()
        } else {
            "".to_string()
        };

        if let Some(el) = doc.elements.get_mut(el_idx) {
            // an SVG or MathML element's attribute names get the spec's camel case back (`viewbox` -> `viewBox`)
            let name = match el.namespace_uri.as_deref() {
                Some(ns @ (crate::dom::SVG_NS | crate::dom::MATHML_NS)) => {
                    crate::dom::foreign_attr_adjust(ns, &key).to_string()
                }
                _ => key.clone(),
            };
            el.set_attr(&name, &crate::dom::decode_html_entities(&val));
        }
    }

    // Parse class list (NB Set) from the class attribute
    if let Some(el) = doc.elements.get_mut(el_idx) {
        el.parse_class_attr();
    }
}

#[inline]
pub(crate) fn memchr_byte(b: &[u8], from: usize, c: u8) -> Option<usize> {
    b[from..].iter().position(|&x| x == c).map(|p| p + from)
}

#[inline]
pub(crate) fn find_byte_range(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    b[from..]
        .windows(pat.len())
        .position(|w| w == pat)
        .map(|p| p + from)
}

#[inline]
pub(crate) fn find_byte_range_ci(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    if pat.is_empty() || from + pat.len() > b.len() {
        return None;
    }
    b[from..]
        .windows(pat.len())
        .position(|w| w.eq_ignore_ascii_case(pat))
        .map(|p| p + from)
}
