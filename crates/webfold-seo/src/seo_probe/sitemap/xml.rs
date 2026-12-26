//! A small, strict XML reader for sitemap documents. It checks well-formedness (balanced tags,
//! one root, valid entity escapes, quoted attributes), then reads the sitemap structure.
//!
//! Element names are matched on their local part, so `image:loc` and `xhtml:link` resolve to
//! `loc` and `link`. Only direct children of a `url` (or `sitemap`) count as its fields, so an
//! `image:loc` inside a `url` never counts as that entry's `loc`.
//!
//! Errors are strings that say what failed and the line where it failed.

use crate::crawl_plan::host_of;

/// The structure of one well-formed sitemap document.
#[derive(Debug, Clone, Default)]
pub(super) struct ParsedSitemap {
    /// True for `sitemapindex`, false for `urlset`.
    pub is_index: bool,
    /// The `xmlns` value of the root element, when present.
    pub namespace: Option<String>,
    /// Every namespace the root element declares: (prefix, URI); the default namespace has an
    /// empty prefix. A prefixed declaration (`xmlns:news="..."`) is the document's claim to carry
    /// that extension, read apart from the entries (Orca item 782 review).
    pub namespaces: Vec<(String, String)>,
    /// True when the document starts with an `<?xml ... ?>` declaration.
    pub has_xml_declaration: bool,
    /// One entry per `url` of a `urlset`. Empty for an index.
    pub urls: Vec<RawUrl>,
    /// The `loc` of each `sitemap` of an index. Empty for a `urlset`.
    pub children: Vec<String>,
}

/// The fields of one `url` element, as written. Dates and URLs are checked by the caller.
#[derive(Debug, Clone, Default)]
pub(super) struct RawUrl {
    pub loc: String,
    /// Trimmed `lastmod` text; `None` when absent or empty.
    pub lastmod: Option<String>,
    pub changefreq: Option<String>,
    pub priority: Option<String>,
    /// Number of direct `image` children.
    pub image_count: usize,
    /// `(hreflang, href)` of each `link rel="alternate"` child.
    pub hreflang: Vec<(String, String)>,
    /// The direct `news:news` child (the Google News sitemap extension), when present. An
    /// element that carries no readable field is still `Some`, so the caller can tell an
    /// empty tag (which misses the required news elements) from no tag at all.
    pub news: Option<RawNews>,
}

/// The `news:news` fields of one `url` entry, as written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct RawNews {
    /// `news:publication/news:name` text.
    pub publication_name: Option<String>,
    /// `news:publication/news:language` text.
    pub publication_language: Option<String>,
    /// `news:publication_date` text.
    pub publication_date: Option<String>,
    /// `news:title` text.
    pub title: Option<String>,
}

/// Parse and check one sitemap document.
pub(super) fn parse(src: &str) -> Result<ParsedSitemap, String> {
    let mut parser = Parser {
        src,
        pos: 0,
        els: Vec::new(),
        stack: Vec::new(),
        root: None,
        has_decl: false,
    };
    parser
        .run()
        .map_err(|e| format!("{e} (line {})", line_of(src, parser.pos)))?;
    parser.finish()
}

fn line_of(src: &str, pos: usize) -> usize {
    src.get(..pos.min(src.len()))
        .map_or(1, |head| head.matches('\n').count() + 1)
}

/// One parsed element. `children` indexes into `Parser::els`.
#[derive(Debug)]
struct El {
    /// Name as written, prefix included.
    raw: String,
    /// Local name, the part after the last `:`.
    name: String,
    /// Attributes as written, values decoded.
    attrs: Vec<(String, String)>,
    /// Non-whitespace text directly inside the element, decoded and concatenated.
    text: String,
    children: Vec<usize>,
}

struct Parser<'s> {
    src: &'s str,
    /// Byte offset of the next unread input, for error positions.
    pos: usize,
    els: Vec<El>,
    stack: Vec<usize>,
    root: Option<usize>,
    has_decl: bool,
}

impl<'s> Parser<'s> {
    fn run(&mut self) -> Result<(), String> {
        let src = self.src;
        let mut rest = src.strip_prefix('\u{feff}').unwrap_or(src);
        self.pos = src.len() - rest.len();
        if let Some(after) = rest.strip_prefix("<?xml") {
            if after.starts_with(|c: char| c.is_whitespace() || c == '?') {
                self.has_decl = true;
                let end = after.find("?>").ok_or("unterminated XML declaration")?;
                self.advance(rest, 5 + end + 2);
                rest = self.rest();
            }
        }
        while !rest.is_empty() {
            let used = self.step(rest)?;
            self.advance(rest, used);
            rest = self.rest();
        }
        Ok(())
    }

    fn rest(&self) -> &'s str {
        self.src.get(self.pos..).unwrap_or("")
    }

    /// Move `pos` forward by `used` bytes of `rest`. `used` is always a char boundary because
    /// every delimiter the parser searches for is ASCII.
    fn advance(&mut self, rest: &str, used: usize) {
        let used = used.min(rest.len());
        self.pos += used;
    }

    /// Consume one construct at the start of `rest` and return its byte length.
    fn step(&mut self, rest: &str) -> Result<usize, String> {
        if rest.starts_with("<!--") {
            let end = rest[4..].find("-->").ok_or("unterminated comment")?;
            Ok(4 + end + 3)
        } else if let Some(body) = rest.strip_prefix("<![CDATA[") {
            let end = body.find("]]>").ok_or("unterminated CDATA section")?;
            self.text(&body[..end], false)?;
            Ok(9 + end + 3)
        } else if rest.starts_with("<?") {
            let end = rest[2..]
                .find("?>")
                .ok_or("unterminated processing instruction")?;
            let target = rest[2..2 + end]
                .split(|c: char| c.is_whitespace())
                .next()
                .unwrap_or("");
            if target.eq_ignore_ascii_case("xml") {
                return Err("XML declaration is not at the start of the document".into());
            }
            Ok(2 + end + 2)
        } else if rest.starts_with("<!") {
            // DOCTYPE: skip it, including an internal subset in square brackets.
            let end = match rest.find('[') {
                Some(open) if rest.find('>').is_some_and(|gt| gt > open) => {
                    rest[open..].find("]>").map(|c| open + c + 2)
                }
                _ => rest.find('>').map(|gt| gt + 1),
            };
            end.ok_or_else(|| "unterminated markup declaration".to_string())
        } else if let Some(body) = rest.strip_prefix("</") {
            let end = body.find('>').ok_or("unterminated closing tag")?;
            self.close(body[..end].trim())?;
            Ok(2 + end + 1)
        } else if rest.starts_with('<') {
            self.start_tag(rest)
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            self.text(&rest[..end], true)?;
            Ok(end)
        }
    }

    fn start_tag(&mut self, rest: &str) -> Result<usize, String> {
        let body = &rest[1..];
        let name_end = body
            .find(|c: char| c.is_whitespace() || c == '/' || c == '>')
            .unwrap_or(body.len());
        let raw = &body[..name_end];
        if !valid_name(raw) {
            return Err(format!("invalid element name '{raw}' after '<'"));
        }
        let mut cur = &body[name_end..];
        let mut attrs: Vec<(String, String)> = Vec::new();
        let self_closing;
        loop {
            cur = cur.trim_start();
            if let Some(after) = cur.strip_prefix("/>") {
                cur = after;
                self_closing = true;
                break;
            }
            if let Some(after) = cur.strip_prefix('>') {
                cur = after;
                self_closing = false;
                break;
            }
            if cur.is_empty() {
                return Err(format!("unterminated start tag <{raw}"));
            }
            let eq = cur
                .find('=')
                .ok_or_else(|| format!("attribute without a value in <{raw}>"))?;
            let attr = cur[..eq].trim();
            if !valid_name(attr) {
                return Err(format!("invalid attribute name '{attr}' in <{raw}>"));
            }
            let value_part = cur[eq + 1..].trim_start();
            let quote = match value_part.chars().next() {
                Some(q @ ('"' | '\'')) => q,
                _ => return Err(format!("attribute '{attr}' in <{raw}> is not quoted")),
            };
            let inner = &value_part[1..];
            let close = inner
                .find(quote)
                .ok_or_else(|| format!("unterminated value for attribute '{attr}'"))?;
            let value = &inner[..close];
            if value.contains('<') {
                return Err(format!("'<' inside the value of attribute '{attr}'"));
            }
            if attrs.iter().any(|(k, _)| k == attr) {
                return Err(format!("duplicate attribute '{attr}' in <{raw}>"));
            }
            attrs.push((attr.to_string(), decode_entities(value)?));
            cur = &inner[close + 1..];
        }
        let used = rest.len() - cur.len();
        self.open(raw, attrs, self_closing)?;
        Ok(used)
    }

    fn open(
        &mut self,
        raw: &str,
        attrs: Vec<(String, String)>,
        self_closing: bool,
    ) -> Result<(), String> {
        let idx = self.els.len();
        self.els.push(El {
            raw: raw.to_string(),
            name: local_name(raw).to_string(),
            attrs,
            text: String::new(),
            children: Vec::new(),
        });
        match self.stack.last().copied() {
            Some(parent) => self.els[parent].children.push(idx),
            None => {
                if self.root.is_some() {
                    return Err("more than one root element".into());
                }
                self.root = Some(idx);
            }
        }
        if !self_closing {
            self.stack.push(idx);
        }
        Ok(())
    }

    fn close(&mut self, raw: &str) -> Result<(), String> {
        let top = self
            .stack
            .pop()
            .ok_or_else(|| format!("closing tag </{raw}> has no open element"))?;
        if self.els[top].raw != raw {
            return Err(format!(
                "mismatched tag: <{}> is closed by </{raw}>",
                self.els[top].raw
            ));
        }
        Ok(())
    }

    fn text(&mut self, raw: &str, decode: bool) -> Result<(), String> {
        if raw.trim().is_empty() {
            return Ok(());
        }
        let Some(&top) = self.stack.last() else {
            return Err("text outside the root element".into());
        };
        let value = if decode {
            decode_entities(raw)?
        } else {
            raw.to_string()
        };
        self.els[top].text.push_str(&value);
        Ok(())
    }

    /// Check the root element and collect the sitemap fields.
    fn finish(self) -> Result<ParsedSitemap, String> {
        if let Some(open) = self.stack.last() {
            return Err(format!("unclosed element <{}>", self.els[*open].raw));
        }
        let root = self.root.ok_or("the document has no root element")?;
        let root_el = &self.els[root];
        let is_index = match root_el.name.as_str() {
            "urlset" => false,
            "sitemapindex" => true,
            other => {
                return Err(format!(
                    "root element <{other}> is not urlset or sitemapindex"
                ))
            }
        };
        let namespaces: Vec<(String, String)> = root_el
            .attrs
            .iter()
            .filter_map(|(name, value)| {
                if name == "xmlns" {
                    Some((String::new(), value.clone()))
                } else {
                    name.strip_prefix("xmlns:")
                        .map(|p| (p.to_string(), value.clone()))
                }
            })
            .collect();
        let mut out = ParsedSitemap {
            is_index,
            namespace: attr_value(&root_el.attrs, "xmlns").map(str::to_string),
            namespaces,
            has_xml_declaration: self.has_decl,
            ..Default::default()
        };
        let wanted = if is_index { "sitemap" } else { "url" };
        let mut n = 0usize;
        for &child in &root_el.children {
            let el = &self.els[child];
            if el.name != wanted {
                continue;
            }
            n += 1;
            let loc = single_loc(&self.els, el, n)?;
            if is_index {
                out.children.push(loc);
            } else {
                out.urls.push(read_url(&self.els, el, loc));
            }
        }
        Ok(out)
    }
}

/// The one `loc` child of a `url` or `sitemap` entry, checked to be an absolute http(s) URL.
fn single_loc(els: &[El], entry: &El, n: usize) -> Result<String, String> {
    let locs: Vec<&El> = entry
        .children
        .iter()
        .map(|&c| &els[c])
        .filter(|c| c.name == "loc")
        .collect();
    let [loc] = locs.as_slice() else {
        return Err(format!(
            "entry {n} has {} <loc> elements, expected exactly one",
            locs.len()
        ));
    };
    let text = loc.text.trim().to_string();
    if !absolute_http(&text) {
        return Err(format!(
            "entry {n} has a <loc> that is not an absolute http(s) URL: '{text}'"
        ));
    }
    Ok(text)
}

fn read_url(els: &[El], entry: &El, loc: String) -> RawUrl {
    let child_text = |name: &str| {
        entry
            .children
            .iter()
            .map(|&c| &els[c])
            .find(|c| c.name == name)
            .map(|c| c.text.trim().to_string())
            .filter(|t| !t.is_empty())
    };
    let hreflang = entry
        .children
        .iter()
        .map(|&c| &els[c])
        .filter(|c| c.name == "link")
        .filter(|c| {
            attr_value(&c.attrs, "rel").is_some_and(|r| r.eq_ignore_ascii_case("alternate"))
        })
        .filter_map(|c| {
            Some((
                attr_value(&c.attrs, "hreflang")?.to_string(),
                attr_value(&c.attrs, "href")?.to_string(),
            ))
        })
        .collect();
    // The Google News extension: a direct `news` child of the entry. Its fields are read by
    // local name, so `news:publication/news:name` is `name` inside `publication`.
    let news = entry
        .children
        .iter()
        .map(|&c| &els[c])
        .find(|c| c.name == "news")
        .map(|n| {
            let field = |el: &El, name: &str| {
                el.children
                    .iter()
                    .map(|&c| &els[c])
                    .find(|c| c.name == name)
                    .map(|c| c.text.trim().to_string())
                    .filter(|t| !t.is_empty())
            };
            let publication = n
                .children
                .iter()
                .map(|&c| &els[c])
                .find(|c| c.name == "publication");
            RawNews {
                publication_name: publication.and_then(|p| field(p, "name")),
                publication_language: publication.and_then(|p| field(p, "language")),
                publication_date: field(n, "publication_date"),
                title: field(n, "title"),
            }
        });
    RawUrl {
        loc,
        lastmod: child_text("lastmod"),
        changefreq: child_text("changefreq"),
        priority: child_text("priority"),
        image_count: entry
            .children
            .iter()
            .filter(|&&c| els[c].name == "image")
            .count(),
        hreflang,
        news,
    }
}

/// Attribute value by local name (so `xhtml:href` also matches `href`).
fn attr_value<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| local_name(k) == name)
        .map(|(_, v)| v.as_str())
}

fn local_name(raw: &str) -> &str {
    raw.rsplit(':').next().unwrap_or(raw)
}

fn valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_alphabetic() || c == '_' || c == ':' => {}
        _ => return false,
    }
    chars.all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ':'))
}

fn absolute_http(loc: &str) -> bool {
    let lower = loc.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://"))
        && !loc.chars().any(char::is_whitespace)
        && !host_of(loc).is_empty()
}

/// Decode the five predefined entities and numeric references. A bare `&` is an error.
fn decode_entities(s: &str) -> Result<String, String> {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        let semi = after
            .find(';')
            .ok_or("unescaped '&' in text (write &amp; for a literal ampersand)")?;
        let name = &after[..semi];
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '#') {
            return Err("unescaped '&' in text (write &amp; for a literal ampersand)".into());
        }
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => name
                .strip_prefix("#x")
                .or_else(|| name.strip_prefix("#X"))
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| name.strip_prefix('#').and_then(|d| d.parse::<u32>().ok()))
                .and_then(char::from_u32),
        };
        let ch = ch.ok_or_else(|| format!("unknown or invalid entity '&{name};'"))?;
        out.push(ch);
        rest = &after[semi + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const URLSET: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!-- generated -->
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"
        xmlns:image="http://www.google.com/schemas/sitemap-image/1.1"
        xmlns:xhtml="http://www.w3.org/1999/xhtml">
  <url>
    <loc>https://ex.test/a?x=1&amp;y=2</loc>
    <lastmod>2024-01-02</lastmod>
    <image:image><image:loc>https://ex.test/i.png</image:loc></image:image>
    <xhtml:link rel="alternate" hreflang="de" href="https://ex.test/de/a"/>
  </url>
  <url><loc><![CDATA[https://ex.test/b]]></loc></url>
</urlset>"#;

    #[test]
    fn well_formed_urlset_is_read() {
        let p = parse(URLSET).expect("well formed");
        assert!(!p.is_index && p.has_xml_declaration);
        assert_eq!(
            p.namespace.as_deref(),
            Some("http://www.sitemaps.org/schemas/sitemap/0.9")
        );
        assert_eq!(p.urls.len(), 2);
        assert_eq!(p.urls[0].loc, "https://ex.test/a?x=1&y=2");
        assert_eq!(p.urls[0].lastmod.as_deref(), Some("2024-01-02"));
        assert_eq!(p.urls[0].image_count, 1);
        assert_eq!(
            p.urls[0].hreflang,
            vec![("de".to_string(), "https://ex.test/de/a".to_string())]
        );
        assert_eq!(p.urls[1].loc, "https://ex.test/b");
    }

    /// The news extension as the source suite's tests write it (`test_news_sitemap_check.py`
    /// `news_xml`/`entry`): one full entry, one that carries only a date, and one plain URL.
    const NEWS_URLSET: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9"
        xmlns:news="http://www.google.com/schemas/sitemap-news/0.9">
  <url>
    <loc>https://ex.test/news/a</loc>
    <lastmod>2024-05-01T10:00:00Z</lastmod>
    <news:news>
      <news:publication>
        <news:name>Example News</news:name>
        <news:language>en</news:language>
      </news:publication>
      <news:publication_date>2024-05-01T09:30:00Z</news:publication_date>
      <news:title>Something happened today</news:title>
    </news:news>
  </url>
  <url>
    <loc>https://ex.test/news/partial</loc>
    <news:news><news:publication_date>2024-05-01</news:publication_date></news:news>
  </url>
  <url><loc>https://ex.test/news/plain</loc><lastmod>2024-05-01</lastmod></url>
</urlset>"#;

    #[test]
    fn news_extension_is_read() {
        let p = parse(NEWS_URLSET).expect("well formed");
        assert_eq!(p.urls.len(), 3);
        let full = p.urls[0].news.as_ref().expect("news on the first entry");
        assert_eq!(full.publication_name.as_deref(), Some("Example News"));
        assert_eq!(full.publication_language.as_deref(), Some("en"));
        assert_eq!(
            full.publication_date.as_deref(),
            Some("2024-05-01T09:30:00Z")
        );
        assert_eq!(full.title.as_deref(), Some("Something happened today"));
        // An empty tag is still news: it misses the required elements, which is a finding the
        // rules make; a plain entry is not.
        let partial = p.urls[1]
            .news
            .as_ref()
            .expect("empty news tag is still news");
        assert_eq!(partial.publication_date.as_deref(), Some("2024-05-01"));
        assert_eq!(partial.publication_name, None);
        assert_eq!(partial.title, None);
        assert!(p.urls[2].news.is_none());
    }

    /// The news namespace declaration is the document's claim to be a news sitemap and is kept
    /// apart from the entries: a document that declares it and carries no `news:news` element
    /// reads as news here, so the rules can report the missing elements (Orca item 782 review).
    #[test]
    fn the_news_namespace_declaration_is_kept_apart_from_the_entries() {
        let p = parse(NEWS_URLSET).expect("well formed");
        assert!(p.namespaces.contains(&(
            String::new(),
            "http://www.sitemaps.org/schemas/sitemap/0.9".to_string()
        )));
        assert!(p
            .namespaces
            .contains(&("news".to_string(), super::super::NEWS_NAMESPACE.to_string())));
        let declared_only = "<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" \
            xmlns:news=\"http://www.google.com/schemas/sitemap-news/0.9\">\
            <url><loc>https://ex.test/a</loc><lastmod>2024-05-01</lastmod></url>\
            <url><loc>https://ex.test/b</loc></url></urlset>";
        let p = parse(declared_only).expect("well formed");
        assert_eq!(
            p.namespaces
                .iter()
                .map(|(prefix, _)| prefix.as_str())
                .collect::<Vec<_>>(),
            ["", "news"]
        );
        assert!(
            p.urls.iter().all(|u| u.news.is_none()),
            "no entry carries the extension"
        );
        let plain = parse("<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\"><url><loc>https://ex.test/</loc></url></urlset>")
            .expect("well formed");
        assert_eq!(plain.namespaces.len(), 1);
        // a different spelling of the namespace is not the Google News extension
        let other = parse("<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" xmlns:n=\"http://example.com/sitemap-news/0.9\"><url><loc>https://ex.test/</loc></url></urlset>")
            .expect("well formed");
        assert!(!other
            .namespaces
            .iter()
            .any(|(_, uri)| uri == super::super::NEWS_NAMESPACE));
    }

    #[test]
    fn news_fields_are_direct_children_only() {
        // An image title is not a news title, and a news tag nested in an image is not read.
        let mixed = "<urlset xmlns:news=\"http://www.google.com/schemas/sitemap-news/0.9\" \
            xmlns:image=\"http://www.google.com/schemas/sitemap-image/1.1\">\
            <url><loc>https://ex.test/x</loc>\
            <image:image><image:title>Picture</image:title>\
            <news:news><news:title>Nested</news:title></news:news></image:image>\
            </url></urlset>";
        let p = parse(mixed).expect("well formed");
        assert!(p.urls[0].news.is_none());
        assert_eq!(p.urls[0].image_count, 1);
        // Whitespace-only text is absent, and a CDATA title is read.
        let cdata = "<urlset xmlns:news=\"http://www.google.com/schemas/sitemap-news/0.9\">\
            <url><loc>https://ex.test/x</loc><news:news><news:name>  </news:name>\
            <news:title><![CDATA[Lead story & more]]></news:title></news:news></url></urlset>";
        let p = parse(cdata).expect("well formed");
        let news = p.urls[0].news.as_ref().expect("news");
        assert_eq!(news.publication_name, None);
        assert_eq!(news.title.as_deref(), Some("Lead story & more"));
    }

    #[test]
    fn bom_and_index_are_read() {
        let src = "\u{feff}<sitemapindex><sitemap><loc>https://ex.test/1.xml</loc></sitemap></sitemapindex>";
        let p = parse(src).expect("well formed");
        assert!(p.is_index && !p.has_xml_declaration);
        assert_eq!(p.children, vec!["https://ex.test/1.xml"]);
        assert!(p.urls.is_empty());
    }

    #[test]
    fn errors_name_the_problem() {
        let unclosed = "<urlset><url><loc>https://ex.test/</loc></urlset>";
        assert!(parse(unclosed).unwrap_err().contains("mismatched"));
        let open = "<urlset><url><loc>https://ex.test/</loc></url>";
        assert!(parse(open).unwrap_err().contains("unclosed"));
        let bare_amp = "<urlset><url><loc>https://ex.test/?a=1&b=2</loc></url></urlset>";
        assert!(parse(bare_amp).unwrap_err().contains("unescaped '&'"));
        let no_loc = "<urlset><url><changefreq>daily</changefreq></url></urlset>";
        assert!(parse(no_loc).unwrap_err().contains("0 <loc>"));
        let two_loc =
            "<urlset><url><loc>https://ex.test/</loc><loc>https://ex.test/2</loc></url></urlset>";
        assert!(parse(two_loc).unwrap_err().contains("2 <loc>"));
        let relative = "<urlset><url><loc>/about</loc></url></urlset>";
        assert!(parse(relative).unwrap_err().contains("absolute http"));
        let wrong_root = "<html><body/></html>";
        assert!(parse(wrong_root).unwrap_err().contains("not urlset"));
        assert!(parse("").unwrap_err().contains("no root"));
        assert!(parse("<urlset/>trailing text")
            .unwrap_err()
            .contains("outside"));
        let two_roots = "<urlset/><urlset/>";
        assert!(parse(two_roots).unwrap_err().contains("more than one root"));
        let late_decl = "<urlset/><?xml version=\"1.0\"?>";
        assert!(parse(late_decl).is_err());
    }

    #[test]
    fn image_loc_is_not_the_entry_loc() {
        let src = "<urlset><url><image:image xmlns:image=\"x\"><image:loc>https://ex.test/i</image:loc></image:image><loc>https://ex.test/p</loc></url></urlset>";
        let p = parse(src).expect("well formed");
        assert_eq!(p.urls[0].loc, "https://ex.test/p");
    }

    #[test]
    fn unknown_entity_is_an_error() {
        let src = "<urlset><url><loc>https://ex.test/&nbsp;</loc></url></urlset>";
        assert!(parse(src).unwrap_err().contains("&nbsp;"));
    }
}
