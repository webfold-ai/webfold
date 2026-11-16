// Ported from Ptyktos/memoryfold `src/doctree.rs` (rev bec19e1, MIT OR Apache-2.0), itself adopted from
// github.com/VectifyAI/PageIndex (MIT). Changes: `PageIndexImportError` and `from_pageindex_json` are
// dropped (they need memoryfold's `json_compat`), `crate::tokenize` is a local copy, and the tests
// that exercised the import are not carried over.
//! `doctree` — a PageIndex-shaped document tree: hierarchical sections with page and
//! byte references, a vectorless BM25 index, and a top-down beam walk for retrieval.
//!
//! Adopted from `github.com/VectifyAI/PageIndex` (MIT, 2026-08) but **vectorless and
//! LLM-free**: PageIndex OSS asks an LLM to propose a section tree and answers queries by
//! walking it; this module derives the tree deterministically from heading structure and
//! scores the walk with BM25 over apeiron `Table`s. No network, no model, no vector store
//! — the whole path is `apeiron::map::hashtrinity::Table` + closed-form extractive summaries from
//! [`pyramid`].
//!
//! ## Input contract
//!
//! A markdown-ish string with optional page markers of the exact form `<!-- page N -->` (N is
//! 1-based — the form `superdocuments`' `graph.to_markdown` and its OCR path emit). A document
//! without markers is treated as a single page.
//!
//! Heading detection is **pluggable** ([`HeadingDetector`]) because native PDF text has no `#`
//! markup:
//!
//! - [`MarkdownAtx`] — `#`..`######` lines.
//! - [`NumberedOutline`] — `1. Title`, `1.2 Title`, `Chapter N`, `Section N`, `Article N`,
//!   and short ALL-CAPS lines. Depth from the dotted-component count.
//! - [`TitleCaseOutline`] — short title-case lines with no sentence punctuation (what most
//!   real PDF text layers look like once the numbering is stripped).
//!
//! ## Output
//!
//! [`DocTree`] holds parent-linked [`DocNode`]s: `{id, parent, children, title, depth, summary,
//! page_range, byte_range, text_range}`. `byte_range` is inclusive-exclusive over the input, so
//! `&input[byte_range.0..byte_range.1]` is exactly the section text. The root is the document;
//! text before the first heading becomes a `Preamble` child.
//!
//! ## Retrieval
//!
//! [`DocTree::search`] walks the tree with a beam, using
//! [`tree_optimize::should_expand`] / [`should_merge`] to decide whether to descend
//! into an internal node or return it whole. Only the frontier is scored, so the number of
//! `TreeHit::visited_nodes` reported by [`DocTree::search_trace`] is sublinear in the node
//! count on wide documents.
//!
//! ## Export
//!
//! [`DocTree::to_pageindex_json`] emits the PageIndex OSS node shape (`structure`, `title`,
//! `node_id`, `start_index`, `end_index`, `summary`, `nodes[]`) through
//! `wirefold::codec::syntax` — never `serde_json`.

pub mod pyramid;
#[cfg(test)]
mod tests;
pub mod tree_optimize;

use wirefold::codec::syntax::{render_surface, Atom, Surface, SyntaxTerm};
use apeiron::map::hashtrinity::Table;
use pyramid::{Pyramid, LEVELS};
use tree_optimize::{
    should_expand, should_merge, Cost, DEFAULT_ROUTING_COST, DEFAULT_TRIGGER_PAGES,
};

use std::fmt::Write as _;

// ── tuning ─────────────────────────────────────────────────────────────────────────────────────

/// Term-frequency weight for a node's title terms. Titles are the strongest retrieval signal
/// in a section tree, and the only one a reader sees without descending.
pub const TITLE_WEIGHT: i64 = 3;
/// Weight for summary terms (the pyramid view). Below the title, above the raw body.
pub const SUMMARY_WEIGHT: i64 = 2;
/// Summary width in terms — pyramid level 8 (the survey level `PyramidStore` also defaults to).
pub const SUMMARY_TERMS: usize = LEVELS[2];
/// BM25 term-frequency saturation.
pub const BM25_K1: f64 = iotadb_bm25::K1;
/// BM25 length normalisation.
pub const BM25_B: f64 = iotadb_bm25::B;
/// Score multiplier applied to a node that has already been expanded, when it is re-queued so
/// that a match in its own (non-child) text can still surface as a hit below its children.
pub const PARENT_SELF_PENALTY: f64 = 0.5;
/// Longest line [`NumberedOutline`] will call a heading. Anything longer is body text.
pub const OUTLINE_MAX_HEADING_CHARS: usize = 120;

// ── headings ──────────────────────────────────────────────────────────────────────────────────

/// One detected heading: the line it sits on, its hierarchy level (1-based), and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    /// Byte offset of the first character of the heading line.
    pub line_start: usize,
    /// Byte offset one past the heading line's trailing newline (exclusive).
    pub line_end: usize,
    /// 0-based line index.
    pub line: usize,
    /// Hierarchy level, 1-based. In Markdown, the number of `#`. In a numbered outline, the
    /// number of dotted components (`1.2.3` → 3).
    pub level: u8,
    /// Heading text with markup and numbering stripped.
    pub title: String,
}

/// Pluggable heading detection. Implementations scan lines and return headings in document
/// order; the builder owns everything else (nesting, page/byte ranges, summaries, index).
pub trait HeadingDetector: Send + Sync {
    /// Detect headings in `text`. Offsets are byte offsets into `text`.
    fn detect(&self, text: &str) -> Vec<Heading>;
    /// Short name for diagnostics / the demo binary.
    fn name(&self) -> &'static str;
}

/// `#`-style ATX headings, the markdown case. Leading whitespace up to 3 spaces is allowed
/// (CommonMark), `#`..`######` sets the level, and the closing `#` run is stripped.
#[derive(Clone, Copy, Debug, Default)]
pub struct MarkdownAtx;

impl HeadingDetector for MarkdownAtx {
    fn detect(&self, text: &str) -> Vec<Heading> {
        let mut out = Vec::new();
        for (idx, (line, start, end)) in LineIter::new(text).enumerate() {
            let trimmed = line.trim_start_matches(' ');
            if trimmed.len() == line.len() && line.starts_with(' ') {
                // 4+ leading spaces is an indented code block, not a heading.
                let indent = line.len() - trimmed.len();
                if indent >= 4 {
                    continue;
                }
            }
            let hashes = trimmed.chars().take_while(|c| *c == '#').count();
            if hashes == 0 || hashes > 6 {
                continue;
            }
            let after = &trimmed[hashes..];
            // ATX requires a space after the run (so `#tag` is not a heading).
            if !after.starts_with(' ') {
                continue;
            }
            let title = after.trim().trim_end_matches('#').trim();
            if title.is_empty() {
                continue;
            }
            out.push(Heading {
                line_start: start,
                line_end: end,
                line: idx,
                level: hashes as u8,
                title: title.to_string(),
            });
        }
        out
    }

    fn name(&self) -> &'static str {
        "markdown-atx"
    }
}

/// Numbered outline for plain PDF text: `1. Title`, `1.2 Title`, `1.2.3 Title`,
/// `Chapter N`, `Section N`, `Article N`, `Part N`, `Appendix N`, and short ALL-CAPS lines.
/// Depth comes from the number of dotted components (capped at 6); the word forms are depth 1.
///
/// Guards that keep it out of body text: a length limit ([`OUTLINE_MAX_HEADING_CHARS`]), no
/// sentence-ending punctuation on the title, and an ALL-CAPS word budget. A line that is
/// merely a number (`1.`) is not a heading.
#[derive(Clone, Copy, Debug, Default)]
pub struct NumberedOutline;

impl HeadingDetector for NumberedOutline {
    fn detect(&self, text: &str) -> Vec<Heading> {
        let mut out = Vec::new();
        for (idx, (line, start, end)) in LineIter::new(text).enumerate() {
            let t = line.trim();
            if t.is_empty() || t.chars().count() > OUTLINE_MAX_HEADING_CHARS {
                continue;
            }
            if let Some(level) = numbered_level(t) {
                out.push(Heading {
                    line_start: start,
                    line_end: end,
                    line: idx,
                    level,
                    title: strip_number(t),
                });
                continue;
            }
            if let Some(level) = word_number_level(t) {
                let title = word_form_title(t);
                out.push(Heading {
                    line_start: start,
                    line_end: end,
                    line: idx,
                    level,
                    title: title.to_string(),
                });
                continue;
            }
            if is_caps_heading(t) {
                out.push(Heading {
                    line_start: start,
                    line_end: end,
                    line: idx,
                    level: 1,
                    title: t.to_string(),
                });
            }
        }
        out
    }

    fn name(&self) -> &'static str {
        "numbered-outline"
    }
}

/// Short title-case lines with no sentence punctuation — the shape most real PDF text layers
/// produce once the numbering has been flattened ("About the voice guidance"). Depth 1.
///
/// Guards: length limit, at least two words, no trailing `.`/`,`/`;`/`:`/`?`, and the line must
/// not be ALL-CAPS (that is [`NumberedOutline`]'s job). Pure page furniture ("- 12 -") is
/// rejected by the word rule.
#[derive(Clone, Copy, Debug, Default)]
pub struct TitleCaseOutline;

impl HeadingDetector for TitleCaseOutline {
    fn detect(&self, text: &str) -> Vec<Heading> {
        let mut out = Vec::new();
        let mut previous = "";
        for (idx, (line, start, end)) in LineIter::new(text).enumerate() {
            let t = line.trim();
            if is_title_case_heading(t, previous.trim().is_empty()) {
                out.push(Heading {
                    line_start: start,
                    line_end: end,
                    line: idx,
                    level: 1,
                    title: t.to_string(),
                });
            }
            previous = line;
        }
        out
    }

    fn name(&self) -> &'static str {
        "title-case-outline"
    }
}

fn is_caps_heading(t: &str) -> bool {
    let alpha: Vec<char> = t.chars().filter(|c| c.is_alphabetic()).collect();
    if alpha.len() < 3 || alpha.len() > 60 {
        return false;
    }
    if !alpha.iter().all(|c| c.is_uppercase()) {
        return false;
    }
    // A heading does not end a sentence.
    if t.ends_with('.') {
        return false;
    }
    t.split_whitespace().count() <= 12 && t.chars().count() <= OUTLINE_MAX_HEADING_CHARS
}

fn is_title_case_heading(t: &str, after_blank_line: bool) -> bool {
    let chars: Vec<char> = t.chars().collect();
    if chars.len() < 4 || chars.len() > OUTLINE_MAX_HEADING_CHARS {
        return false;
    }
    // A heading does not end a sentence. OCR text often drops the final period, so this is a
    // filter, not the whole test.
    if matches!(chars[chars.len() - 1], '.' | ',' | ';' | ':' | '?' | '!') {
        return false;
    }
    let words: Vec<&str> = t.split_whitespace().collect();
    if words.len() < 2 || words.len() > 14 {
        return false;
    }
    let letters: Vec<char> = chars
        .iter()
        .copied()
        .filter(|c| c.is_alphabetic())
        .collect();
    if letters.is_empty() || letters.iter().all(|c| c.is_uppercase()) {
        return false;
    }
    if !words[0]
        .chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(char::is_uppercase)
    {
        return false;
    }
    let capitalised = words
        .iter()
        .filter(|w| {
            w.chars()
                .find(|c| c.is_alphabetic())
                .is_some_and(char::is_uppercase)
        })
        .count();
    // Either the line is mostly Title Case ("Location and Function of Parts"), or it opens a
    // paragraph ("About the voice guidance") — the two shapes real headings take once numbering
    // has been stripped from a PDF text layer.
    capitalised * 2 >= words.len() || after_blank_line
}

/// `1. Title` `1.2 Title` `1.2.3 Title` -> level = dotted-component count (1..=6).
///
/// A bare run of four or more digits with no dot (`2019 was a long year`) is treated as body
/// text, not a section number.
fn numbered_level(t: &str) -> Option<u8> {
    let bytes = t.as_bytes();
    let mut i = 0usize;
    let mut level = 0u8;
    let mut saw_dot = false;
    loop {
        let digit_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let digits = i - digit_start;
        if digits == 0 || level >= 6 {
            return None;
        }
        if !saw_dot && digits > 3 {
            return None;
        }
        level += 1;
        if i < bytes.len() && bytes[i] == b'.' {
            saw_dot = true;
            // A dot must be followed by another component (`1.2`); `1. Title` ends here.
            if bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
                i += 1;
                continue;
            }
            i += 1;
        }
        // The number must be followed by whitespace and then a title.
        if i >= bytes.len() || !bytes[i].is_ascii_whitespace() {
            return None;
        }
        break;
    }
    if t[i..].trim().is_empty() {
        return None;
    }
    Some(level)
}

/// `Chapter 3: Title` / `Section 2.1` / `Article IV` → level 1.
fn word_number_level(t: &str) -> Option<u8> {
    let mut words = t.split_whitespace();
    let first = words.next()?;
    let lower = first.to_lowercase();
    let rest: String = words.collect::<Vec<_>>().join(" ");
    let rest = rest.trim();
    let base = lower.trim_end_matches([':', '.']);
    if !matches!(
        base,
        "chapter" | "section" | "article" | "part" | "appendix"
    ) {
        return None;
    }
    // A title (or at least a number) must follow — a bare "Chapter" is body text.
    let rest = rest.trim_start_matches([':', '.']).trim();
    if rest.is_empty() {
        return None;
    }
    Some(1)
}

/// `CHAPTER 2 METHOD` -> `METHOD`; `Section 3.1 Results` -> `Results`. Drops the section word
/// and the number after it; falls back to the raw remainder when that leaves nothing.
fn word_form_title(t: &str) -> String {
    let rest = t.split_whitespace().skip(1).collect::<Vec<_>>().join(" ");
    let trimmed = rest.trim_start_matches([':', '.', ' ']).trim();
    let without_number = trimmed.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    let candidate = without_number.trim();
    if candidate.is_empty() {
        trimmed.to_string()
    } else {
        candidate.to_string()
    }
}

fn strip_number(t: &str) -> String {
    let mut out = String::new();
    for c in t.chars() {
        if c.is_ascii_digit() || c == '.' {
            continue;
        }
        out.push(c);
    }
    let cleaned = out.trim().trim_start_matches('-').trim();
    cleaned.to_string()
}

// ── line iteration ────────────────────────────────────────────────────────────────────────────

/// Byte-exact line iterator yielding `(line_without_newline, start, end_exclusive_of_newline)`.
struct LineIter<'a> {
    text: &'a str,
    offset: usize,
    done: bool,
}

/// Byte span of one line, newline excluded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LineSpan {
    start: usize,
    end: usize,
}

impl<'a> LineIter<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            offset: 0,
            done: false,
        }
    }
}

impl<'a> Iterator for LineIter<'a> {
    /// `(line_without_newline, start, end_exclusive_of_newline)`
    type Item = (&'a str, usize, usize);

    fn next(&mut self) -> Option<Self::Item> {
        if self.done || self.offset >= self.text.len() {
            self.done = true;
            return None;
        }
        let start = self.offset;
        let (line, consumed) = match self.text[start..].find('\n') {
            Some(nl) => (&self.text[start..start + nl], nl + 1),
            None => (&self.text[start..], self.text.len() - start),
        };
        self.offset = start + consumed;
        Some((line, start, start + line.len()))
    }
}

// ── page markers ──────────────────────────────────────────────────────────────────────────────

/// A `<!-- page N -->` marker at a byte offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageMarker {
    /// Byte offset of the `<!--` token.
    pub offset: usize,
    /// The 1-based page number.
    pub page: usize,
}

/// Find every `<!-- page N -->` marker. Markers are returned in document order and are
/// **not** re-sorted or de-duplicated: out-of-order or repeated markers are the caller's
/// input to be preserved, not silently repaired.
#[must_use]
pub fn page_markers(text: &str) -> Vec<PageMarker> {
    const OPEN: &str = "<!-- page ";
    const CLOSE: &str = " -->";
    let mut out = Vec::new();
    let mut cursor = 0usize;
    while let Some(rel) = text[cursor..].find(OPEN) {
        let start = cursor + rel;
        let after = start + OPEN.len();
        let Some(rel_close) = text[after..].find(CLOSE) else {
            break;
        };
        let digits = &text[after..after + rel_close];
        if let Ok(page) = digits.trim().parse::<usize>() {
            out.push(PageMarker {
                offset: start,
                page,
            });
        }
        cursor = after + rel_close + CLOSE.len();
    }
    out
}

/// Page-index lookup over a document's markers. Content at or after a marker belongs to that
/// marker's page; content before the first marker is page 1.
#[derive(Clone, Debug, Default)]
pub struct PageIndex {
    markers: Vec<PageMarker>,
}

impl PageIndex {
    /// Build the lookup from the markers of `text`.
    #[must_use]
    pub fn build(text: &str) -> Self {
        Self {
            markers: page_markers(text),
        }
    }

    /// The page in effect at byte `offset`.
    #[must_use]
    pub fn page_at(&self, offset: usize) -> usize {
        let mut page = 1;
        for marker in &self.markers {
            if marker.offset <= offset {
                page = marker.page;
            } else {
                break;
            }
        }
        page
    }

    /// Whether the document declared any page markers at all.
    #[must_use]
    pub fn has_markers(&self) -> bool {
        !self.markers.is_empty()
    }

    /// The markers, in document order.
    #[must_use]
    pub fn markers(&self) -> &[PageMarker] {
        &self.markers
    }
}

// ── the tree ──────────────────────────────────────────────────────────────────────────────────

/// Inclusive 1-based page span.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PageRange {
    /// First page.
    pub start: usize,
    /// Last page (inclusive).
    pub end: usize,
}

impl PageRange {
    /// Number of pages spanned (at least 1).
    #[must_use]
    pub fn len(&self) -> usize {
        if self.end < self.start {
            0
        } else {
            self.end - self.start + 1
        }
    }

    /// Whether the range covers no pages.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The span union with `other` (used to roll children up into a parent).
    #[must_use]
    pub fn union(self, other: PageRange) -> PageRange {
        PageRange {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

/// One section of the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocNode {
    /// Dense id, assigned in document order; id 0 is always the root.
    pub id: usize,
    /// Parent id; `None` for the root only.
    pub parent: Option<usize>,
    /// Child ids, in document order.
    pub children: Vec<usize>,
    /// Heading text (or `Document` / `Preamble` for the root and the preamble node).
    pub title: String,
    /// 0 for the root, 1 for a top-level section, and so on.
    pub depth: usize,
    /// Closed-form extractive summary (pyramid view of the section text).
    pub summary: String,
    /// Inclusive 1-based page span, from the `<!-- page N -->` markers.
    pub page_range: PageRange,
    /// Byte span into the source string; slicing `source[start..end]` gives the section text.
    pub byte_range: (usize, usize),
    /// Line span (0-based, inclusive start, exclusive end) covering the section.
    pub text_range: (usize, usize),
    /// Pages in this node's whole subtree (precomputed; the walk's cost argument reads this).
    pub subtree_pages: u64,
}

impl DocNode {
    /// Whether this node has no children.
    #[must_use]
    pub fn is_leaf(&self) -> bool {
        self.children.is_empty()
    }
}

/// A hierarchical document tree plus its BM25 index.
#[derive(Clone, Debug)]
pub struct DocTree {
    nodes: Vec<DocNode>,
    source: String,
    detector: &'static str,
    index: DocIndex,
}

/// BM25 over `title·3 + summary·2 + subtree`, with all counts held in apeiron `Table`s.
#[derive(Clone, Debug, Default)]
pub struct DocIndex {
    /// Weighted per-node term frequencies.
    terms: Vec<Table<String, i64>>,
    /// Document frequency per term (a node counts once if it holds the term at all).
    df: Table<String, i64>,
    /// Per-node body length in terms (BM25 length normalisation runs over the body field
    /// only — the title and summary weights must not penalise a short leaf).
    lengths: Vec<f64>,
    /// Mean body length per node.
    avg_len: f64,
    /// Number of indexed nodes (excluding the root, which is not a retrievable section).
    n_docs: i64,
}

impl DocTree {
    /// Build a tree from `text` using `detector`.
    #[must_use]
    pub fn build<D: HeadingDetector>(text: &str, detector: D) -> Self {
        let headings = detector.detect(text);
        let pages = PageIndex::build(text);
        // A page marker is document furniture, not content: an end page must not be read off a
        // trailing `<!-- page N -->` line that belongs to the *next* page.
        let lines: Vec<LineSpan> = LineIter::new(text)
            .map(|(_, start, end)| LineSpan { start, end })
            .collect();
        let line_count = lines.len();
        let last_content_line = |up_to: usize| -> usize {
            let mut idx = up_to.min(lines.len());
            while idx > 0 {
                idx -= 1;
                let line = lines[idx];
                let t = &text[line.start..line.end];
                if !t.trim().is_empty() && page_markers(t).is_empty() {
                    return idx;
                }
            }
            0
        };
        let end_page = |up_to: usize| -> usize {
            let idx = last_content_line(up_to);
            pages.page_at(lines.get(idx).map_or(0, |l| l.start))
        };
        let first_content_line = |up_to: usize| -> Option<usize> {
            (0..up_to.min(lines.len())).find(|&idx| {
                let t = &text[lines[idx].start..lines[idx].end];
                !t.trim().is_empty() && page_markers(t).is_empty()
            })
        };

        let mut nodes: Vec<DocNode> = Vec::with_capacity(headings.len() + 2);
        // Root is always id 0.
        nodes.push(DocNode {
            id: 0,
            parent: None,
            children: Vec::new(),
            title: "Document".to_string(),
            depth: 0,
            summary: String::new(),
            page_range: PageRange {
                start: pages.page_at(0),
                end: end_page(line_count),
            },
            byte_range: (0, text.len()),
            text_range: (0, line_count),
            subtree_pages: 1,
        });

        // Preamble: text before the first heading that has real content. Leading page markers
        // do not count as content, so a document that opens with `<!-- page 1 -->` has no
        // preamble.
        let first_body = headings.first().map(|h| h.line_start).unwrap_or(text.len());
        let preamble_lines = headings.first().map_or(line_count, |h| h.line);
        // No headings at all means the root already *is* the whole document — no preamble.
        let preamble_start = headings
            .first()
            .and_then(|_| first_content_line(preamble_lines))
            .map(|i| lines[i].start);
        if let Some(preamble_start) = preamble_start {
            let id = nodes.len();
            nodes.push(DocNode {
                id,
                parent: Some(0),
                children: Vec::new(),
                title: "Preamble".to_string(),
                depth: 1,
                summary: String::new(),
                page_range: PageRange {
                    start: pages.page_at(preamble_start),
                    end: end_page(preamble_lines),
                },
                byte_range: (preamble_start, first_body),
                text_range: (0, preamble_lines),
                subtree_pages: 1,
            });
            nodes[0].children.push(id);
        }

        // Sections, in document order. `stack` holds the open ancestor chain as
        // (level, node id) with strictly increasing levels.
        let mut stack: Vec<(u8, usize)> = Vec::new();
        for (i, heading) in headings.iter().enumerate() {
            while let Some(&(open_level, _)) = stack.last() {
                if open_level >= heading.level {
                    stack.pop();
                } else {
                    break;
                }
            }
            let parent = stack.last().map_or(0, |&(_, id)| id);
            let depth = stack.len() + 1;
            // A heading's section ends where the next heading at the same or shallower level
            // begins — i.e. at the first following heading that is not one of its descendants.
            let mut end = text.len();
            let mut end_line = line_count;
            for next in &headings[i + 1..] {
                if next.level <= heading.level {
                    end = next.line_start;
                    end_line = next.line;
                    break;
                }
            }
            let id = nodes.len();
            nodes.push(DocNode {
                id,
                parent: Some(parent),
                children: Vec::new(),
                title: heading.title.clone(),
                depth,
                summary: String::new(),
                page_range: PageRange {
                    start: pages.page_at(heading.line_start),
                    end: end_page(end_line),
                },
                byte_range: (heading.line_start, end),
                text_range: (heading.line, end_line),
                subtree_pages: 1,
            });
            nodes[parent].children.push(id);
            stack.push((heading.level, id));
        }

        let mut tree = Self {
            nodes,
            source: text.to_string(),
            detector: detector.name(),
            index: DocIndex::default(),
        };
        tree.finalise();
        tree
    }

    /// Join per-page text into the marked document form this module indexes.
    ///
    /// `pages[i]` becomes page `i + 1`. This is the exact shape `superdocuments`'
    /// `graph.to_markdown` emits, so a document has one spelling no matter which build
    /// path produced the tree.
    #[must_use]
    pub fn document_from_pages(pages: &[String]) -> String {
        let mut out = String::new();
        for (i, page) in pages.iter().enumerate() {
            out.push_str("<!-- page ");
            out.push_str(&(i + 1).to_string());
            out.push_str(" -->\n");
            out.push_str(page);
            if !page.ends_with('\n') {
                out.push('\n');
            }
        }
        out
    }

    /// Convenience: markdown with `#` headings.
    #[must_use]
    pub fn from_markdown(text: &str) -> Self {
        Self::build(text, MarkdownAtx)
    }

    /// Convenience: plain PDF text with numbering / CAPS / title-case outlines.
    #[must_use]
    pub fn from_pdf_text(text: &str) -> Self {
        Self::build(text, NumberedOutline)
    }

    /// Summaries, subtree page spans, and the BM25 index. Called once by [`DocTree::build`].
    fn finalise(&mut self) {
        // Summaries first — the index reads them.
        let summaries: Vec<String> = self
            .nodes
            .iter()
            .map(|node| {
                // A tree imported from PageIndex carries its own (LLM-written) summary;
                // keep it. Detected trees arrive with an empty summary and get this one.
                if node.depth == 0 || !node.summary.is_empty() {
                    return node.summary.clone();
                }
                let text = self.section_text(node.id);
                let pyramid = Pyramid::build(text);
                let view = pyramid.view(SUMMARY_TERMS);
                if view.is_empty() {
                    text.split_whitespace()
                        .take(8)
                        .collect::<Vec<_>>()
                        .join(" ")
                } else {
                    view
                }
            })
            .collect();

        // Subtree page spans, bottom-up. Ids are in document order so a parent always
        // precedes its children — a reverse sweep accumulates correctly. A node's `span` is
        // the pages it holds *itself* (those before its first child) plus its children's
        // spans: its `page_range` already covers the children's pages, so adding them again
        // would double-count and inflate the cost argument.
        let mut subtree_pages: Vec<u64> = vec![0; self.nodes.len()];
        for id in (0..self.nodes.len()).rev() {
            let node = &self.nodes[id];
            let residual = self.own_residual_pages(id);
            let mut pages = residual;
            for &child in &node.children {
                pages += subtree_pages[child];
            }
            subtree_pages[id] = pages.max(1);
        }

        for id in 0..self.nodes.len() {
            self.nodes[id].subtree_pages = subtree_pages[id];
            self.nodes[id].summary = summaries[id].clone();
        }

        // BM25 term table per node: title·3 + summary·2 + subtree body·1, PLUS the titles
        // and summaries of every descendant.
        //
        // The body term is already a subtree aggregate — a section's byte range covers its
        // children — but a title or a summary is not: those live on the child node alone. So
        // a term that appears ONLY in a deep leaf's summary scored zero on every ancestor,
        // the walk pruned the ancestors as irrelevant, and the leaf was unreachable however
        // well it matched. An internal node must score on its whole subtree's VOCABULARY, not
        // just its own page text. This is the indexing half of that fix; the walk half is
        // that a child scoring above zero is never pruned.
        let mut lead: Vec<Table<String, i64>> = Vec::with_capacity(self.nodes.len());
        let mut body_terms: Vec<Vec<String>> = Vec::with_capacity(self.nodes.len());
        let mut lengths: Vec<f64> = Vec::with_capacity(self.nodes.len());
        for id in 0..self.nodes.len() {
            let node = &self.nodes[id];
            let mut l: Table<String, i64> = Table::with_capacity(32);
            for term in tokenize(&node.title) {
                l.add(term, TITLE_WEIGHT);
            }
            for term in tokenize(&node.summary) {
                l.add(term, SUMMARY_WEIGHT);
            }
            // The body is the node's whole byte range, so an internal node's body terms are
            // the aggregate over its subtree.
            let body = self.section_text(id);
            lengths.push(tokenize(&body).len() as f64);
            body_terms.push(tokenize(&body));
            lead.push(l);
        }
        // Cumulative lead terms per subtree, bottom-up. Ids are in document order, so a
        // parent always precedes its children and a reverse sweep accumulates correctly.
        let mut cumulative: Vec<Table<String, i64>> = lead.clone();
        for id in (0..self.nodes.len()).rev() {
            for child in self.nodes[id].children.clone() {
                let child_terms: Vec<(String, i64)> = cumulative[child]
                    .iter()
                    .map(|(t, c)| (t.to_string(), *c))
                    .collect();
                for (term, count) in child_terms {
                    cumulative[id].add(term, count);
                }
            }
        }
        let mut terms: Vec<Table<String, i64>> = Vec::with_capacity(self.nodes.len());
        let mut df: Table<String, i64> = Table::with_capacity(1024);
        let mut total_len = 0f64;
        let mut n_docs = 0i64;
        for id in 0..self.nodes.len() {
            let mut tf: Table<String, i64> = Table::with_capacity(256);
            // Own + descendants' titles and summaries.
            let own_and_descendant_lead: Vec<(String, i64)> = cumulative[id]
                .iter()
                .map(|(t, c)| (t.to_string(), *c))
                .collect();
            for (term, count) in own_and_descendant_lead {
                tf.add(term, count);
            }
            for term in &body_terms[id] {
                tf.add(term.clone(), 1);
            }
            if self.nodes[id].depth > 0 {
                for (term, _) in tf.iter() {
                    df.add(term.clone(), 1);
                }
                total_len += lengths[id];
                n_docs += 1;
            }
            terms.push(tf);
        }
        let avg_len = if n_docs > 0 {
            total_len / n_docs as f64
        } else {
            1.0
        };
        self.index = DocIndex {
            terms,
            df,
            lengths,
            avg_len,
            n_docs,
        };
    }

    /// Build a tree from an explicit node list — the structural arm of PageIndex, where
    /// the tree is over *our own* structure (repos, crates, document sections) rather than
    /// one document's headings.
    ///
    /// `nodes` must be in pre-order: a parent always gets a lower id than its children,
    /// which is what the bottom-up `subtree_pages` sweep in `finalise` requires. `parent`
    /// and `children` are taken from the caller; `id` is reassigned to the position in
    /// `nodes` so the two can never disagree. Node 0 is the root and must have
    /// `parent: None`.
    ///
    /// Every non-root node must carry a **non-empty** `summary`: `finalise` only computes
    /// an extractive summary for a node that arrives empty, and that computation reads
    /// `section_text`, which is empty for a tree with no `source`. This is the whole point
    /// of the structural arm — the summaries are computed once, deterministically, by
    /// whoever owns the structure (see `landscape_tree`), and the walk reads them.
    ///
    /// `source` may be empty; `section_text` then returns `""` for every node and BM25 runs
    /// on title + summary vocabulary alone, which is exactly the node contract PageIndex
    /// indexes. `page_range` is the node's own span in whatever unit the owner counts in
    /// (lines for `landscape_tree`), and it is what the cost laws read.
    #[must_use]
    pub fn from_structure(source: String, mut nodes: Vec<DocNode>) -> Self {
        for (id, node) in nodes.iter_mut().enumerate() {
            node.id = id;
        }
        let mut tree = Self {
            nodes,
            source,
            detector: "structure",
            index: DocIndex::default(),
        };
        tree.finalise();
        tree
    }

    /// The root node (id 0).
    #[must_use]
    pub fn root(&self) -> &DocNode {
        &self.nodes[0]
    }

    /// The node with `id`.
    #[must_use]
    pub fn node(&self, id: usize) -> Option<&DocNode> {
        self.nodes.get(id)
    }

    /// Every node, root first, in document order.
    #[must_use]
    pub fn nodes(&self) -> &[DocNode] {
        &self.nodes
    }

    /// Total node count (root included).
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether the tree has no nodes (never true after a build — the root always exists).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The source text this tree was built from.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The heading detector's name, for run records.
    #[must_use]
    pub fn detector_name(&self) -> &'static str {
        self.detector
    }

    /// The exact section text for `id`: `&source[byte_range.0..byte_range.1]`.
    #[must_use]
    pub fn section_text(&self, id: usize) -> &str {
        match self.nodes.get(id) {
            Some(node) => {
                let (s, e) = node.byte_range;
                self.source.get(s..e).unwrap_or("")
            }
            None => "",
        }
    }

    /// Ancestor titles of `id`, outermost first, excluding the document root.
    #[must_use]
    pub fn heading_path(&self, id: usize) -> Vec<String> {
        let mut path = Vec::new();
        let mut cursor = self.nodes.get(id).and_then(|n| n.parent);
        while let Some(pid) = cursor {
            let Some(node) = self.nodes.get(pid) else {
                break;
            };
            if node.depth > 0 {
                path.push(node.title.clone());
            }
            cursor = node.parent;
        }
        path.reverse();
        path
    }

    /// BM25 score of `id` against pre-tokenised `terms`.
    #[must_use]
    pub fn score_node(&self, id: usize, terms: &[String]) -> f64 {
        self.index.score(id, terms)
    }

    /// Walk the tree for `query`, returning up to `params.max_hits` ranked hits.
    #[must_use]
    pub fn search(&self, query: &str, params: WalkParams) -> Vec<TreeHit> {
        self.search_trace(query, params).hits
    }

    /// Walk the tree for `query`, reporting nodes visited alongside the hits.
    ///
    /// Frontier discipline: score the root's children, keep the top `beam`, expand those,
    /// repeat. An internal node is descended into only when
    /// `tree_optimize::should_expand` says expanding is cheaper than collapsing it; when
    /// `should_merge` holds (the subtree span is no worse than the routing we'd pay anyway)
    /// the node is returned whole as a hit, which is what keeps deep-but-tiny subtrees cheap.
    ///
    /// Children that score zero are dropped from the frontier without being expanded: a
    /// section whose whole subtree contains no query term cannot be a hit, and *not descending
    /// into it* is what keeps the visit count far below the node count on a wide document.
    #[must_use]
    pub fn search_trace(&self, query: &str, params: WalkParams) -> WalkResult {
        let terms = tokenize(query);
        let mut hits: Vec<TreeHit> = Vec::new();
        if self.nodes.len() <= 1 || terms.is_empty() || params.beam == 0 || params.max_hits == 0 {
            return WalkResult {
                hits,
                nodes_visited: 0,
                nodes_total: self.nodes.len(),
                collapsed_hits: 0,
            };
        }
        // A document with no sections at all (no headings) *is* the root: score it whole.
        if self.root().children.is_empty() {
            let score = self.score_node(0, &terms);
            hits.push(self.hit(0, score));
            return WalkResult {
                hits,
                nodes_visited: 1,
                nodes_total: self.nodes.len(),
                collapsed_hits: 0,
            };
        }
        let beam = params.beam.max(1);
        let mut visited: Table<usize, bool> = Table::with_capacity(256);
        let mut collapsed_hits = 0usize;

        // Frontier entries. `expanded` marks a node that has already been descended into: it
        // stays in the frontier at a penalised score so that a match living in the node's *own*
        // text (outside its children) can still come back as a hit, while its better-scoring
        // children are considered first.
        struct Entry {
            id: usize,
            score: f64,
            expanded: bool,
        }
        let mut frontier: Vec<Entry> = Vec::new();
        for &id in &self.root().children.clone() {
            let score = self.score_node(id, &terms);
            visited.mark(id);
            // Same rule as below: prune only a genuine zero.
            if score > 0.0 {
                frontier.push(Entry {
                    id,
                    score,
                    expanded: false,
                });
            }
        }

        while hits.len() < params.max_hits && !frontier.is_empty() {
            frontier.sort_by(|a, b| {
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.id.cmp(&b.id))
            });
            frontier.truncate(beam);
            let entry = frontier.remove(0);
            let node = &self.nodes[entry.id];
            if entry.expanded || node.is_leaf() {
                hits.push(self.hit(entry.id, entry.score));
                continue;
            }
            let cost = self.walk_cost(entry.id, params.routing);
            let expand = should_expand(&cost, params.trigger_pages, params.routing)
                && !should_merge(&cost, params.routing);
            if !expand {
                hits.push(self.hit(entry.id, entry.score));
                collapsed_hits += 1;
                continue;
            }
            frontier.push(Entry {
                id: entry.id,
                score: entry.score * PARENT_SELF_PENALTY,
                expanded: true,
            });
            for &child in &node.children.clone() {
                let child_score = self.score_node(child, &terms);
                visited.mark(child);
                // Only a ZERO-scoring child is pruned, and only because a subtree that
                // contains no query term at all cannot answer the question. A child that
                // scores above zero is always walked: its index carries its descendants'
                // titles and summaries, so "the term is somewhere under here" reaches it
                // however deep.
                if child_score > 0.0 {
                    frontier.push(Entry {
                        id: child,
                        score: child_score,
                        expanded: false,
                    });
                }
            }
        }
        WalkResult {
            hits,
            nodes_visited: visited.len(),
            nodes_total: self.nodes.len(),
            collapsed_hits,
        }
    }

    /// The pages `id` holds itself — those from its own start up to (not including) its first
    /// child's start page. A leaf holds its whole page range.
    #[must_use]
    pub fn own_residual_pages(&self, id: usize) -> u64 {
        let Some(node) = self.nodes.get(id) else {
            return 0;
        };
        match node.children.first() {
            None => node.page_range.len() as u64,
            Some(&first) => self.nodes[first]
                .page_range
                .start
                .saturating_sub(node.page_range.start) as u64,
        }
    }

    /// The `tree_optimize::Cost` argument for `id`, built from the precomputed subtree page
    /// spans: `span` is the whole subtree's pages, `residual` the pages the node itself holds
    /// before its first child, and `max_child_cost` the largest child's collapsed span.
    #[must_use]
    pub fn walk_cost(&self, id: usize, routing: u64) -> Cost {
        let Some(node) = self.nodes.get(id) else {
            return Cost {
                span: 0,
                routing,
                residual: 0,
                max_child_cost: None,
            };
        };
        let residual = self.own_residual_pages(id);
        let max_child_cost = node
            .children
            .iter()
            .map(|&c| self.nodes[c].subtree_pages)
            .max();
        Cost {
            span: node.subtree_pages,
            routing,
            residual,
            max_child_cost,
        }
    }

    fn hit(&self, id: usize, score: f64) -> Hit {
        let node = &self.nodes[id];
        Hit {
            node_id: id,
            score,
            title: node.title.clone(),
            heading_path: self.heading_path(id),
            page_range: node.page_range,
            byte_range: node.byte_range,
            snippet: snippet(&self.section_text(id), 240),
        }
    }

    /// The PageIndex OSS JSON for this tree, via `wirefold::codec::syntax` (never
    /// `serde_json`). The result is a one-element array holding the root node, matching the
    /// shape PageIndex writes (`tree.json` is a list of top-level nodes).
    ///
    /// Node fields: `title`, `node_id` (4-digit, zero-padded), `start_index`, `end_index`
    /// (page numbers), `summary`, `structure` (the heading path), and `nodes` (children).
    #[must_use]
    pub fn to_pageindex_json(&self) -> SyntaxTerm {
        SyntaxTerm::Fourth(vec![self.pageindex_node(0)])
    }

    /// The same tree rendered as JSON text.
    #[must_use]
    pub fn to_pageindex_json_string(&self) -> String {
        render_surface(&self.to_pageindex_json(), Surface::Json)
    }

    fn pageindex_node(&self, id: usize) -> SyntaxTerm {
        let node = &self.nodes[id];
        let mut fields: Vec<(String, SyntaxTerm)> = Vec::with_capacity(7);
        fields.push(("title".into(), str_term(&node.title)));
        fields.push(("node_id".into(), str_term(&format!("{:04}", id))));
        fields.push((
            "structure".into(),
            str_term(&self.heading_path(id).join(" > ")),
        ));
        fields.push(("start_index".into(), num_term(node.page_range.start)));
        fields.push(("end_index".into(), num_term(node.page_range.end)));
        fields.push((
            "summary".into(),
            str_term(if node.summary.is_empty() {
                &node.title
            } else {
                &node.summary
            }),
        ));
        fields.push((
            "nodes".into(),
            SyntaxTerm::Fourth(
                node.children
                    .iter()
                    .map(|&c| self.pageindex_node(c))
                    .collect(),
            ),
        ));
        SyntaxTerm::Bu(fields)
    }
}

/// One retrieval result: a leaf (or a collapsed internal node) with its provenance.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// Node id of the hit.
    pub node_id: usize,
    /// BM25 score of the hit against the query.
    pub score: f64,
    /// Node title.
    pub title: String,
    /// Ancestor titles, outermost first, excluding the document root.
    pub heading_path: Vec<String>,
    /// Inclusive page span.
    pub page_range: PageRange,
    /// Byte span into the source document.
    pub byte_range: (usize, usize),
    /// Short text excerpt (whitespace-collapsed, truncated).
    pub snippet: String,
}

/// Walk parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WalkParams {
    /// Frontier width per round. 1 = pure greedy descent.
    pub beam: usize,
    /// Stop once this many hits are collected.
    pub max_hits: usize,
    /// Routing cost passed to `tree_optimize` (`R(v)`).
    pub routing: u64,
    /// Expand trigger threshold passed to `tree_optimize` (`k`, in pages).
    pub trigger_pages: u64,
}

impl Default for WalkParams {
    fn default() -> Self {
        Self {
            beam: 4,
            max_hits: 5,
            routing: DEFAULT_ROUTING_COST,
            trigger_pages: DEFAULT_TRIGGER_PAGES,
        }
    }
}

/// A walk's hits plus what it cost.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkResult {
    /// Hits, best first.
    pub hits: Vec<TreeHit>,
    /// Nodes whose score was computed during the walk (the sublinearity evidence).
    pub nodes_visited: usize,
    /// Total nodes in the tree.
    pub nodes_total: usize,
    /// Hits returned whole because `should_merge`/`should_expand` said not to descend.
    pub collapsed_hits: usize,
}

/// Public alias kept for symmetry with [`DocTree`]'s method signatures.
pub type TreeHit = Hit;

impl DocIndex {
    /// BM25 over the node's weighted term table.
    #[must_use]
    pub fn score(&self, id: usize, terms: &[String]) -> f64 {
        let Some(tf) = self.terms.get(id) else {
            return 0.0;
        };
        if terms.is_empty() {
            return 0.0;
        }
        // Length normalisation over the body field only: `len` is the section's own term
        // count, independent of the title/summary weights added to `tf`.
        let len = *self.lengths.get(id).unwrap_or(&1.0);
        let mut score = 0.0;
        for term in terms {
            let tf_v = tf.count(term) as f64;
            if tf_v <= 0.0 {
                continue;
            }
            let df_v = self.df.count(term) as f64;
            let n = self.n_docs as f64;
            let avg = if self.avg_len > 0.0 {
                self.avg_len
            } else {
                1.0
            };
            // The one BM25 formula (iotadb-bm25); this method only gathers tf, df and lengths.
            score += iotadb_bm25::term(tf_v, df_v, n, len, avg, iotadb_bm25::Params::default());
        }
        score
    }
}

fn snippet(text: &str, max_chars: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    let truncated: String = collapsed.chars().take(max_chars).collect();
    let cut = truncated.rfind(' ').unwrap_or(truncated.len());
    let mut out = truncated[..cut].to_string();
    out.push('…');
    out
}

fn str_term(s: &str) -> SyntaxTerm {
    SyntaxTerm::B(Atom::Str(s.to_string()))
}

fn num_term(n: impl std::fmt::Display) -> SyntaxTerm {
    SyntaxTerm::B(Atom::Num(n.to_string()))
}

/// Render a tree for a human: one line per node with depth, title, and page span.
#[must_use]
pub fn render_tree(tree: &DocTree) -> String {
    let mut out = String::new();
    let mut stack: Vec<usize> = tree.root().children.iter().rev().copied().collect();
    while let Some(id) = stack.pop() {
        let node = tree.node(id).expect("node id from the tree");
        let _ = writeln!(
            out,
            "{}{} [{}] p{}-{} b{}-{}",
            "  ".repeat(node.depth),
            node.title,
            node.subtree_pages,
            node.page_range.start,
            node.page_range.end,
            node.byte_range.0,
            node.byte_range.1
        );
        for &child in node.children.iter().rev() {
            stack.push(child);
        }
    }
    out
}

/// Lower-cased alphanumeric runs of two or more bytes (memoryfold's tokenizer, copied so BM25
/// scores here agree with memoryfold's on the same text).
pub(crate) fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for c in text.chars() {
        if c.is_alphanumeric() {
            current.push(c.to_ascii_lowercase());
        } else if !current.is_empty() {
            if current.len() > 1 {
                out.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
    }
    if current.len() > 1 {
        out.push(current);
    }
    out
}
