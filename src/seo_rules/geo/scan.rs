//! Shared reads for the geo family: bounded HTML and JSON-LD scans, URL paths, the facts each
//! page exposes to the rules, and the presence test ("is there a page for X"). There is no
//! parser dependency: every read is a substring scan of the page's own bytes, so malformed
//! markup yields fewer facts, never a panic. Everything here is a heuristic over markup and text.

use crate::crawl_plan::{host_of, resolve, Robots};
use crate::seo::{attr_in, SignalSeverity};
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_rules::{finding, is_ok};

/// Largest part of a page, probe or robots body that any scan reads.
pub const SCAN_CAP: usize = 512 * 1024;
/// Most start tags or anchors read from one page.
const MAX_TAGS: usize = 5000;

/// Path segments that mark a page as content: articles, guides, news and reviews.
pub const CONTENT_SEGMENTS: &[&str] = &[
    "blog", "article", "articles", "post", "posts", "news", "guide", "guides", "how-to", "review",
    "reviews",
];
/// Schema.org types that mark a page as content.
pub const CONTENT_TYPES: &[&str] = &["Article", "BlogPosting", "NewsArticle", "TechArticle"];
/// Schema.org types of a business with premises.
pub const LOCAL_TYPES: &[&str] = &[
    "LocalBusiness",
    "Restaurant",
    "Store",
    "MedicalBusiness",
    "ProfessionalService",
];

/// A warning in the category its code prefix belongs to.
pub fn warn(
    code: &'static str,
    message: impl Into<String>,
    url: Option<&str>,
    penalized: bool,
) -> Finding {
    let category = if code.starts_with("EEAT_") {
        "eeat"
    } else if code.starts_with("LOCAL_") {
        "local"
    } else {
        "ai_readiness"
    };
    finding(
        category,
        code,
        SignalSeverity::Warn,
        message,
        url,
        penalized,
    )
}

/// `s` cut to `SCAN_CAP` bytes, on a character boundary.
pub fn capped(s: &str) -> &str {
    clip(s, 0, SCAN_CAP)
}

/// `s[from..to]`, with both ends clamped to the string and moved onto character boundaries.
pub fn clip(s: &str, from: usize, to: usize) -> &str {
    let mut to = to.min(s.len());
    while !s.is_char_boundary(to) {
        to -= 1;
    }
    let mut from = from.min(to);
    while !s.is_char_boundary(from) {
        from += 1;
    }
    &s[from..to]
}

/// Whitespace runs collapsed to single spaces, trimmed.
pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Lowercase alphanumeric words joined by single spaces, for comparing text.
pub fn norm_words(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Tags removed, the text between them kept, whitespace collapsed.
pub fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    collapse(&out)
}

/// The visible text of a page: script, style, noscript, svg and template blocks removed.
pub fn visible_text(html: &str) -> String {
    let mut s = capped(html).to_string();
    for name in ["script", "style", "noscript", "svg", "template"] {
        s = without_blocks(&s, name);
    }
    strip_tags(&s)
}

/// `html` with every `<name>...</name>` block removed (case-insensitive).
fn without_blocks(html: &str, name: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let open = format!("<{name}");
    let close = format!("</{name}");
    let mut out = String::with_capacity(html.len());
    let mut from = 0;
    while let Some(i) = lower[from..].find(&open).map(|i| from + i) {
        out.push_str(clip(html, from, i));
        let end = lower[i..].find(&close).map_or(lower.len(), |c| i + c);
        from = lower[end..].find('>').map_or(lower.len(), |g| end + g + 1);
    }
    out.push_str(clip(html, from, html.len()));
    out
}

/// The `(offset, tag text)` of every `<name ...>` start tag, in document order. An empty `name`
/// matches every tag.
pub fn start_tags<'a>(html: &'a str, name: &str) -> Vec<(usize, &'a str)> {
    let html = capped(html);
    let lower = html.to_ascii_lowercase();
    let pat = format!("<{name}");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = lower[from..].find(&pat).map(|i| from + i) {
        from = i + pat.len();
        let boundary = matches!(
            lower.as_bytes().get(from),
            Some(b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/')
        );
        if !name.is_empty() && !boundary {
            continue;
        }
        let Some(close) = lower[i..].find('>').map(|c| i + c + 1) else {
            break;
        };
        out.push((i, &html[i..close]));
        if out.len() >= MAX_TAGS {
            break;
        }
        from = close;
    }
    out
}

/// One attribute of a start tag, unquoted values excluded.
pub fn attr(tag: &str, name: &str) -> Option<String> {
    attr_in(tag, name)
}

/// The lowercase element name of a start tag: `<Form x>` gives `form`.
pub fn tag_name(tag: &str) -> String {
    tag.trim_start_matches('<')
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect::<String>()
        .to_ascii_lowercase()
}

/// One `<a href>` element of a page.
pub struct Anchor {
    /// The href as written, trimmed.
    pub href: String,
    /// The absolute URL it resolves to; `None` for mailto:, tel:, fragments and the like.
    pub abs: Option<String>,
    /// The link text, collapsed and cut to 200 characters.
    pub text: String,
}

/// Every `<a href>` of a page, resolved against `base`.
pub fn anchors(html: &str, base: &str) -> Vec<Anchor> {
    let html = capped(html);
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    for (at, tag) in start_tags(html, "a") {
        let Some(href) = attr(tag, "href") else {
            continue;
        };
        let href = href.trim().to_string();
        let from = at + tag.len();
        let close = lower[from..].find("</a").map_or(from + 200, |c| from + c);
        let text: String = collapse(&strip_tags(clip(html, from, close.min(from + 300))))
            .chars()
            .take(200)
            .collect();
        out.push(Anchor {
            abs: resolve(base, &href),
            href,
            text,
        });
        if out.len() >= MAX_TAGS {
            break;
        }
    }
    out
}

/// The `content` of every `<meta>` whose name or property is one of `keys` (lowercase).
pub fn meta_contents(html: &str, keys: &[&str]) -> Vec<String> {
    start_tags(html, "meta")
        .into_iter()
        .filter_map(|(_, tag)| {
            let key = attr(tag, "name")
                .or_else(|| attr(tag, "property"))?
                .to_ascii_lowercase();
            keys.contains(&key.as_str())
                .then(|| attr(tag, "content").unwrap_or_default())
        })
        .collect()
}

/// Whether a body opens like an HTML document rather than the file it was asked for.
pub fn sniff_html(body: &str) -> bool {
    let head: String = body
        .trim_start()
        .chars()
        .take(512)
        .collect::<String>()
        .to_ascii_lowercase();
    head.starts_with("<!doctype html") || head.starts_with("<html")
}

/// The lowercase path of a URL, without query or fragment and without a trailing slash ("/" for
/// the root).
pub fn path_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path = match rest.find('/') {
        Some(i) => &rest[i..],
        None => "/",
    };
    let path = path.split(['?', '#']).next().unwrap_or("/");
    let mut p = path.to_ascii_lowercase();
    while p.len() > 1 && p.ends_with('/') {
        p.pop();
    }
    if p.is_empty() {
        p.push('/');
    }
    p
}

/// The first path segment of a lowercase path: `/blog/x` gives `blog`, `/` gives `""`.
pub fn first_segment(path: &str) -> &str {
    path.trim_start_matches('/').split('/').next().unwrap_or("")
}

fn skip_ws(bytes: &[u8], at: &mut usize) {
    while *at < bytes.len() && bytes[*at].is_ascii_whitespace() {
        *at += 1;
    }
}

/// The JSON string starting at `at` (an opening quote): its raw contents and the index after the
/// closing quote.
fn read_string(raw: &str, at: usize) -> Option<(String, usize)> {
    let bytes = raw.as_bytes();
    let mut i = at + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return Some((clip(raw, at + 1, i).chars().take(2000).collect(), i + 1)),
            _ => i += 1,
        }
    }
    None
}

/// The string values under each `"key"` of a JSON-LD body: `"key": "v"` or `"key": ["a", "b"]`.
/// Non-string values are skipped. Bounded.
pub fn json_strings(raw: &str, key: &str) -> Vec<String> {
    let raw = capped(raw);
    let bytes = raw.as_bytes();
    let pat = format!("\"{key}\"");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = raw[from..].find(&pat).map(|i| from + i) {
        let mut at = i + pat.len();
        from = at;
        skip_ws(bytes, &mut at);
        if bytes.get(at) != Some(&b':') {
            continue;
        }
        at += 1;
        skip_ws(bytes, &mut at);
        match bytes.get(at) {
            Some(b'"') => out.extend(read_string(raw, at).map(|(s, _)| s)),
            Some(b'[') => {
                let mut p = at + 1;
                loop {
                    while p < bytes.len() && (bytes[p].is_ascii_whitespace() || bytes[p] == b',') {
                        p += 1;
                    }
                    if bytes.get(p) != Some(&b'"') {
                        break;
                    }
                    let Some((s, end)) = read_string(raw, p) else {
                        break;
                    };
                    out.push(s);
                    p = end;
                }
            }
            _ => {}
        }
        if out.len() >= 200 {
            break;
        }
    }
    out
}

/// Whether a JSON-LD body has a key anywhere in it.
pub fn json_has(raw: &str, key: &str) -> bool {
    raw.contains(&format!("\"{key}\""))
}

/// Whether `robots` disallows the site root for `agent`, falling back to `*` as crawlers do.
pub fn disallows_root(robots: &str, agent: &str) -> bool {
    !Robots::parse_for(robots, agent).allows("/")
}

/// Whether a probe or crawl status says the page or link is broken. Refusals (401, 403, 429) and
/// failed requests (0) are not broken: they say nothing about the site.
pub fn broken(status: u16) -> bool {
    (400..600).contains(&status) && !matches!(status, 401 | 403 | 429)
}

/// Whether a page links, on `host`, to a path `is_slug` accepts.
pub fn links_to(f: &PageFacts, host: &str, is_slug: impl Fn(&str) -> bool) -> bool {
    f.anchors
        .iter()
        .filter_map(|a| a.abs.as_deref())
        .any(|u| host_of(u) == host && is_slug(path_of(u).as_str()))
}

/// Where a site-wide page (about, contact, privacy...) stands, as far as the audit can see.
pub enum Presence {
    /// A page of the crawl is that page.
    Crawled,
    /// The crawl did not fetch it, but a page of the site links to it.
    Linked,
    /// The internal link probe got a 4xx or 5xx for it.
    Broken(u16),
    /// Nothing on the site points at it.
    Missing,
}

/// Presence of a page whose path `is_slug` accepts, or whose facts `by_content` accepts.
pub fn presence(
    inputs: &SiteInputs,
    facts: &[PageFacts],
    is_slug: impl Fn(&str) -> bool,
    by_content: impl Fn(&PageFacts) -> bool,
) -> Presence {
    if facts
        .iter()
        .any(|f| is_slug(f.path.as_str()) || by_content(f))
    {
        return Presence::Crawled;
    }
    if let Some(t) = inputs
        .link_targets
        .iter()
        .find(|t| broken(t.status) && is_slug(path_of(&t.url).as_str()))
    {
        return Presence::Broken(t.status);
    }
    let host = host_of(&inputs.start_url);
    if facts.iter().any(|f| links_to(f, &host, &is_slug)) {
        Presence::Linked
    } else {
        Presence::Missing
    }
}

/// The first OK page at a path `is_slug` accepts, or whose facts `by_content` accepts.
pub fn page_for<'f, 'a>(
    facts: &'f [PageFacts<'a>],
    is_slug: impl Fn(&str) -> bool,
    by_content: impl Fn(&PageFacts) -> bool,
) -> Option<&'f PageFacts<'a>> {
    facts
        .iter()
        .find(|f| f.ok() && (is_slug(f.path.as_str()) || by_content(f)))
}

/// What the rules know about one crawled page, read once.
pub struct PageFacts<'a> {
    pub page: &'a CrawledPage,
    /// Lowercase path without query, trailing slash removed.
    pub path: String,
    pub anchors: Vec<Anchor>,
    /// Every JSON-LD `@type` value on the page.
    pub types: Vec<String>,
    /// The raw JSON-LD blocks.
    pub json: Vec<&'a str>,
    /// The visible text of the HTML.
    pub text: String,
    /// Visible words in `text`.
    pub words: usize,
    /// A content page: a content path, a content schema type, or a published date.
    pub content: bool,
}

impl<'a> PageFacts<'a> {
    pub fn new(page: &'a CrawledPage) -> Self {
        let path = path_of(&page.url);
        let json: Vec<&'a str> = page
            .analysis
            .json_ld
            .iter()
            .map(|b| b.raw.as_str())
            .collect();
        let types: Vec<String> = json.iter().flat_map(|r| json_strings(r, "@type")).collect();
        let text = visible_text(&page.html);
        let content = is_ok(page)
            && (CONTENT_SEGMENTS.contains(&first_segment(&path))
                || types.iter().any(|t| CONTENT_TYPES.contains(&t.as_str()))
                || page.analysis.published_date.is_some());
        Self {
            page,
            anchors: anchors(&page.html, &page.url),
            words: text.split_whitespace().count(),
            text,
            path,
            types,
            json,
            content,
        }
    }

    /// Whether the page answered 2xx.
    pub fn ok(&self) -> bool {
        is_ok(self.page)
    }

    /// Whether any JSON-LD `@type` on the page is one of `names`.
    pub fn has_type(&self, names: &[&str]) -> bool {
        self.types.iter().any(|t| names.contains(&t.as_str()))
    }

    /// Whether any JSON-LD block on the page has `key`.
    pub fn has_key(&self, key: &str) -> bool {
        self.json.iter().any(|r| json_has(r, key))
    }

    /// The string values under `key` across the page's JSON-LD.
    pub fn json_values(&self, key: &str) -> Vec<String> {
        self.json
            .iter()
            .flat_map(|r| json_strings(r, key))
            .collect()
    }

    /// The HTML, lowercased (bounded).
    pub fn lower(&self) -> String {
        capped(&self.page.html).to_ascii_lowercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_tags_and_json_read_safely() {
        assert_eq!(path_of("https://x.test/Blog/Post-1/?a=b"), "/blog/post-1");
        assert_eq!(path_of("https://x.test"), "/");
        assert_eq!(first_segment("/blog/x"), "blog");
        let tags = start_tags("<a href=\"/x\">y</a><abbr>z</abbr>", "a");
        assert_eq!(tags.len(), 1);
        assert_eq!(attr(tags[0].1, "href").as_deref(), Some("/x"));
        let raw = r#"{"@type": ["Article", "WebPage"], "headline": "Hi \"there\""}"#;
        assert_eq!(json_strings(raw, "@type"), vec!["Article", "WebPage"]);
        assert_eq!(json_strings(raw, "headline"), vec!["Hi \\\"there\\\""]);
        assert_eq!(clip("héllo", 0, 2), "h");
    }

    #[test]
    fn visible_text_drops_scripts_and_tags() {
        let html = "<p>Hello <b>there</b></p><script>var x = 1;</script>";
        assert_eq!(visible_text(html), "Hello there");
    }
}
