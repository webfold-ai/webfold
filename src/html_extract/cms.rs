//! A bounded, declarative CMS-page subset; no JavaScript is evaluated.
use serde_json::Value;

const MAX_DEPTH: usize = 32;
const MAX_NODES: usize = 10_000;
const MAX_HTML: usize = 8 * 1024 * 1024;

pub(super) fn page_html(script: &str) -> Option<String> {
    if script.len() > 4 * 1024 * 1024 || !script.contains("window.CMS_PAGE") {
        return None;
    }
    let bytes = script.as_bytes();
    let (mut i, mut depth, mut statement_start) = (0, 0usize, true);
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if bytes.get(i..i + 2) == Some(b"//") {
            i += 2;
            while i < bytes.len() && !matches!(bytes[i], b'\r' | b'\n') {
                i += 1;
            }
            continue;
        }
        if bytes.get(i..i + 2) == Some(b"/*") {
            i += 2;
            while i < bytes.len() && bytes.get(i..i + 2) != Some(b"*/") {
                i += 1;
            }
            if i == bytes.len() {
                return None;
            }
            i += 2;
            continue;
        }
        // Legacy HTML-like comments are outside this literal subset. Refuse
        // both unquoted markers before a declaration, including a closer
        // away from a line boundary, rather than interpreting JavaScript.
        if bytes.get(i..i + 4) == Some(b"<!--") {
            return None;
        }
        if bytes.get(i..i + 3) == Some(b"-->") {
            return None;
        }
        if statement_start && depth == 0 && script[i..].starts_with("window.CMS_PAGE") {
            let rest = script[i + "window.CMS_PAGE".len()..].trim_start();
            let rest = rest.strip_prefix('=')?.trim_start();
            if !rest.starts_with('{') {
                return None;
            }
            let mut values = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
            let value = values.next()?.ok()?;
            let tail = rest[values.byte_offset()..].trim_start();
            if !tail.is_empty() && !tail.starts_with(';') {
                return None;
            }
            if value.get("version")?.as_u64()? != 1
                || value.get("status")?.as_str()? != "active"
                || !value.get("is_published")?.as_bool()?
                || !matches!(value.get("page_type")?.as_str()?, "post" | "page")
            {
                return None;
            }
            let content = value.get("content")?;
            if content.get("version")?.as_u64()? != 1 {
                return None;
            }
            let mut output = Output {
                html: String::new(),
                nodes: 0,
            };
            for node in content.get("nodes")?.as_array()? {
                output.node(node, 0)?;
            }
            return Some(output.html);
        }
        match bytes[i] {
            // Interpolated/nested templates are outside this literal subset.
            b'`' => return None,
            b'\'' | b'"' => {
                let quote = bytes[i];
                i += 1;
                loop {
                    let byte = *bytes.get(i)?;
                    i += 1;
                    if byte == b'\\' {
                        i += 1;
                    } else if byte == quote {
                        break;
                    }
                }
                statement_start = false;
            }
            // Slash expressions are outside this conservative literal domain.
            b'/' => return None,
            b'{' | b'[' | b'(' => {
                depth += 1;
                i += 1;
                statement_start = false;
            }
            b'}' | b']' | b')' => {
                depth = depth.checked_sub(1)?;
                i += 1;
                statement_start = false;
            }
            b';' => {
                statement_start = depth == 0;
                i += 1;
            }
            _ => {
                statement_start = false;
                i += 1;
            }
        }
    }
    None
}

struct Output {
    html: String,
    nodes: usize,
}

impl Output {
    fn push(&mut self, text: &str) -> Option<()> {
        if self.html.len().checked_add(text.len())? > MAX_HTML {
            return None;
        }
        self.html.push_str(text);
        Some(())
    }

    fn escaped(&mut self, text: &str) -> Option<()> {
        for ch in text.chars() {
            match ch {
                '&' => self.push("&amp;")?,
                '<' => self.push("&lt;")?,
                '>' => self.push("&gt;")?,
                '"' => self.push("&quot;")?,
                _ => self.push(ch.encode_utf8(&mut [0; 4]))?,
            }
        }
        Some(())
    }

    fn attr(&mut self, name: &str, value: &str) -> Option<()> {
        self.push(" ")?;
        self.push(name)?;
        self.push("=\"")?;
        self.escaped(value)?;
        self.push("\"")
    }

    fn node(&mut self, value: &Value, depth: usize) -> Option<()> {
        self.nodes = self.nodes.checked_add(1)?;
        if depth > MAX_DEPTH || self.nodes > MAX_NODES {
            return None;
        }
        if let Some(text) = value.as_str() {
            return self.escaped(text);
        }
        let map = value.as_object()?;
        let kind = map.get("type")?.as_str()?;
        let tag = match kind {
            "Image" => "img",
            "Link" => "a",
            "div" | "span" | "article" | "section" | "main" | "header" | "footer" | "nav"
            | "aside" | "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "a" | "img" | "strong"
            | "em" | "b" | "i" | "ul" | "ol" | "li" | "pre" | "code" | "blockquote" | "br"
            | "hr" | "figure" | "figcaption" | "table" | "thead" | "tbody" | "tr" | "td" | "th" => {
                kind
            }
            _ => return None,
        };
        self.push("<")?;
        self.push(tag)?;
        if let Some(props) = map.get("props") {
            let props = props.as_object()?;
            for (name, value) in props {
                match name.as_str() {
                    "className" => self.attr("class", value.as_str()?)?,
                    "id" | "href" | "src" | "alt" | "aria-hidden" => {
                        self.attr(name, value.as_str()?)?
                    }
                    "hidden" => {
                        if value.as_bool()? {
                            self.push(" hidden")?;
                        }
                    }
                    // Visibility-bearing properties need a dedicated mapping.
                    "style" | "dangerouslySetInnerHTML" => return None,
                    _ => {}
                }
            }
            if kind == "Link" && !map.contains_key("children") {
                self.push(">")?;
                self.escaped(props.get("label")?.as_str()?)?;
                return self.push("</a>");
            }
        }
        self.push(">")?;
        if matches!(tag, "img" | "br" | "hr") {
            if map
                .get("children")
                .is_some_and(|v| !v.as_array().is_some_and(Vec::is_empty))
            {
                return None;
            }
            return Some(());
        }
        if let Some(children) = map.get("children") {
            for child in children.as_array()? {
                self.node(child, depth + 1)?;
            }
        }
        self.push("</")?;
        self.push(tag)?;
        self.push(">")
    }
}
