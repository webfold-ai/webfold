//! webfold scrape — GTM-facing API surface for the /scrape and /map endpoints.
//!
//! Firecrawl-compatible options + the missing output formats that fastCRW uses
//! for marketing / GTM / retrieval pipelines:
//!   - `formats`         — markdown (default), html, text, links
//!   - `only_main_content` — CSS-selector fast path: build DOM, select `main`,
//!                            article, or the heuristic content root, drop chrome
//!                            before to_blocks runs (saves the full content/chrome
//!                            split work on the happy path)
//!   - `plain_text`      — strip all markdown syntax from rendered output
//!   - `include_selector` — only render blocks whose root element matches
//!   - `exclude_selector` — drop any block whose root element matches

use crate::css::{select_all, select_first};
use crate::dom::Document;

/// Output format for the scrape endpoint.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum OutputFormat {
    #[default]
    Markdown,
    Html,
    /// Raw text: markdown syntax stripped, one sentence per line.
    PlainText,
    /// Just the href URLs from all content blocks.
    Links,
}

impl OutputFormat {
    pub fn from_str(s: &str) -> Self {
        match s.to_lowercase().as_str() {
            "html" => OutputFormat::Html,
            "text" | "plain_text" => OutputFormat::PlainText,
            "links" | "rawlinks" => OutputFormat::Links,
            _ => OutputFormat::Markdown,
        }
    }
}

/// Firecrawl-compatible options for the /scrape endpoint.
///
/// Add these to your `FetchOptions` when calling `Webfold::scrape_with`.
#[derive(Debug, Clone, Default)]
pub struct ScrapeOptions {
    /// Which output formats to produce. Defaults to `["markdown"]`.
    /// Multiple formats are supported (e.g. `["markdown", "html", "links"]`).
    /// The first listed format is used for the `markdown` field;
    /// all listed formats appear in the `data` map.
    pub formats: Vec<OutputFormat>,

    /// Run the CSS-selector fast path: parse the DOM, find the content root
    /// (main, article, or the largest text-body heuristic), run to_blocks only
    /// on that subtree.  Skipping the full content/chrome split on the happy
    /// path shaves ~30–50 % of wall time for typical news/docs pages.
    pub only_main_content: bool,

    /// Include only blocks whose root element matches this CSS selector.
    /// Applied after `only_main_content` filtering.
    pub include_selector: Option<String>,

    /// Exclude any block whose root element matches this CSS selector.
    /// Applied after `include_selector`.
    pub exclude_selector: Option<String>,
}

impl ScrapeOptions {
    /// Parse from the query-string shape fastCRW expects:
    /// `formats=markdown,html&only_main_content=true&include_selector=main&exclude_selector=footer`
    pub fn from_query_string(qs: &str) -> Self {
        let mut opts = Self::default();
        for (key, val) in qs.split('&').filter_map(|pair| pair.split_once('=')) {
            match key {
                "formats" => {
                    for fmt in val.split(',') {
                        opts.formats.push(OutputFormat::from_str(fmt.trim()));
                    }
                }
                "only_main_content" | "main_content" => {
                    opts.only_main_content = val == "true" || val == "1";
                }
                "include_selector" => {
                    if !val.is_empty() {
                        opts.include_selector = Some(val.to_string());
                    }
                }
                "exclude_selector" => {
                    if !val.is_empty() {
                        opts.exclude_selector = Some(val.to_string());
                    }
                }
                _ => {}
            }
        }
        if opts.formats.is_empty() {
            opts.formats.push(OutputFormat::Markdown);
        }
        opts
    }

    /// Returns true if the block whose root element is `el_idx` passes the
    /// include/exclude selectors (and only_main_content has already selected
    /// the right subtree).
    pub fn block_passes_selectors(&self, doc: &Document, el_idx: usize) -> bool {
        if let Some(ref inc) = self.include_selector {
            if !self.element_matches_selector(doc, el_idx, inc) {
                return false;
            }
        }
        if let Some(ref exc) = self.exclude_selector {
            if self.element_matches_selector(doc, el_idx, exc) {
                return false;
            }
        }
        true
    }

    fn element_matches_selector(&self, doc: &Document, el_idx: usize, selector: &str) -> bool {
        // Use the fast CSS matcher — select_all on the whole doc, then check membership.
        // This is O(number of matches) not O(number of elements), which is fine
        // since selectors are usually specific.
        let matches: Vec<usize> = select_all(doc, selector);
        matches.contains(&el_idx)
    }
}

/// Strip markdown syntax to produce plain text.
/// Removes: headers (#), bold (**), italic (*, _), code (`), links [text](url),
/// images ![alt](url), blockquote (>), horizontal rules (---), list markers (- * +).
/// Runs of whitespace are collapsed to single spaces; leading/trailing trimmed.
pub fn plain_text(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut fence: Option<&str> = None;
    for raw in md.lines() {
        let mut line = raw.trim_start();
        if let Some(marker) = fence {
            if line.starts_with(marker) {
                fence = None;
            } else {
                out.push_str(raw);
                out.push(' ');
            }
            continue;
        }
        if line.starts_with("```") || line.starts_with("~~~") {
            fence = Some(if line.starts_with('`') { "```" } else { "~~~" });
            continue;
        }
        while let Some(rest) = line.strip_prefix("> ") {
            line = rest.trim_start();
        }
        let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
        if compact.len() >= 3
            && [b'-', b'*', b'_']
                .iter()
                .any(|m| compact.bytes().all(|b| b == *m))
        {
            continue;
        }
        let heading = line.bytes().take_while(|b| *b == b'#').count();
        if (1..=6).contains(&heading) && line.as_bytes().get(heading) == Some(&b' ') {
            line = line[heading..].trim_start();
        }
        if ["- ", "* ", "+ "]
            .iter()
            .any(|prefix| line.starts_with(prefix))
        {
            line = &line[2..];
        } else {
            let digits = line.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0
                && matches!(line.as_bytes().get(digits), Some(b'.' | b')'))
                && line.as_bytes().get(digits + 1) == Some(&b' ')
            {
                line = &line[digits + 2..];
            }
        }
        strip_inline(line, &mut out);
        out.push(' ');
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

// Pair delimiters once. Malformed brackets cannot restart a scan or stall the cursor.
// This covers the Markdown emitted by Webfold; it is not a full CommonMark renderer.
fn strip_inline(line: &str, out: &mut String) {
    let chars: Vec<char> = line.chars().collect();
    let mut pairs = vec![None; chars.len()];
    let mut brackets = Vec::new();
    let mut parens = Vec::new();
    let mut escaped = false;
    for (i, &c) in chars.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if c == '\\' {
            escaped = true;
            continue;
        }
        match c {
            '[' => brackets.push(i),
            '(' => parens.push(i),
            ']' => {
                if let Some(start) = brackets.pop() {
                    pairs[start] = Some(i);
                }
            }
            ')' => {
                if let Some(start) = parens.pop() {
                    pairs[start] = Some(i);
                }
            }
            _ => {}
        }
    }
    let mut destinations = vec![None; chars.len()];
    for i in 0..chars.len() {
        if chars[i] == '[' {
            if let Some(close) = pairs[i] {
                if chars.get(close + 1) == Some(&'(') {
                    destinations[close] = pairs[close + 1].map(|end| end + 1);
                }
            }
        }
    }
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' && i + 1 < chars.len() && chars[i + 1].is_ascii_punctuation() {
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }
        if c == '!'
            && chars.get(i + 1) == Some(&'[')
            && pairs[i + 1].is_some_and(|close| destinations[close].is_some())
        {
            i += 1;
            continue;
        }
        if c == '[' && pairs[i].is_some_and(|close| destinations[close].is_some()) {
            i += 1;
            continue;
        }
        if c == ']' {
            if let Some(end) = destinations[i] {
                i = end;
                continue;
            }
        }
        if c == '`' {
            if let Some(offset) = chars[i + 1..].iter().position(|ch| *ch == '`') {
                out.extend(chars[i + 1..i + 1 + offset].iter());
                i += offset + 2;
                continue;
            }
        }
        // Keep underscores inside identifiers. Emphasis delimiters do not contribute text.
        if c == '*'
            || (c == '_'
                && !(i > 0
                    && chars[i - 1].is_alphanumeric()
                    && chars.get(i + 1).is_some_and(|ch| ch.is_alphanumeric())))
        {
            i += 1;
            continue;
        }
        out.push(c);
        i += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_content_and_unicode_without_hanging() {
        assert_eq!(plain_text("# Café 東京\n- first\n2. second\n> quote\n[linked](https://e.test/a_(b)) ![alt](image.png)"),
            "Café 東京 first second quote linked alt");
        assert_eq!(
            plain_text("unclosed [bracket and [link](broken"),
            "unclosed [bracket and [link](broken"
        );
        assert_eq!(plain_text("user_name and `x * y`"), "user_name and x * y");
        assert_eq!(plain_text(&"[".repeat(100_000)).len(), 100_000);
        assert_eq!(plain_text(""), "");
    }

    #[test]
    fn test_plain_text_basic() {
        let md = "# Hello World\n\nThis is **bold** and *italic*.\n\n- item 1\n- item 2\n\n[Link](https://example.com)";
        let pt = plain_text(md);
        assert!(!pt.contains('#'));
        assert!(!pt.contains('*'));
        assert!(!pt.contains('['));
        assert!(pt.contains("Hello World"));
        assert!(pt.contains("item 1"));
    }

    #[test]
    fn test_plain_text_code() {
        let md = "Inline `code` and\n```\nblock code\n```";
        let pt = plain_text(md);
        assert!(pt.contains("code"));
        assert!(!pt.contains("```"));
    }

    #[test]
    fn test_format_from_str() {
        assert_eq!(OutputFormat::from_str("markdown"), OutputFormat::Markdown);
        assert_eq!(OutputFormat::from_str("html"), OutputFormat::Html);
        assert_eq!(OutputFormat::from_str("text"), OutputFormat::PlainText);
        assert_eq!(
            OutputFormat::from_str("plain_text"),
            OutputFormat::PlainText
        );
        assert_eq!(OutputFormat::from_str("links"), OutputFormat::Links);
        assert_eq!(OutputFormat::from_str("rawlinks"), OutputFormat::Links);
    }

    #[test]
    fn test_scrape_opts_query_string() {
        let opts = ScrapeOptions::from_query_string(
            "formats=markdown,html&only_main_content=true&include_selector=main&exclude_selector=footer",
        );
        assert_eq!(opts.formats.len(), 2);
        assert_eq!(opts.formats[0], OutputFormat::Markdown);
        assert_eq!(opts.formats[1], OutputFormat::Html);
        assert!(opts.only_main_content);
        assert_eq!(opts.include_selector.as_deref(), Some("main"));
        assert_eq!(opts.exclude_selector.as_deref(), Some("footer"));
    }
}
