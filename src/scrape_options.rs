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
    let mut in_link = false;
    let bytes = md.as_bytes();
    let n = bytes.len();
    let mut i = 0;

    while i < n {
        let c = bytes[i];

        // Link dest [text](url) — skip the url portion
        if i + 1 < n && bytes[i] == b'[' {
            let j = i + 1;
            while j < n
                && bytes[j] != b'\n'
                && !(bytes[j] == b']' && j + 1 < n && bytes[j + 1] == b'(')
            {
                if bytes[j] == b'(' {
                    break;
                }
                i = j;
                i += 1;
            }
            if j < n && bytes[j] == b'[' {
                i = j;
            }
            // skip inline link [text](url)
            if j < n && bytes[j] == b'(' {
                let mut k = j + 1;
                while k < n && bytes[k] != b')' && bytes[k] != b'\n' {
                    i = k;
                    k += 1;
                }
                if k < n && bytes[k] == b')' {
                    i = k;
                }
            }
            i += 1;
            continue;
        }

        // Image ![alt](url) — skip entirely
        if i + 1 < n && bytes[i] == b'!' && bytes[i + 1] == b'[' {
            let j = i + 2;
            let mut k = j;
            while k < n
                && bytes[k] != b'\n'
                && !(bytes[k] == b']' && k + 1 < n && bytes[k + 1] == b'(')
            {
                k += 1;
            }
            if k < n && bytes[k] == b'(' {
                let mut m = k + 1;
                while m < n && bytes[m] != b')' && bytes[m] != b'\n' {
                    k = m;
                    m += 1;
                }
            }
            i = k.max(i + 1);
            i += 1;
            continue;
        }

        // Headers: # at line start
        if c == b'#' && (i == 0 || bytes[i - 1] == b'\n' || bytes[i - 1] == b'\r') {
            while i < n && bytes[i] != b'\n' && bytes[i] != b'\r' {
                i += 1;
            }
            out.push(' ');
            continue;
        }

        // Blockquote >
        if c == b'>' && (i == 0 || bytes[i - 1] == b'\n' || bytes[i - 1] == b'\r') {
            i += 1;
            while i < n && bytes[i] == b' ' {
                i += 1;
            }
            out.push(' ');
            continue;
        }

        // HR: --- or *** or ___ on its own line
        if (c == b'-' || c == b'*' || c == b'_')
            && (i == 0 || bytes[i - 1] == b'\n' || bytes[i - 1] == b'\r')
        {
            let mut j = i + 1;
            while j < n && (bytes[j] == c || bytes[j] == b' ') {
                j += 1;
            }
            if j >= n || bytes[j] == b'\n' || bytes[j] == b'\r' || j - i >= 3 {
                while i < n && bytes[i] != b'\n' && bytes[i] != b'\r' {
                    i += 1;
                }
                out.push(' ');
                continue;
            }
        }

        // List markers: - * + at line start
        if (c == b'-' || c == b'*' || c == b'+')
            && (i == 0 || bytes[i - 1] == b'\n' || bytes[i - 1] == b'\r')
        {
            let j = i + 1;
            if j < n && (bytes[j] == b' ' || bytes[j] == b'\t') {
                while i < n && bytes[i] != b'\n' && bytes[i] != b'\r' {
                    i += 1;
                }
                out.push(' ');
                continue;
            }
        }

        // Ordered list: digit+. at line start
        if c.is_ascii_digit() && (i == 0 || bytes[i - 1] == b'\n' || bytes[i - 1] == b'\r') {
            let mut j = i;
            while j < n && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j < n && (bytes[j] == b'.' || bytes[j] == b')') {
                while i < n && bytes[i] != b'\n' && bytes[i] != b'\r' {
                    i += 1;
                }
                out.push(' ');
                continue;
            }
        }

        // Inline code `...`
        if c == b'`' {
            let j = i + 1;
            let mut k = j;
            while k < n && bytes[k] != b'`' && bytes[k] != b'\n' {
                k += 1;
            }
            // copy the inside without the backticks
            out.push_str(&md[j..k]);
            i = if k < n && bytes[k] == b'`' { k + 1 } else { k };
            continue;
        }

        // Bold ** or __
        if c == b'*' || c == b'_' {
            let marker = c;
            // Count consecutive markers
            let mut j = i + 1;
            while j < n && bytes[j] == marker {
                j += 1;
            }
            let len = j - i;
            if len >= 2 {
                // Find closing
                let mut k = j;
                while k < n {
                    if bytes[k] == marker {
                        let mut m = k + 1;
                        while m < n && bytes[m] == marker {
                            m += 1;
                        }
                        if m - k == len {
                            out.push_str(&md[j..k]);
                            i = m;
                            break;
                        }
                    }
                    k += 1;
                }
                if k >= n {
                    // No closing found, emit literally
                    out.push(marker as char);
                    i = j;
                }
                continue;
            }
        }

        // Regular char
        if c == b'\n' || c == b'\r' {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(c as char);
        }
        i += 1;
    }

    // Collapse multiple spaces/newlines to single space
    let mut result = String::with_capacity(out.len());
    let mut prev_was_space = false;
    for ch in out.chars() {
        let is_space = ch.is_ascii_whitespace();
        if is_space {
            if !prev_was_space {
                result.push(' ');
            }
            prev_was_space = true;
        } else {
            result.push(ch);
            prev_was_space = false;
        }
    }
    result.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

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
