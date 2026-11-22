//! Bounded HTML scanner for the a11y rules: one flat arena of elements with parent links, plus
//! the shared helpers the rules read (hidden state, accessible names, labels, text).
//!
//! The scanner is not an HTML5 parser. It handles the cases the rules depend on: void elements,
//! raw-text elements, comments, implied end tags for list, definition, table and paragraph
//! items, and stray end tags. Element count and nesting depth are capped, and no recursion is
//! used, so malformed input cannot panic or blow the stack.

use std::collections::HashMap;

/// Elements kept per page. Anything past this is dropped.
pub const MAX_ELEMENTS: usize = 60_000;
/// Open-element nesting kept on the stack. Deeper elements attach but are not pushed.
pub const MAX_DEPTH: usize = 128;

const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr", "keygen",
];
/// Elements whose content is text, not markup.
const RAW_TEXT: &[&str] = &["script", "style", "textarea", "title", "noscript"];
/// Descendant subtrees that never contribute text or names.
const SKIP_TEXT: &[&str] = &["script", "style", "noscript", "template"];
/// Start tags that close an open `<p>`.
const CLOSES_P: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "details",
    "dialog",
    "div",
    "dl",
    "fieldset",
    "figure",
    "footer",
    "form",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "main",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "ul",
];

/// One child edge: an element or a run of text.
#[derive(Debug, Clone)]
pub enum Kid {
    Elem(usize),
    Text(String),
}

/// One element. Attribute names are lowercase; the first occurrence of a duplicate wins.
#[derive(Debug, Clone)]
pub struct Elem {
    pub tag: String,
    pub attrs: Vec<(String, String)>,
    pub parent: Option<usize>,
    pub kids: Vec<Kid>,
    /// Byte offset of the start tag in the source.
    pub offset: usize,
}

/// A parsed page. Element 0 is a synthetic `#document` node.
#[derive(Debug, Clone, Default)]
pub struct Doc {
    pub elems: Vec<Elem>,
    /// Elements by id attribute, in document order.
    pub ids: HashMap<String, Vec<usize>>,
    /// `label` elements by their `for` value.
    pub label_for: HashMap<String, Vec<usize>>,
}

impl Elem {
    fn new(tag: &str, parent: Option<usize>, offset: usize) -> Self {
        Self {
            tag: tag.to_string(),
            attrs: Vec::new(),
            parent,
            kids: Vec::new(),
            offset,
        }
    }
}

/// Parse HTML into a bounded element arena. Never fails.
pub fn parse(src: &str) -> Doc {
    let mut p = Parser {
        src,
        b: src.as_bytes(),
        doc: Doc {
            elems: vec![Elem::new("#document", None, 0)],
            ..Doc::default()
        },
        stack: vec![0],
    };
    p.run();
    p.doc.index();
    p.doc
}

struct StartTag {
    name: String,
    attrs: Vec<(String, String)>,
    end: usize,
    self_closing: bool,
}

struct Parser<'a> {
    src: &'a str,
    b: &'a [u8],
    doc: Doc,
    stack: Vec<usize>,
}

impl Parser<'_> {
    fn run(&mut self) {
        let b = self.b;
        let n = b.len();
        let mut i = 0;
        let mut text_from = 0;
        while i < n {
            if b[i] != b'<' {
                i += 1;
                continue;
            }
            let rest = &b[i..];
            if rest.starts_with(b"<!--") {
                self.text(text_from, i);
                i = find(b, i + 4, b"-->").map_or(n, |e| e + 3);
                text_from = i;
            } else if rest.starts_with(b"<!") || rest.starts_with(b"<?") {
                self.text(text_from, i);
                i = find(b, i + 2, b">").map_or(n, |e| e + 1);
                text_from = i;
            } else if rest.starts_with(b"</") && rest.get(2).is_some_and(u8::is_ascii_alphabetic) {
                self.text(text_from, i);
                let (name, end) = read_name(b, i + 2);
                i = find(b, end, b">").map_or(n, |e| e + 1);
                self.end_tag(&name);
                text_from = i;
            } else if rest.get(1).is_some_and(u8::is_ascii_alphabetic) {
                self.text(text_from, i);
                let start = i;
                match parse_start_tag(self.src, i + 1) {
                    None => i = n,
                    Some(tag) => {
                        i = tag.end;
                        let raw = RAW_TEXT.contains(&tag.name.as_str()) && !tag.self_closing;
                        let name = tag.name.clone();
                        self.start_tag(tag, start);
                        if raw {
                            let close = find_ci(b, i, format!("</{name}").as_bytes());
                            let body_end = close.unwrap_or(n);
                            self.text(i, body_end);
                            i = body_end;
                        }
                    }
                }
                text_from = i;
            } else {
                // A literal '<' that opens no markup: leave it in the surrounding text.
                i += 1;
            }
        }
        self.text(text_from, n);
    }

    /// Append the decoded text between two byte offsets to the current element.
    fn text(&mut self, from: usize, to: usize) {
        if from >= to {
            return;
        }
        let src = self.src;
        let Some(raw) = src.get(from..to) else {
            return;
        };
        let top = self.top();
        if top == 0 && raw.trim().is_empty() {
            return;
        }
        let decoded = decode_entities(raw);
        self.doc.elems[top].kids.push(Kid::Text(decoded));
    }

    fn top(&self) -> usize {
        self.stack.last().copied().unwrap_or(0)
    }

    fn start_tag(&mut self, tag: StartTag, offset: usize) {
        self.implicit_close(&tag.name);
        if self.doc.elems.len() >= MAX_ELEMENTS {
            return;
        }
        let parent = self.top();
        let idx = self.doc.elems.len();
        let mut elem = Elem::new(&tag.name, Some(parent), offset);
        elem.attrs = tag.attrs;
        let void = VOID.contains(&tag.name.as_str());
        self.doc.elems.push(elem);
        self.doc.elems[parent].kids.push(Kid::Elem(idx));
        if !void && !tag.self_closing && self.stack.len() < MAX_DEPTH {
            self.stack.push(idx);
        }
    }

    fn implicit_close(&mut self, name: &str) {
        match name {
            "li" => self.close_until(&["li"], &["ul", "ol", "menu"]),
            "dt" | "dd" => self.close_until(&["dt", "dd"], &["dl"]),
            "tr" => self.close_until(&["tr"], &["table", "thead", "tbody", "tfoot"]),
            "td" | "th" => self.close_until(&["td", "th"], &["tr", "table"]),
            "thead" | "tbody" | "tfoot" => {
                self.close_until(&["thead", "tbody", "tfoot"], &["table"])
            }
            "option" => self.close_until(&["option"], &["select", "datalist", "optgroup"]),
            _ if CLOSES_P.contains(&name) => {
                if self.tag_at_top_is("p") {
                    self.stack.pop();
                }
            }
            _ => {}
        }
    }

    fn tag_at_top_is(&self, tag: &str) -> bool {
        self.stack
            .last()
            .and_then(|&i| self.doc.elems.get(i))
            .is_some_and(|e| e.tag == tag)
    }

    /// Pop the stack down to (and including) the nearest `close` element, unless a `scope`
    /// element is met first.
    fn close_until(&mut self, close: &[&str], scope: &[&str]) {
        let mut k = self.stack.len();
        while k > 1 {
            k -= 1;
            let tag = self
                .doc
                .elems
                .get(self.stack[k])
                .map_or("", |e| e.tag.as_str());
            if close.contains(&tag) {
                self.stack.truncate(k);
                return;
            }
            if scope.contains(&tag) {
                return;
            }
        }
    }

    fn end_tag(&mut self, name: &str) {
        if VOID.contains(&name) {
            return;
        }
        let mut k = self.stack.len();
        while k > 1 {
            k -= 1;
            let tag = self
                .doc
                .elems
                .get(self.stack[k])
                .map_or("", |e| e.tag.as_str());
            if tag == name {
                self.stack.truncate(k);
                return;
            }
        }
    }
}

impl Doc {
    fn index(&mut self) {
        for i in 1..self.elems.len() {
            let (id, is_label, for_attr) = {
                let e = &self.elems[i];
                let id = e
                    .attrs
                    .iter()
                    .find(|(k, _)| k == "id")
                    .map(|(_, v)| v.clone());
                let for_attr = e
                    .attrs
                    .iter()
                    .find(|(k, _)| k == "for")
                    .map(|(_, v)| v.clone());
                (id, e.tag == "label", for_attr)
            };
            if let Some(id) = id.filter(|s| !s.is_empty()) {
                self.ids.entry(id).or_default().push(i);
            }
            if is_label {
                if let Some(f) = for_attr {
                    self.label_for.entry(f).or_default().push(i);
                }
            }
        }
    }

    /// Element indices in document order, excluding the synthetic document node.
    pub fn all(&self) -> std::ops::Range<usize> {
        1..self.elems.len()
    }

    pub fn tag(&self, i: usize) -> &str {
        self.elems.get(i).map_or("", |e| e.tag.as_str())
    }

    pub fn attr(&self, i: usize, name: &str) -> Option<&str> {
        self.elems
            .get(i)?
            .attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// The attribute's value when present and not blank after trimming.
    pub fn attr_text(&self, i: usize, name: &str) -> Option<String> {
        self.attr(i, name)
            .map(|v| collapse(v))
            .filter(|v| !v.is_empty())
    }

    pub fn has(&self, i: usize, name: &str) -> bool {
        self.attr(i, name).is_some()
    }

    pub fn parent(&self, i: usize) -> Option<usize> {
        self.elems.get(i)?.parent
    }

    /// Element children, in order.
    pub fn child_elems(&self, i: usize) -> Vec<usize> {
        self.elems.get(i).map_or_else(Vec::new, |e| {
            e.kids
                .iter()
                .filter_map(|k| match k {
                    Kid::Elem(c) => Some(*c),
                    Kid::Text(_) => None,
                })
                .collect()
        })
    }

    /// Whether the element has any child element or non-blank text.
    pub fn has_content(&self, i: usize) -> bool {
        self.elems.get(i).is_some_and(|e| {
            e.kids.iter().any(|k| match k {
                Kid::Elem(_) => true,
                Kid::Text(t) => !t.trim().is_empty(),
            })
        })
    }

    /// Ancestors from the parent upwards, excluding the synthetic document node.
    pub fn ancestors(&self, i: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut cur = self.parent(i);
        while let Some(p) = cur {
            if p == 0 || out.len() > MAX_DEPTH {
                break;
            }
            out.push(p);
            cur = self.parent(p);
        }
        out
    }

    /// All descendant elements in document order. Iterative, bounded by the arena.
    pub fn descendants(&self, i: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut stack: Vec<usize> = self.child_elems(i).into_iter().rev().collect();
        while let Some(c) = stack.pop() {
            out.push(c);
            stack.extend(self.child_elems(c).into_iter().rev());
        }
        out
    }

    /// The first token of the explicit `role` attribute, lowercase.
    pub fn role(&self, i: usize) -> Option<String> {
        self.attr(i, "role")?
            .split_whitespace()
            .next()
            .map(str::to_ascii_lowercase)
    }

    /// The element's tag with its id or name, for messages.
    pub fn describe(&self, i: usize) -> String {
        let tag = self.tag(i);
        if let Some(id) = self.attr(i, "id").filter(|s| !s.is_empty()) {
            return format!("{tag}#{id}");
        }
        if matches!(tag, "input" | "select" | "textarea") {
            if let Some(name) = self.attr(i, "name").filter(|s| !s.is_empty()) {
                return format!("{tag}[name={name}]");
            }
        }
        tag.to_string()
    }

    /// Whether the element is out of the accessibility tree: `hidden` (other than
    /// `until-found`), `aria-hidden="true"`, or inline `display:none`, on itself or an ancestor.
    pub fn is_hidden(&self, i: usize) -> bool {
        if self.self_hidden(i) {
            return true;
        }
        self.ancestors(i).into_iter().any(|a| self.self_hidden(a))
    }

    /// Whether the element or an ancestor is hidden by `hidden`, inline `display:none` or
    /// `template`, ignoring `aria-hidden`.
    pub fn is_display_hidden(&self, i: usize) -> bool {
        std::iter::once(i)
            .chain(self.ancestors(i))
            .any(|e| self.display_hidden_self(e))
    }

    fn display_hidden_self(&self, i: usize) -> bool {
        if self.tag(i) == "template" {
            return true;
        }
        if self
            .attr(i, "hidden")
            .is_some_and(|h| !h.eq_ignore_ascii_case("until-found"))
        {
            return true;
        }
        self.attr(i, "style").is_some_and(|s| {
            s.chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
                .to_ascii_lowercase()
                .contains("display:none")
        })
    }

    fn self_hidden(&self, i: usize) -> bool {
        self.display_hidden_self(i)
            || self
                .attr(i, "aria-hidden")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
    }

    /// Text of the element's subtree, skipping script, style, noscript and hidden subtrees.
    /// Whitespace is collapsed and the result trimmed.
    pub fn text(&self, i: usize) -> String {
        let mut out = String::new();
        let mut stack: Vec<&Kid> = Vec::new();
        if let Some(e) = self.elems.get(i) {
            stack.extend(e.kids.iter().rev());
        }
        while let Some(kid) = stack.pop() {
            match kid {
                Kid::Text(t) => {
                    out.push_str(t);
                    out.push(' ');
                }
                Kid::Elem(c) => {
                    let Some(e) = self.elems.get(*c) else {
                        continue;
                    };
                    if SKIP_TEXT.contains(&e.tag.as_str()) || self.self_hidden(*c) {
                        continue;
                    }
                    stack.extend(e.kids.iter().rev());
                }
            }
        }
        collapse(&out)
    }

    /// Text of a `<title>` child or of the element itself when it is a `title`.
    pub fn child_text(&self, i: usize, tag: &str) -> String {
        self.child_elems(i)
            .into_iter()
            .find(|&c| self.tag(c) == tag)
            .map_or_else(String::new, |c| self.text(c))
    }

    /// Text of the labels that name a form control: `label[for=id]` elements, or the wrapping
    /// label. Returns the labels' text joined, empty when there is none.
    pub fn label_text(&self, i: usize) -> String {
        let mut parts = Vec::new();
        for l in self.label_elements(i) {
            let t = self.text(l);
            if !t.is_empty() {
                parts.push(t);
            }
        }
        parts.join(" ")
    }

    /// Every `label` element that labels the control, each once.
    pub fn label_elements(&self, i: usize) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        if let Some(id) = self.attr(i, "id").filter(|s| !s.is_empty()) {
            if let Some(ls) = self.label_for.get(id) {
                out.extend(ls.iter().copied());
            }
        }
        let wrap = self
            .ancestors(i)
            .into_iter()
            .find(|&a| self.tag(a) == "label" && !self.has(a, "for"));
        if let Some(w) = wrap {
            if !out.contains(&w) {
                out.push(w);
            }
        }
        out
    }

    /// Text of the elements named by an `aria-labelledby` list. Empty when none has text.
    pub fn labelledby_text(&self, i: usize) -> String {
        let Some(refs) = self.attr(i, "aria-labelledby") else {
            return String::new();
        };
        let mut parts = Vec::new();
        for id in refs.split_whitespace() {
            if let Some(targets) = self.ids.get(id) {
                for &t in targets {
                    let s = self.text(t);
                    if !s.is_empty() {
                        parts.push(s);
                    }
                }
            }
        }
        parts.join(" ")
    }

    /// The accessible name from the usual sources, first non-empty wins: `aria-labelledby`,
    /// `aria-label`, the label elements, `title` (when `with_title`), then subtree content.
    pub fn name_of(&self, i: usize, with_title: bool) -> String {
        for s in [
            self.labelledby_text(i),
            self.attr_text(i, "aria-label").unwrap_or_default(),
        ] {
            if !s.is_empty() {
                return s;
            }
        }
        let labels = self.label_text(i);
        if !labels.is_empty() {
            return labels;
        }
        if with_title {
            if let Some(t) = self.attr_text(i, "title") {
                return t;
            }
        }
        self.content_name(i)
    }

    /// Name from subtree content: text, a nested non-empty img alt, an svg title, or a nested
    /// element with aria-label.
    pub fn content_name(&self, i: usize) -> String {
        let t = self.text(i);
        if !t.is_empty() {
            return t;
        }
        for d in self.descendants(i) {
            if self.self_hidden(d) {
                continue;
            }
            let candidate = match self.tag(d) {
                "img" => self.attr_text(d, "alt"),
                "svg" => {
                    let title = self.child_text(d, "title");
                    (!title.is_empty()).then_some(title)
                }
                _ => None,
            }
            .or_else(|| self.attr_text(d, "aria-label"));
            if let Some(c) = candidate {
                return c;
            }
        }
        String::new()
    }

    /// Whether the element is a native or explicit focus target (for focus-order checks).
    pub fn focusable(&self, i: usize) -> bool {
        let disabled = self.has(i, "disabled");
        let native = match self.tag(i) {
            "a" | "area" => self.has(i, "href"),
            "button" | "select" | "textarea" => !disabled,
            "input" => {
                !disabled
                    && !self
                        .attr(i, "type")
                        .is_some_and(|t| t.eq_ignore_ascii_case("hidden"))
            }
            "iframe" => true,
            _ => false,
        };
        native || self.attr(i, "tabindex").is_some_and(|v| v.trim() != "-1")
    }
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn read_name(b: &[u8], pos: usize) -> (String, usize) {
    let mut j = pos;
    while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'/' && b[j] != b'>' {
        j += 1;
    }
    let name = String::from_utf8_lossy(&b[pos.min(j)..j]).to_ascii_lowercase();
    (name, j)
}

fn find(b: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from >= b.len() {
        return None;
    }
    b[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|p| p + from)
}

fn find_ci(b: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from >= b.len() {
        return None;
    }
    b[from..]
        .windows(needle.len())
        .position(|w| w.eq_ignore_ascii_case(needle))
        .map(|p| p + from)
}

/// Parse one start tag whose name begins at `pos` (just after `<`). `None` when the tag is
/// never closed.
fn parse_start_tag(src: &str, pos: usize) -> Option<StartTag> {
    let b = src.as_bytes();
    let n = b.len();
    let (name, mut j) = read_name(b, pos);
    let mut attrs: Vec<(String, String)> = Vec::new();
    let mut self_closing = false;
    loop {
        while j < n && b[j].is_ascii_whitespace() {
            j += 1;
        }
        if j >= n {
            return None;
        }
        if b[j] == b'>' {
            return Some(StartTag {
                name,
                attrs,
                end: j + 1,
                self_closing,
            });
        }
        if b[j] == b'/' {
            self_closing = true;
            j += 1;
            continue;
        }
        self_closing = false;
        let ns = j;
        while j < n && !b[j].is_ascii_whitespace() && b[j] != b'=' && b[j] != b'>' && b[j] != b'/' {
            j += 1;
        }
        if j == ns {
            // A stray '=' with no name in front of it.
            j += 1;
            continue;
        }
        let aname = String::from_utf8_lossy(&b[ns..j]).to_ascii_lowercase();
        let mut k = j;
        while k < n && b[k].is_ascii_whitespace() {
            k += 1;
        }
        let mut value = String::new();
        if k < n && b[k] == b'=' {
            k += 1;
            while k < n && b[k].is_ascii_whitespace() {
                k += 1;
            }
            if k < n && (b[k] == b'"' || b[k] == b'\'') {
                let q = b[k];
                let vs = k + 1;
                let mut e = vs;
                while e < n && b[e] != q {
                    e += 1;
                }
                if e >= n {
                    return None;
                }
                value = decode_entities(src.get(vs..e).unwrap_or(""));
                j = e + 1;
            } else {
                let vs = k;
                let mut e = k;
                while e < n && !b[e].is_ascii_whitespace() && b[e] != b'>' {
                    e += 1;
                }
                value = decode_entities(src.get(vs..e).unwrap_or(""));
                j = e;
            }
        }
        if !attrs.iter().any(|(key, _)| *key == aname) {
            attrs.push((aname, value));
        }
    }
}

/// Decode the named and numeric character references the rules care about. Unknown
/// references are left as written.
pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        if let Some(ch) = after
            .find(';')
            .filter(|&e| e <= 10)
            .and_then(|e| decode_one(&after[..e]).map(|c| (c, e)))
        {
            out.push(ch.0);
            rest = &after[ch.1 + 1..];
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn decode_one(e: &str) -> Option<char> {
    match e {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{a0}'),
        _ => {
            let num = e.strip_prefix('#')?;
            let v = match num.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => num.parse::<u32>().ok()?,
            };
            char::from_u32(v)
        }
    }
}
