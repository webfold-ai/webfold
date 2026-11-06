//! Single-pass Atom parser for the arXiv API.
//!
//! A hand-written scanner over `&str`: one pass, slices instead of tokens, and text copied only
//! for the fields it keeps. Std only, so the scratch harness compiles it unchanged.
//!
//! Recovery: an entry without a usable id is skipped and counted in `Feed::skipped_entries`.
//! Only a structural failure (no `<feed>`, an unterminated tag, EOF inside an entry) or an arXiv
//! error entry returns `Err`. The parser never indexes out of range and never panics.

use serde::{Deserialize, Serialize};

use super::query::{abs_url, normalize_id, pdf_url};

/// One author, with the affiliations arXiv attaches to the author element.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Author {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub affiliations: Vec<String>,
}

/// One arXiv paper's metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paper {
    /// Canonical id without version: `2103.12345` or `hep-th/9901001`.
    pub id: String,
    pub title: String,
    pub authors: Vec<Author>,
    pub abstract_text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    /// ISO 8601 timestamp as arXiv writes it, e.g. `2021-03-23T00:00:00Z`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub published: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub updated: String,
    /// The `text/html` alternate link, or the canonical abs URL when absent.
    pub url: String,
    pub pdf_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doi: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub journal_ref: Option<String>,
}

impl Paper {
    /// A paper known only by its id, for callers that have no metadata yet.
    #[must_use]
    pub fn bare(canonical_id: &str) -> Self {
        Self {
            id: canonical_id.to_owned(),
            title: String::new(),
            authors: Vec::new(),
            abstract_text: String::new(),
            categories: Vec::new(),
            published: String::new(),
            updated: String::new(),
            url: abs_url(canonical_id),
            pdf_url: pdf_url(canonical_id),
            doi: None,
            journal_ref: None,
        }
    }
}

/// A parsed response page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feed {
    pub papers: Vec<Paper>,
    pub total_results: u32,
    pub start_index: u32,
    pub items_per_page: u32,
    /// Entries with no usable arXiv id.
    pub skipped_entries: usize,
}

/// Why a response could not be read as an arXiv feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AtomError {
    /// No `<feed>` element (an HTML error page, for example).
    NotAFeed,
    /// An unterminated tag, comment, or CDATA section, at this byte offset.
    Malformed(usize),
    /// The input ended inside an `<entry>`.
    Truncated,
    /// arXiv answered with its error entry (`.../api/errors#...`); the text is arXiv's message.
    Api(String),
}

impl std::fmt::Display for AtomError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAFeed => f.write_str("response is not an Atom feed"),
            Self::Malformed(at) => write!(f, "malformed XML at byte {at}"),
            Self::Truncated => f.write_str("feed ended inside an entry"),
            Self::Api(msg) => write!(f, "arXiv API error: {msg}"),
        }
    }
}

impl std::error::Error for AtomError {}

/// Parses an arXiv Atom page.
///
/// # Errors
///
/// See [`AtomError`]. An empty result set is `Ok` with no papers.
pub fn parse_feed(xml: &str) -> Result<Feed, AtomError> {
    let mut lex = Lexer { s: xml, pos: 0 };
    let mut st = State::default();
    while let Some(tok) = lex.next_token()? {
        match tok {
            Tok::Open { name, attrs, empty } => {
                st.open(name, attrs);
                if empty {
                    st.close(name)?;
                }
            }
            Tok::Close(name) => st.close(name)?,
            Tok::Text(raw) => st.text(raw, true),
            Tok::CData(raw) => st.text(raw, false),
        }
    }
    st.finish()
}

// ─── lexer ───────────────────────────────────────────────────────────────────

enum Tok<'a> {
    Open {
        name: &'a str,
        attrs: &'a str,
        empty: bool,
    },
    Close(&'a str),
    Text(&'a str),
    CData(&'a str),
}

struct Lexer<'a> {
    s: &'a str,
    pos: usize,
}

impl<'a> Lexer<'a> {
    /// Next token, skipping comments, processing instructions and declarations. `pos` only
    /// ever moves to an ASCII delimiter or the end, so slicing stays on char boundaries.
    fn next_token(&mut self) -> Result<Option<Tok<'a>>, AtomError> {
        let src: &'a str = self.s;
        loop {
            let rest = &src[self.pos..];
            if rest.is_empty() {
                return Ok(None);
            }
            if !rest.starts_with('<') {
                let end = rest.find('<').unwrap_or(rest.len());
                self.pos += end;
                return Ok(Some(Tok::Text(&rest[..end])));
            }
            if let Some(body) = rest.strip_prefix("<![CDATA[") {
                let end = body.find("]]>").ok_or(AtomError::Malformed(self.pos))?;
                self.pos += "<![CDATA[".len() + end + "]]>".len();
                return Ok(Some(Tok::CData(&body[..end])));
            }
            let skip_to = if rest.starts_with("<!--") {
                "-->"
            } else if rest.starts_with("<?") {
                "?>"
            } else if rest.starts_with("<!") {
                ">"
            } else {
                ""
            };
            if !skip_to.is_empty() {
                let from = if skip_to == "-->" { 4 } else { 2 };
                let end = rest
                    .get(from..)
                    .and_then(|b| b.find(skip_to))
                    .ok_or(AtomError::Malformed(self.pos))?;
                self.pos += from + end + skip_to.len();
                continue;
            }
            let end = tag_end(rest).ok_or(AtomError::Malformed(self.pos))?;
            let inner = &rest[1..end];
            self.pos += end + 1;
            if let Some(name) = inner.strip_prefix('/') {
                return Ok(Some(Tok::Close(name.trim())));
            }
            let empty = inner.ends_with('/');
            let inner = if empty {
                &inner[..inner.len() - 1]
            } else {
                inner
            };
            let name_end = inner.find(char::is_whitespace).unwrap_or(inner.len());
            if name_end == 0 {
                return Err(AtomError::Malformed(self.pos));
            }
            return Ok(Some(Tok::Open {
                name: &inner[..name_end],
                attrs: &inner[name_end..],
                empty,
            }));
        }
    }
}

/// Byte index of the `>` that closes the tag starting at `rest[0] == '<'`, skipping any `>`
/// inside a quoted attribute value.
fn tag_end(rest: &str) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (i, &b) in rest.as_bytes().iter().enumerate().skip(1) {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'>' => return Some(i),
                _ => {}
            },
        }
    }
    None
}

/// Iterates `name="value"` / `name='value'` pairs. Stops at the first malformed pair.
struct Attrs<'a> {
    s: &'a str,
}

impl<'a> Iterator for Attrs<'a> {
    type Item = (&'a str, &'a str);

    fn next(&mut self) -> Option<Self::Item> {
        let s = self.s.trim_start();
        let eq = s.find('=')?;
        let name = s[..eq].trim();
        let after = s[eq + 1..].trim_start();
        let quote = *after.as_bytes().first()?;
        if quote != b'"' && quote != b'\'' {
            self.s = "";
            return None;
        }
        let body = &after[1..];
        let close = body.as_bytes().iter().position(|&b| b == quote)?;
        self.s = &body[close + 1..];
        Some((name, &body[..close]))
    }
}

fn attr<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    Attrs { s: attrs }
        .find(|(name, _)| local_name(name) == key)
        .map(|(_, v)| v)
}

/// `arxiv:doi` -> `doi`, `opensearch:totalResults` -> `totalResults`.
fn local_name(name: &str) -> &str {
    let b = name.as_bytes();
    let mut i = b.len();
    while i > 0 {
        i -= 1;
        if b[i] == b':' {
            return &name[i + 1..];
        }
    }
    name
}

// ─── text ────────────────────────────────────────────────────────────────────

/// Appends `raw` to `buf`, collapsing whitespace runs to one space, dropping leading whitespace,
/// and decoding entities when `decode` is set (CDATA is literal).
fn append_text(buf: &mut String, raw: &str, decode: bool) {
    let mut rest = raw;
    loop {
        let amp = if decode { rest.find('&') } else { None };
        let plain = amp.map_or(rest, |i| &rest[..i]);
        push_segment(buf, plain);
        let Some(i) = amp else { break };
        let tail = &rest[i..];
        match decode_entity(tail) {
            Some((c, len)) => {
                push_ws(buf, c);
                rest = &tail[len..];
            }
            None => {
                buf.push('&');
                rest = &tail[1..];
            }
        }
    }
}

/// Appends a run of literal text with the same rules as [`push_ws`].
/// ASCII runs (almost all of an arXiv feed) are scanned by byte; any other run falls back to
/// the per-char rule, so Unicode whitespace behaves exactly as `char::is_whitespace` says.
fn push_segment(buf: &mut String, seg: &str) {
    if !seg.is_ascii() {
        for c in seg.chars() {
            push_ws(buf, c);
        }
        return;
    }
    let b = seg.as_bytes();
    // Fast path: no leading or trailing space, no tab or newline, no double space. Then the
    // segment is already normalised and copies in one piece.
    let mut prev_space = false;
    let mut normalised =
        b.first().is_some_and(|&c| c != b' ') && b.last().is_some_and(|&c| c != b' ');
    for &c in b {
        if !normalised {
            break;
        }
        if is_ascii_ws(c) {
            normalised = c == b' ' && !prev_space;
            prev_space = true;
        } else {
            prev_space = false;
        }
    }
    if normalised {
        buf.push_str(seg);
        return;
    }
    let mut i = 0;
    while i < b.len() {
        if is_ascii_ws(b[i]) {
            while i < b.len() && is_ascii_ws(b[i]) {
                i += 1;
            }
            if !buf.is_empty() && !buf.ends_with(' ') {
                buf.push(' ');
            }
        } else {
            let from = i;
            while i < b.len() && !is_ascii_ws(b[i]) {
                i += 1;
            }
            buf.push_str(&seg[from..i]);
        }
    }
}

/// The ASCII bytes for which `char::is_whitespace` is true.
fn is_ascii_ws(b: u8) -> bool {
    b == b' ' || (b'\t'..=b'\r').contains(&b)
}

fn push_ws(buf: &mut String, c: char) {
    if c.is_whitespace() {
        if !buf.is_empty() && !buf.ends_with(' ') {
            buf.push(' ');
        }
    } else {
        buf.push(c);
    }
}

/// `&name;` at the start of `tail`: the decoded char and the bytes consumed. Only the five XML
/// entities and numeric references are known; anything else is literal text.
fn decode_entity(tail: &str) -> Option<(char, usize)> {
    let bytes = tail.as_bytes();
    let semi = bytes.iter().take(12).position(|&b| b == b';')?;
    let name = &tail[1..semi];
    let c = match name {
        "lt" => '<',
        "gt" => '>',
        "amp" => '&',
        "quot" => '"',
        "apos" => '\'',
        _ => {
            let code =
                if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
                    u32::from_str_radix(hex, 16).ok()?
                } else {
                    name.strip_prefix('#')?.parse::<u32>().ok()?
                };
            char::from_u32(code)?
        }
    };
    Some((c, semi + 1))
}

fn decode_attr(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    append_text(&mut out, raw, true);
    out.trim_end().to_owned()
}

// ─── state machine ───────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    None,
    Id,
    Title,
    Summary,
    Published,
    Updated,
    Name,
    Affiliation,
    Doi,
    JournalRef,
    Total,
    Start,
    PerPage,
}

impl Field {
    fn element(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Id => "id",
            Self::Title => "title",
            Self::Summary => "summary",
            Self::Published => "published",
            Self::Updated => "updated",
            Self::Name => "name",
            Self::Affiliation => "affiliation",
            Self::Doi => "doi",
            Self::JournalRef => "journal_ref",
            Self::Total => "totalResults",
            Self::Start => "startIndex",
            Self::PerPage => "itemsPerPage",
        }
    }
}

#[derive(Default)]
struct Draft {
    id: String,
    title: String,
    summary: String,
    published: String,
    updated: String,
    doi: String,
    journal_ref: String,
    categories: Vec<String>,
    authors: Vec<Author>,
    link_html: String,
    link_pdf: String,
}

#[derive(Default)]
struct State {
    saw_feed: bool,
    in_entry: bool,
    in_author: bool,
    field: Option<Field>,
    buf: String,
    draft: Draft,
    author: Option<Author>,
    papers: Vec<Paper>,
    skipped: usize,
    total: u32,
    start: u32,
    per_page: u32,
}

impl State {
    fn open(&mut self, name: &str, attrs: &str) {
        let local = local_name(name);
        if local == "feed" {
            self.saw_feed = true;
            return;
        }
        if local == "entry" {
            self.in_entry = true;
            self.in_author = false;
            self.author = None;
            self.draft = Draft::default();
            self.field = None;
            self.buf.clear();
            return;
        }
        if !self.in_entry {
            self.start_field(
                local,
                &[
                    ("totalResults", Field::Total),
                    ("startIndex", Field::Start),
                    ("itemsPerPage", Field::PerPage),
                ],
            );
            return;
        }
        match local {
            "author" => {
                self.in_author = true;
                self.author = Some(Author {
                    name: String::new(),
                    affiliations: Vec::new(),
                });
            }
            "category" => {
                if let Some(term) = attr(attrs, "term") {
                    let term = term.trim();
                    if !term.is_empty() {
                        self.draft.categories.push(term.to_owned());
                    }
                }
            }
            "link" => self.link(attrs),
            "name" if self.in_author => self.start_field(local, &[("name", Field::Name)]),
            "affiliation" if self.in_author => {
                self.start_field(local, &[("affiliation", Field::Affiliation)]);
            }
            _ => self.start_field(
                local,
                &[
                    ("id", Field::Id),
                    ("title", Field::Title),
                    ("summary", Field::Summary),
                    ("published", Field::Published),
                    ("updated", Field::Updated),
                    ("doi", Field::Doi),
                    ("journal_ref", Field::JournalRef),
                ],
            ),
        }
    }

    /// Starts collecting text if `local` is one of `table`'s element names.
    fn start_field(&mut self, local: &str, table: &[(&str, Field)]) {
        if let Some((_, f)) = table.iter().find(|(n, _)| *n == local) {
            self.field = Some(*f);
            self.buf.clear();
        }
    }

    fn link(&mut self, attrs: &str) {
        let kind = attr(attrs, "type").unwrap_or("");
        let title = attr(attrs, "title").unwrap_or("");
        let Some(href) = attr(attrs, "href") else {
            return;
        };
        let href = decode_attr(href);
        if href.is_empty() {
            return;
        }
        if kind == "application/pdf" || title == "pdf" {
            if self.draft.link_pdf.is_empty() {
                self.draft.link_pdf = href;
            }
        } else if kind == "text/html" && self.draft.link_html.is_empty() {
            self.draft.link_html = href;
        }
    }

    fn text(&mut self, raw: &str, decode: bool) {
        if self.field.is_some() {
            append_text(&mut self.buf, raw, decode);
        }
    }

    fn close(&mut self, name: &str) -> Result<(), AtomError> {
        let local = local_name(name);
        if let Some(f) = self.field {
            if f.element() == local {
                self.field = None;
                let v = std::mem::take(&mut self.buf);
                self.commit(f, v);
                return Ok(());
            }
        }
        match local {
            "author" if self.in_author => {
                self.in_author = false;
                self.field = None;
                if let Some(a) = self.author.take() {
                    if !a.name.is_empty() {
                        self.draft.authors.push(a);
                    }
                }
            }
            "entry" if self.in_entry => return self.finish_entry(),
            _ => {}
        }
        Ok(())
    }

    fn commit(&mut self, f: Field, mut v: String) {
        // The buffer never starts with a space and holds single interior spaces, so trimming
        // the ends is one optional pop.
        if v.ends_with(' ') {
            v.pop();
        }
        match f {
            Field::Id => self.draft.id = v,
            Field::Title => self.draft.title = v,
            Field::Summary => self.draft.summary = v,
            Field::Published => self.draft.published = v,
            Field::Updated => self.draft.updated = v,
            Field::Doi => self.draft.doi = v,
            Field::JournalRef => self.draft.journal_ref = v,
            Field::Name => {
                if let Some(a) = self.author.as_mut() {
                    a.name = v;
                }
            }
            Field::Affiliation => {
                if let Some(a) = self.author.as_mut() {
                    if !v.is_empty() {
                        a.affiliations.push(v);
                    }
                }
            }
            Field::Total => self.total = v.parse().unwrap_or(0),
            Field::Start => self.start = v.parse().unwrap_or(0),
            Field::PerPage => self.per_page = v.parse().unwrap_or(0),
            Field::None => {}
        }
    }

    fn finish_entry(&mut self) -> Result<(), AtomError> {
        self.in_entry = false;
        self.in_author = false;
        self.field = None;
        self.buf.clear();
        let d = std::mem::take(&mut self.draft);
        if d.id.contains("api/errors") {
            let msg = if d.summary.is_empty() {
                d.title
            } else {
                d.summary
            };
            return Err(AtomError::Api(msg));
        }
        let Ok(id) = normalize_id(&d.id) else {
            self.skipped += 1;
            return Ok(());
        };
        let url = if d.link_html.is_empty() {
            abs_url(&id.id)
        } else {
            d.link_html
        };
        let pdf = if d.link_pdf.is_empty() {
            pdf_url(&id.id)
        } else {
            d.link_pdf
        };
        self.papers.push(Paper {
            id: id.id,
            title: d.title,
            authors: d.authors,
            abstract_text: d.summary,
            categories: d.categories,
            published: d.published,
            updated: d.updated,
            url,
            pdf_url: pdf,
            doi: (!d.doi.is_empty()).then_some(d.doi),
            journal_ref: (!d.journal_ref.is_empty()).then_some(d.journal_ref),
        });
        Ok(())
    }

    fn finish(self) -> Result<Feed, AtomError> {
        if !self.saw_feed {
            return Err(AtomError::NotAFeed);
        }
        if self.in_entry {
            return Err(AtomError::Truncated);
        }
        Ok(Feed {
            papers: self.papers,
            total_results: self.total,
            start_index: self.start,
            items_per_page: self.per_page,
            skipped_entries: self.skipped,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MULTI: &str = include_str!("../../tests/fixtures/arxiv/search_multi.xml");
    const EMPTY: &str = include_str!("../../tests/fixtures/arxiv/search_empty.xml");
    const MALFORMED: &str = include_str!("../../tests/fixtures/arxiv/search_malformed_entry.xml");
    const ERROR: &str = include_str!("../../tests/fixtures/arxiv/error_feed.xml");

    #[test]
    fn multi_fixture_fields_are_read() {
        let feed = parse_feed(MULTI).expect("fixture parses");
        assert_eq!(feed.total_results, 3);
        assert_eq!(feed.start_index, 0);
        assert_eq!(feed.items_per_page, 3);
        assert_eq!(feed.skipped_entries, 0);
        assert_eq!(feed.papers.len(), 3);

        let a = &feed.papers[0];
        assert_eq!(a.id, "2611.00001");
        assert_eq!(
            a.title,
            "Synthetic Multi-Author Study of Toy Retrieval Systems"
        );
        assert_eq!(a.authors.len(), 3);
        assert_eq!(a.authors[0].name, "Ada Example");
        assert_eq!(
            a.authors[0].affiliations,
            vec!["Example University", "Synthetic Lab"]
        );
        assert!(a.authors[1].affiliations.is_empty());
        assert_eq!(a.authors[2].name, "Grace Placeholder");
        assert_eq!(a.categories, vec!["cs.IR", "cs.LG", "stat.ML"]);
        assert_eq!(a.published, "2026-11-01T10:00:00Z");
        assert_eq!(a.updated, "2026-11-02T08:30:00Z");
        assert_eq!(a.url, "http://arxiv.org/abs/2611.00001v2");
        assert_eq!(a.pdf_url, "http://arxiv.org/pdf/2611.00001v2");
        assert_eq!(a.doi, None);
        assert_eq!(a.journal_ref, None);
        assert!(a
            .abstract_text
            .starts_with("This synthetic abstract spans two lines"));
        assert!(!a.abstract_text.contains('\n'));
        assert!(!a.abstract_text.contains("  "));
    }

    #[test]
    fn entities_and_cdata_are_decoded_once() {
        let feed = parse_feed(MULTI).expect("fixture parses");
        let b = &feed.papers[1];
        assert_eq!(b.id, "2611.00002");
        assert_eq!(b.title, "Entities & \"quotes\" <tags> α-decoding");
        // CDATA is literal: its &amp; stays &amp;.
        assert_eq!(
            b.abstract_text,
            "CDATA keeps &amp; literal; the sum a < b & c > d."
        );
        assert_eq!(b.authors[0].name, "Lin O'Brien & Co");
        assert_eq!(b.categories, vec!["math.NT"]);
    }

    #[test]
    fn old_style_id_doi_journal_and_fallback_urls() {
        let feed = parse_feed(MULTI).expect("fixture parses");
        let c = &feed.papers[2];
        assert_eq!(c.id, "hep-th/9901001");
        assert_eq!(c.url, "https://arxiv.org/abs/hep-th/9901001");
        assert_eq!(c.pdf_url, "https://arxiv.org/pdf/hep-th/9901001");
        assert_eq!(c.doi.as_deref(), Some("10.5555/synthetic.0001"));
        assert_eq!(
            c.journal_ref.as_deref(),
            Some("Synthetic Journal 1 (1999) 1-10")
        );
    }

    #[test]
    fn empty_result_set_is_ok_and_empty() {
        let feed = parse_feed(EMPTY).expect("empty feed parses");
        assert!(feed.papers.is_empty());
        assert_eq!(feed.total_results, 0);
        assert_eq!(feed.skipped_entries, 0);
    }

    #[test]
    fn malformed_entries_are_skipped_not_fatal() {
        let feed = parse_feed(MALFORMED).expect("feed still parses");
        // Entry 1 has no id, entry 2 has a non-arXiv id: both skipped. Entry 3 has no title and
        // is kept with an empty title.
        assert_eq!(feed.skipped_entries, 2);
        assert_eq!(feed.papers.len(), 1);
        assert_eq!(feed.papers[0].id, "2611.00003");
        assert_eq!(feed.papers[0].title, "");
        assert_eq!(feed.papers[0].abstract_text, "Entry with no title element.");
    }

    #[test]
    fn arxiv_error_entry_is_an_error() {
        match parse_feed(ERROR) {
            Err(AtomError::Api(msg)) => assert!(msg.contains("incorrect id format"), "{msg}"),
            other => panic!("expected Api error, got {other:?}"),
        }
    }

    #[test]
    fn non_feed_and_truncated_inputs_are_errors() {
        assert_eq!(
            parse_feed("<html><body>Service unavailable</body></html>"),
            Err(AtomError::NotAFeed)
        );
        assert_eq!(parse_feed(""), Err(AtomError::NotAFeed));
        let cut = "<feed xmlns=\"http://www.w3.org/2005/Atom\"><entry><id>http://arxiv.org/abs/2611.00009v1</id>";
        assert_eq!(parse_feed(cut), Err(AtomError::Truncated));
        assert!(matches!(
            parse_feed("<feed><entry><title>x</title"),
            Err(AtomError::Malformed(_))
        ));
        assert!(matches!(
            parse_feed("<feed><!-- open"),
            Err(AtomError::Malformed(_))
        ));
    }

    #[test]
    fn never_panics_on_hostile_bytes() {
        let inputs = [
            "<feed><entry><id>",
            "<feed>&#xFFFFFFFF; &#; &; &amp",
            "<feed><entry><id>http://arxiv.org/abs/2611.00001</id><summary>é&amp;é ✓</summary></entry></feed>",
            "<feed><entry a='unterminated><id>x</id></entry></feed>",
            "<feed><entry><author><name>\u{1F600}</name></author><id>http://arxiv.org/abs/2611.00004</id></entry></feed>",
            "<feed>< entry></feed>",
            "<feed><?pi unterminated",
            "<feed><![CDATA[never closed",
            "<<<<>>>>",
            "<feed attr=\"x>y\"><entry><id>http://arxiv.org/abs/2611.00005</id></entry></feed>",
        ];
        for input in inputs {
            let _ = parse_feed(input);
        }
    }

    #[test]
    fn entity_decoding_table() {
        let mut buf = String::new();
        append_text(
            &mut buf,
            "a &lt;b&gt; &amp;amp; &#65;&#x42; &bogus; &#xD800;  end",
            true,
        );
        assert_eq!(buf, "a <b> &amp; AB &bogus; &#xD800; end");
        let mut cdata = String::new();
        append_text(&mut cdata, "x &amp; y", false);
        assert_eq!(cdata, "x &amp; y");
    }

    #[test]
    fn push_segment_matches_per_char_rules() {
        let cases = [
            "",
            " ",
            "  a  b ",
            "a",
            "\u{a0}x\u{3000}y\n",
            "x \t",
            "\n\n",
            "é ü",
        ];
        for case in cases {
            let mut a = String::new();
            let mut b = String::new();
            for c in case.chars() {
                push_ws(&mut a, c);
            }
            push_segment(&mut b, case);
            assert_eq!(a, b, "input {case:?}");
            // Also across a boundary, as entities and CDATA split runs.
            let mut a2 = String::from("pre");
            let mut b2 = String::from("pre");
            for c in case.chars() {
                push_ws(&mut a2, c);
            }
            push_segment(&mut b2, case);
            assert_eq!(a2, b2, "after prefix, input {case:?}");
        }
    }

    #[test]
    fn whitespace_collapses_and_trims() {
        let mut buf = String::new();
        append_text(&mut buf, "\n   one\t two\n\n three  ", true);
        assert_eq!(buf, "one two three ");
    }

    #[test]
    fn attribute_iterator_handles_both_quote_styles_and_gt_inside_values() {
        let pairs: Vec<_> = Attrs {
            s: " rel='alternate' href=\"http://x/a?b>c\" type=\"text/html\" ",
        }
        .collect();
        assert_eq!(
            pairs,
            vec![
                ("rel", "alternate"),
                ("href", "http://x/a?b>c"),
                ("type", "text/html")
            ]
        );
        assert_eq!(attr(" term=\"cs.AI\"", "term"), Some("cs.AI"));
        assert_eq!(attr(" arxiv:term=\"cs.LG\"", "term"), Some("cs.LG"));
    }

    /// Timing, not an assertion. Run with:
    /// `cargo test --release arxiv::atom::tests::timing_50_entry_feed -- --ignored --nocapture`
    #[test]
    #[ignore = "timing harness: prints per-parse time, asserts nothing"]
    fn timing_50_entry_feed() {
        let mut xml = String::from("<feed xmlns=\"http://www.w3.org/2005/Atom\"><opensearch:totalResults xmlns:opensearch=\"http://a9.com/-/spec/opensearch/1.1/\">50</opensearch:totalResults>");
        for i in 0..50 {
            xml.push_str(&format!(
                "<entry><id>http://arxiv.org/abs/2611.{:05}v1</id><published>2026-11-01T00:00:00Z</published><title>Synthetic title number {i} &amp; more</title><summary>{}</summary><author><name>Ada Example</name></author><author><name>Bo Sample</name></author><category term=\"cs.IR\"/><category term=\"cs.LG\"/></entry>",
                i + 1,
                "Invented filler sentence for timing with some words and &lt;markup&gt;. ".repeat(14)
            ));
        }
        xml.push_str("</feed>");
        let reps = 10_000u32;
        let start = std::time::Instant::now();
        let mut total = 0usize;
        for _ in 0..reps {
            total += std::hint::black_box(
                parse_feed(std::hint::black_box(&xml)).map_or(0, |f| f.papers.len()),
            );
        }
        let elapsed = start.elapsed();
        assert_eq!(total, 50 * reps as usize);
        println!(
            "parse_feed: {} bytes, 50 entries, {reps} parses, {:.2} us per parse",
            xml.len(),
            elapsed.as_secs_f64() * 1e6 / f64::from(reps)
        );
    }

    #[test]
    fn gt_inside_a_quoted_attribute_does_not_end_the_tag() {
        let xml = "<feed><entry><id>http://arxiv.org/abs/2611.00006v1</id>\
            <link title=\"a>b\" href=\"https://arxiv.org/pdf/2611.00006v1\" type=\"application/pdf\"/>\
            <link href=\"http://arxiv.org/abs/2611.00006v1?x=1>2\" type=\"text/html\"/>\
            <summary>s</summary></entry></feed>";
        let feed = parse_feed(xml).expect("parses");
        assert_eq!(feed.papers.len(), 1);
        assert_eq!(feed.papers[0].pdf_url, "https://arxiv.org/pdf/2611.00006v1");
        assert_eq!(
            feed.papers[0].url,
            "http://arxiv.org/abs/2611.00006v1?x=1>2"
        );
        assert_eq!(feed.papers[0].abstract_text, "s");
    }

    #[test]
    fn bare_paper_has_canonical_urls() {
        let p = Paper::bare("hep-th/9901001");
        assert_eq!(p.url, "https://arxiv.org/abs/hep-th/9901001");
        assert_eq!(p.pdf_url, "https://arxiv.org/pdf/hep-th/9901001");
    }
}
