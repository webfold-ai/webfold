//! A minimal HTML tokenizer + arena tree builder, scoped to well-formed table
//! markup (spreadsheet/report exports — the workload this crate targets, not
//! general-purpose HTML5). No adoption-agency algorithm, no foster-parenting,
//! no error recovery: malformed input produces a best-effort tree, not a
//! spec-exact one. `<style>`/`<script>` content is captured as raw text (HTML5
//! treats both as "raw text elements" — `<` inside them isn't markup).

pub type NodeId = usize;

pub struct Node {
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub data: NodeData,
}

pub enum NodeData {
    Document,
    Element {
        tag: String,
        attrs: Vec<(String, String)>,
    },
    Text(String),
}

pub struct Dom {
    pub nodes: Vec<Node>,
}

impl Dom {
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    pub fn root(&self) -> NodeId {
        0
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id]
    }
}

impl Node {
    pub fn tag(&self) -> Option<&str> {
        match &self.data {
            NodeData::Element { tag, .. } => Some(tag),
            _ => None,
        }
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "unconnected outside tests: see docs/DISCONNECTED-CODE.md"))]
    pub fn attr(&self, name: &str) -> Option<&str> {
        match &self.data {
            NodeData::Element { attrs, .. } => attrs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str()),
            _ => None,
        }
    }

    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.attr("class").unwrap_or_default().split_whitespace()
    }
}

/// Elements with no closing tag and no children (HTML5 "void elements").
fn is_void(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

/// `<style>`/`<script>` content is raw text, not markup — HTML5's own rule,
/// needed here because CSS can legitimately contain `<`/`>` in comments or
/// (for script) in expressions, which would otherwise desync the tokenizer.
fn is_raw_text(tag: &str) -> bool {
    matches!(tag, "style" | "script")
}

pub fn parse(input: &str) -> Dom {
    let bytes = input.as_bytes();
    let mut dom = Dom {
        nodes: vec![Node {
            parent: None,
            children: Vec::new(),
            data: NodeData::Document,
        }],
    };
    let mut stack: Vec<NodeId> = vec![0];
    let mut i = 0usize;
    let mut text_start = 0usize;

    // Whitespace-only text nodes are kept (matching a real DOM) rather than
    // dropped here — collapsing insignificant whitespace is a layout-time
    // decision (CSS `white-space`), not something the parser should decide.
    macro_rules! flush_text {
        ($end:expr) => {
            if $end > text_start {
                let decoded = decode_entities(&input[text_start..$end]);
                if !decoded.is_empty() {
                    push_child(&mut dom, &stack, NodeData::Text(decoded));
                }
            }
        };
    }

    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }

        // Comment: <!-- ... -->
        if input[i..].starts_with("<!--") {
            flush_text!(i);
            let end = input[i..]
                .find("-->")
                .map(|p| i + p + 3)
                .unwrap_or(bytes.len());
            i = end;
            text_start = i;
            continue;
        }
        // Doctype / other bang declarations: skip to '>'.
        if input[i..].starts_with("<!") {
            flush_text!(i);
            let end = input[i..]
                .find('>')
                .map(|p| i + p + 1)
                .unwrap_or(bytes.len());
            i = end;
            text_start = i;
            continue;
        }
        // End tag: </tag>
        if input[i..].starts_with("</") {
            flush_text!(i);
            let close = input[i..].find('>').map(|p| i + p).unwrap_or(bytes.len());
            let name = input[i + 2..close].trim().to_ascii_lowercase();
            // Pop until we find a matching open element (or give up at the
            // document root) — tolerant of a stray/mismatched close tag
            // rather than corrupting the whole remaining tree.
            if let Some(pos) = stack
                .iter()
                .rposition(|&id| dom.node(id).tag() == Some(name.as_str()))
            {
                stack.truncate(pos);
            }
            i = close + 1;
            text_start = i;
            continue;
        }
        // Start tag.
        if i + 1 < bytes.len() && (bytes[i + 1].is_ascii_alphabetic()) {
            flush_text!(i);
            let (tag, attrs, self_close, after) = parse_start_tag(input, i);
            let id = push_child(
                &mut dom,
                &stack,
                NodeData::Element {
                    tag: tag.clone(),
                    attrs,
                },
            );
            i = after;
            text_start = i;

            if is_raw_text(&tag) {
                let close_tag = format!("</{tag}");
                let end = find_ci(input, &close_tag, i).unwrap_or(bytes.len());
                if end > i {
                    push_child(&mut dom, &[id], NodeData::Text(input[i..end].to_string()));
                }
                let after_close = input[end..]
                    .find('>')
                    .map(|p| end + p + 1)
                    .unwrap_or(bytes.len());
                i = after_close;
                text_start = i;
                continue;
            }
            if !self_close && !is_void(&tag) {
                stack.push(id);
            }
            continue;
        }
        // A bare '<' not starting a recognized construct (e.g. "a < b" in
        // text): treat it as a literal character, not a tag.
        i += 1;
    }
    flush_text!(bytes.len());
    dom
}

fn push_child(dom: &mut Dom, stack: &[NodeId], data: NodeData) -> NodeId {
    let parent = *stack.last().expect("stack always has the document root");
    let id = dom.nodes.len();
    dom.nodes.push(Node {
        parent: Some(parent),
        children: Vec::new(),
        data,
    });
    dom.nodes[parent].children.push(id);
    id
}

/// Case-insensitive substring search from `from`, for locating a raw-text
/// element's closing tag (`</style`, `</script`) without allocating.
fn find_ci(haystack: &str, needle: &str, from: usize) -> Option<usize> {
    let hay = haystack.as_bytes();
    let pat = needle.as_bytes();
    if pat.is_empty() || from + pat.len() > hay.len() {
        return None;
    }
    (from..=hay.len() - pat.len()).find(|&start| {
        hay[start..start + pat.len()]
            .iter()
            .zip(pat)
            .all(|(a, b)| a.to_ascii_lowercase() == b.to_ascii_lowercase())
    })
}

/// Parses `<tag attr="val" attr2 attr3='val3'>` (or self-closing `/>`)
/// starting at `start` (the `<`). Returns (lowercased tag, attrs, self_close,
/// byte offset just past the `>`).
fn parse_start_tag(input: &str, start: usize) -> (String, Vec<(String, String)>, bool, usize) {
    let bytes = input.as_bytes();
    let mut i = start + 1;
    let tag_start = i;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
        i += 1;
    }
    let tag = input[tag_start..i].to_ascii_lowercase();

    let mut attrs = Vec::new();
    let mut self_close = false;
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'>' {
            i += 1;
            break;
        }
        if bytes[i] == b'/' {
            self_close = true;
            i += 1;
            continue;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'>'
            && bytes[i] != b'/'
        {
            i += 1;
        }
        if i == name_start {
            // Stray '<'/unexpected byte inside a tag; skip it rather than loop forever.
            i += 1;
            continue;
        }
        let name = input[name_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let value = if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let val_start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                let val = decode_entities(&input[val_start..i]);
                if i < bytes.len() {
                    i += 1; // closing quote
                }
                val
            } else {
                let val_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' {
                    i += 1;
                }
                decode_entities(&input[val_start..i])
            }
        } else {
            String::new()
        };
        attrs.push((name, value));
    }
    (tag, attrs, self_close, i)
}

/// The common named entities plus numeric (`&#NN;`, `&#xNN;`) references.
/// Not the full HTML5 named-entity table — spreadsheet/report exports don't
/// use the exotic ones, and an unrecognized `&name;` passes through verbatim
/// rather than erroring.
fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut chars = s.char_indices().peekable();
    while let Some((idx, c)) = chars.next() {
        if c != '&' {
            out.push(c);
            continue;
        }
        let rest = &s[idx..];
        let Some(semi) = rest.find(';') else {
            out.push('&');
            continue;
        };
        if semi > 12 {
            out.push('&');
            continue;
        }
        let entity = &rest[1..semi];
        let resolved = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            _ => entity
                .strip_prefix("#x")
                .or_else(|| entity.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| {
                    entity
                        .strip_prefix('#')
                        .and_then(|dec| dec.parse::<u32>().ok())
                })
                .and_then(char::from_u32),
        };
        match resolved {
            Some(ch) => {
                out.push(ch);
                for _ in 0..semi {
                    chars.next();
                }
            }
            None => out.push('&'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(dom: &Dom) -> Vec<&str> {
        dom.nodes.iter().filter_map(|n| n.tag()).collect()
    }

    #[test]
    fn parses_a_simple_table() {
        let dom = parse(r#"<table><tr><td class="a">One</td><td class="b">Two</td></tr></table>"#);
        let t = tags(&dom);
        assert_eq!(t, vec!["table", "tr", "td", "td"]);
        let first_td = dom
            .nodes
            .iter()
            .position(|n| n.tag() == Some("td"))
            .unwrap();
        assert_eq!(dom.node(first_td).attr("class"), Some("a"));
    }

    #[test]
    fn style_content_is_raw_text_not_markup() {
        let dom = parse(r#"<style>td.x { content: "<not a tag>"; }</style><p>hi</p>"#);
        let style_id = dom
            .nodes
            .iter()
            .position(|n| n.tag() == Some("style"))
            .unwrap();
        let text_id = dom.node(style_id).children[0];
        match &dom.node(text_id).data {
            NodeData::Text(t) => assert!(t.contains("<not a tag>")),
            _ => panic!("expected text child"),
        }
        assert!(
            tags(&dom).contains(&"p"),
            "parsing resumed correctly after </style>"
        );
    }

    #[test]
    fn void_elements_have_no_children_and_dont_open_a_scope() {
        let dom = parse(r#"<div><br><span>after</span></div>"#);
        let t = tags(&dom);
        assert_eq!(t, vec!["div", "br", "span"]);
        let div_id = dom
            .nodes
            .iter()
            .position(|n| n.tag() == Some("div"))
            .unwrap();
        let span_id = dom
            .nodes
            .iter()
            .position(|n| n.tag() == Some("span"))
            .unwrap();
        // span is a sibling of br under div, NOT a child of br.
        assert!(dom.node(div_id).children.contains(&span_id));
    }

    #[test]
    fn decodes_common_entities() {
        let dom = parse("<p>A &amp; B &nbsp;&lt;3</p>");
        let p_id = dom.nodes.iter().position(|n| n.tag() == Some("p")).unwrap();
        let text_id = dom.node(p_id).children[0];
        match &dom.node(text_id).data {
            NodeData::Text(t) => assert_eq!(t, "A & B \u{a0}<3"),
            _ => panic!("expected text child"),
        }
    }

    #[test]
    fn mismatched_close_tag_does_not_corrupt_the_tree() {
        let dom = parse("<div><span>text</div></span>");
        // Tolerant recovery: the stray </span> after </div> should not panic
        // or leave the parser stuck; the div/span/text structure still exists.
        assert!(tags(&dom).contains(&"div"));
        assert!(tags(&dom).contains(&"span"));
    }
}
