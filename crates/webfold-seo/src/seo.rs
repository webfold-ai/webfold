//! **seo.rs — structured SEO extraction** — zero new deps, pure std.
//!
//! After `to_blocks` / `render`, pass the markdown through these extractors
//! to get structured SEO signals without a third-party API:
//!
//! - `<title>`, meta description, og:*/twitter:* tags
//! - Headings (h1–h6) as a tree
//! - Word count, internal/external link counts
//! - Schema.org JSON-LD (all types)
//! - Emails, phone numbers, social handles
//! - Canonical URL, hreflang, robots meta
//!
//! Used by the MCP server (`mcp.rs`) to power the `seo_analyze` tool.

use std::collections::HashMap;

// ─────────────────────────────────────────────────────────────────────────────
// Output types
// ─────────────────────────────────────────────────────────────────────────────

/// The full structured SEO breakdown of one page.
#[derive(Debug, Clone, Default)]
pub struct SeoAnalysis {
    /// Raw URL as fetched.
    pub url: String,
    /// Resolved final URL (after redirects).
    pub resolved_url: String,
    /// `<title>` content.
    pub title: String,
    /// Meta description.
    pub meta_description: String,
    /// All heading tags in document order.
    pub headings: Vec<Heading>,
    /// OpenGraph tags.
    pub og: HashMap<String, String>,
    /// Twitter Card tags.
    pub twitter: HashMap<String, String>,
    /// Schema.org JSON-LD blocks.
    pub json_ld: Vec<JsonLdBlock>,
    /// Robots meta content.
    pub robots: Option<String>,
    /// Canonical href, if present.
    pub canonical: Option<String>,
    /// hreflang entries: (hreflang code, href URL).
    pub hreflang: Vec<(String, String)>,
    /// Word count of the rendered content.
    pub word_count: usize,
    /// Number of internal links (same-origin).
    pub internal_links: usize,
    /// Number of external links.
    pub external_links: usize,
    /// Extracted emails.
    pub emails: Vec<String>,
    /// Extracted phone numbers.
    pub phones: Vec<String>,
    /// Social handles found in text/attributes.
    pub social_handles: SocialHandles,
    /// Structured data quality signals.
    pub signals: Vec<SeoSignal>,
    /// Article author extracted from meta or JSON-LD.
    pub author: Option<String>,
    /// Published date extracted from meta or JSON-LD (ISO-8601 if parseable).
    pub published_date: Option<String>,
    /// Site name from og:site_name or meta.
    pub site_name: Option<String>,
    /// Favicon href resolved to absolute URL.
    pub favicon: Option<String>,
    /// All links with text — internal first, then external.
    pub links: Vec<Link>,
    /// `lang` attribute of the `<html>` element.
    pub lang: Option<String>,
}

/// One link with text and href.
#[derive(Debug, Clone)]
pub struct Link {
    /// The link href (may be relative or absolute).
    pub href: String,
    /// The link text content.
    pub text: String,
    /// Whether the link is internal (same origin) or external.
    pub internal: bool,
}

/// One heading in document order.
#[derive(Debug, Clone)]
pub struct Heading {
    pub level: u8, // 1–6
    pub text: String,
}

/// One JSON-LD block.
#[derive(Debug, Clone)]
pub struct JsonLdBlock {
    /// The `@type` field, first seen.
    pub type_name: String,
    /// Raw JSON string.
    pub raw: String,
}

/// Social handles extracted from text and link attributes.
#[derive(Debug, Clone, Default)]
pub struct SocialHandles {
    pub twitter: Vec<String>,
    pub github: Vec<String>,
    pub linkedin: Vec<String>,
    pub facebook: Vec<String>,
    pub instagram: Vec<String>,
    pub youtube: Vec<String>,
    pub tiktok: Vec<String>,
}

/// A discrete SEO quality signal.
#[derive(Debug, Clone)]
pub struct SeoSignal {
    pub severity: SignalSeverity,
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalSeverity {
    Pass,
    Warn,
    Fail,
}

// ─────────────────────────────────────────────────────────────────────────────
// Main entry point
// ─────────────────────────────────────────────────────────────────────────────

/// Analyse one page's rendered markdown + the original HTML (for meta tags).
/// The `resolved_url` is the final URL after redirects (may differ from input).
pub fn analyze(url: &str, resolved_url: &str, markdown: &str, html: &str) -> SeoAnalysis {
    let mut a = SeoAnalysis {
        url: url.to_string(),
        resolved_url: resolved_url.to_string(),
        ..Default::default()
    };

    // --- Meta tags (from raw HTML) ----------------------------------------
    extract_meta(url, html, &mut a);
    a.lang = first_tag_attr(html, "html", "lang");

    // --- Content analysis (from markdown) ----------------------------------
    let origin = origin_of(url);
    let lines: Vec<&str> = markdown.lines().collect();

    let mut in_heading = false;
    let mut current_heading_level: u8 = 0;
    let mut current_heading_text = String::new();
    let mut body_chars = 0usize;
    let mut internal_links = 0usize;
    let mut external_links = 0usize;
    let mut in_code_block = false;
    let mut all_links: Vec<Link> = Vec::new();
    let mut plain_buf = String::with_capacity(markdown.len());

    for line in &lines {
        let trimmed = line.trim();

        // Track code fences
        if trimmed.starts_with("```") {
            in_code_block = !in_code_block;
            continue;
        }
        if in_code_block {
            continue;
        }

        // Track plain-text: headings and body lines (skip markdown link/markdown syntax lines)
        if !trimmed.is_empty()
            && !trimmed.starts_with('[')
            && !trimmed.starts_with('<')
            && !trimmed.starts_with("![")
            && !trimmed.starts_with('*')
            && !trimmed.starts_with('-')
            && !trimmed.starts_with('>')
            && !trimmed.starts_with('#')
        {
            plain_buf.push_str(trimmed);
            plain_buf.push('\n');
        }

        // Headings
        if let Some(level) = heading_level(trimmed) {
            // flush previous heading
            if in_heading && !current_heading_text.is_empty() {
                a.headings.push(Heading {
                    level: current_heading_level,
                    text: current_heading_text.trim().to_string(),
                });
            }
            current_heading_level = level;
            current_heading_text = trimmed[level as usize + 1..].trim().to_string();
            in_heading = true;
            continue;
        } else if in_heading {
            // multi-line heading — accumulate
            current_heading_text.push(' ');
            current_heading_text.push_str(trimmed);
        }

        // Body word count (non-heading, non-link lines)
        if !trimmed.is_empty() && !trimmed.starts_with('[') && !trimmed.starts_with('<') {
            body_chars += trimmed.split_whitespace().count();
        }

        // Link counting + collection: every inline link on the line, outside code blocks.
        if !in_code_block {
            for (link_text, link_url) in markdown_links(trimmed) {
                let resolved_href = resolve_href(url, &link_url);
                let is_internal = link_url.starts_with('/') || same_origin(&origin, &link_url);
                if is_internal {
                    internal_links += 1;
                } else if link_url.starts_with("http") {
                    external_links += 1;
                }
                all_links.push(Link {
                    href: resolved_href,
                    text: link_text,
                    internal: is_internal,
                });
            }
        }
    }

    // flush last heading
    if in_heading && !current_heading_text.is_empty() {
        a.headings.push(Heading {
            level: current_heading_level,
            text: current_heading_text.trim().to_string(),
        });
    }

    a.word_count = body_chars;
    a.internal_links = internal_links;
    a.external_links = external_links;

    // Sort links: internal first, then external (stable within each group)
    let mut internal: Vec<_> = all_links.iter().filter(|l| l.internal).collect();
    let mut external: Vec<_> = all_links.iter().filter(|l| !l.internal).collect();
    internal.sort_by_key(|l| l.href.clone());
    external.sort_by_key(|l| l.href.clone());
    a.links = internal
        .into_iter()
        .cloned()
        .chain(external.into_iter().cloned())
        .collect();

    // --- PII / contact extraction ----------------------------------------
    let (emails, phones) = extract_contacts(markdown);
    a.emails = emails;
    a.phones = phones;

    // --- Social handles ----------------------------------------------------
    a.social_handles = extract_social_handles(markdown, html);

    // --- Quality signals ---------------------------------------------------
    a.signals = build_signals(&a);
    a.signals.extend(build_page_signals(&a));
    a
}

/// Resolve a possibly-relative href against a base URL.
fn resolve_href(base_url: &str, href: &str) -> String {
    // A fragment-only href is a same-page reference: it stays a fragment, never the origin.
    if href.starts_with('#') {
        return href.to_string();
    }
    // The fragment is not part of the target that is fetched or compared.
    let href = href.split('#').next().unwrap_or(href);
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    if href.starts_with("//") {
        if base_url.starts_with("https") {
            return format!("https:{}", href);
        } else {
            return format!("http:{}", href);
        }
    }
    if let Some(origin_end) = base_url.find("://") {
        if let Some(path_start) = base_url[origin_end + 3..].find('/') {
            let base_origin = &base_url[..origin_end + 3 + path_start];
            if href.starts_with('/') {
                return format!("{}{}", base_origin, &href[1..]);
            } else {
                return format!("{}{}", base_origin.trim_end_matches('/'), href);
            }
        }
    }
    href.to_string()
}

// ─────────────────────────────────────────────────────────────────────────────
// Meta extraction
// ─────────────────────────────────────────────────────────────────────────────

fn extract_meta(url: &str, html: &str, a: &mut SeoAnalysis) {
    // <title>
    if let Some(t) = tag_content(html, "title") {
        a.title = t.trim().to_string();
    }

    // Meta tags by name or property
    for (name_or_prop, content_attr) in [
        ("description", "name"),
        ("keywords", "name"),
        ("robots", "name"),
        ("author", "name"),
        ("og:title", "property"),
        ("og:description", "property"),
        ("og:image", "property"),
        ("og:url", "property"),
        ("og:type", "property"),
        ("og:site_name", "property"),
        ("twitter:card", "name"),
        ("twitter:title", "name"),
        ("twitter:description", "name"),
        ("twitter:image", "name"),
        ("twitter:site", "name"),
    ] {
        if let Some(val) = meta_content(html, name_or_prop, content_attr) {
            if name_or_prop == "description" {
                a.meta_description = val;
            } else if name_or_prop == "robots" {
                a.robots = Some(val.clone());
            } else if name_or_prop.starts_with("og:") {
                a.og.insert(name_or_prop[3..].to_string(), val);
            } else if name_or_prop.starts_with("twitter:") {
                a.twitter.insert(name_or_prop[8..].to_string(), val);
            }
        }
    }

    // Canonical
    if let Some(href) = tag_attr_value(html, "link", "rel", "canonical", "href") {
        a.canonical = Some(href);
    }

    // hreflang
    a.hreflang = hreflang_entries(html);

    // JSON-LD
    a.json_ld = extract_json_ld(html);

    // Article author (meta[name="author"] or article:author from JSON-LD)
    if a.author.is_none() {
        if let Some(val) = meta_content(html, "author", "name") {
            a.author = Some(val);
        }
    }
    // Also check JSON-LD for author
    if a.author.is_none() {
        for block in &a.json_ld {
            if let Some(author) = extract_json_ld_author(&block.raw) {
                a.author = Some(author);
                break;
            }
        }
    }

    // Published date (article:published_time meta or JSON-LD)
    if let Some(val) = meta_content(html, "article:published_time", "property") {
        a.published_date = Some(val);
    } else if let Some(val) = meta_content(html, "datePublished", "property") {
        a.published_date = Some(val);
    }
    // Also check JSON-LD for datePublished
    if a.published_date.is_none() {
        for block in &a.json_ld {
            if let Some(date) = extract_json_ld_date(&block.raw) {
                a.published_date = Some(date);
                break;
            }
        }
    }

    // Site name (og:site_name)
    if a.site_name.is_none() {
        if let Some(val) = meta_content(html, "og:site_name", "property") {
            a.site_name = Some(val);
        }
    }

    // Favicon — resolve relative href to absolute URL
    let favicon_rel_values = ["icon", "shortcut icon", "apple-touch-icon"];
    for rel in favicon_rel_values {
        if let Some(href) = tag_attr_value(html, "link", "rel", rel, "href") {
            a.favicon = Some(resolve_href(url, &href));
            break;
        }
    }
}

fn tag_content(html: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let start = html.find(&open)?;
    let tag_start = start + open.len();
    // find '>' after the attributes
    let gt = html[tag_start..].find('>')? + tag_start;
    let content_start = gt + 1;
    let close = format!("</{tag}>");
    let end = html[content_start..].find(&close)? + content_start;
    Some(html[content_start..end].to_string())
}

fn meta_content(html: &str, name_or_prop: &str, attr: &str) -> Option<String> {
    let search = if attr == "property" {
        format!(r#"property="{name_or_prop}""#)
    } else {
        format!(r#"name="{name_or_prop}""#)
    };
    let pos = html.find(&search)?;
    let rest = &html[pos..];
    let content_start = rest.find("content=\"")? + 9;
    let rest2 = &rest[content_start..];
    let _end = rest2.find('"')? + content_start;
    // correct: end is relative to rest, not rest2... let's redo carefully
    let raw = &html[pos..];
    let cs = raw.find("content=\"")? + 9;
    let raw2 = &raw[cs..];
    let en = raw2.find('"')? + cs;
    Some(html[pos + cs..pos + en].to_string())
}

fn tag_attr_value(
    html: &str,
    tag: &str,
    attr_name: &str,
    attr_val: &str,
    target_attr: &str,
) -> Option<String> {
    let open_pat = format!("<{tag}");
    let mut pos = 0usize;
    while let Some(idx) = html[pos..].find(&open_pat) {
        let start = pos + idx;
        let after_open = start + open_pat.len();
        let rest = &html[after_open..];
        let end_of_open = after_open + rest.find('>')?;
        let elem = &html[start..end_of_open + 1];

        // check if it has attr_name="attr_val"
        let av_pat = format!(r#"{attr_name}="{attr_val}""#);
        if elem.contains(&av_pat) {
            // extract target_attr
            let ta_pat = format!(r#"{target_attr}=""#);
            let ta_start = elem.find(&ta_pat)? + ta_pat.len() - 1; // include the opening "
            let ta_content = &elem[ta_start..];
            let ta_end = ta_content[1..].find('"')? + 1;
            return Some(ta_content[1..ta_end].to_string());
        }
        pos = start + 1;
    }
    None
}

fn extract_json_ld(html: &str) -> Vec<JsonLdBlock> {
    // The tokenizer accepts every spelling of the tag (quoting, case, attribute order, spacing);
    // matching one exact prefix here missed valid blocks and reported NO_JSON_LD falsely.
    crate::dataset::markup::jsonld_blocks(html)
        .into_iter()
        .filter_map(Result::ok)
        .map(|raw| {
            let type_name = json_type(&raw).unwrap_or_else(|| "Unknown".to_string());
            JsonLdBlock { type_name, raw }
        })
        .collect()
}

fn json_type(raw: &str) -> Option<String> {
    // Try to extract @type field
    if let Some(start) = raw.find(r#""@type""#) {
        // `"@type"` is seven bytes; skipping eight would also skip the colon and read the next key.
        let rest = &raw[start + 7..];
        // find : and then the value
        if let Some(col) = rest.find(':') {
            let v = rest[col + 1..].trim_start();
            if v.starts_with('"') {
                let end = v[1..].find('"').map(|x| x + 1)?;
                return Some(v[1..end].to_string());
            }
        }
    }
    None
}

/// Extract author from a JSON-LD raw string (Article, NewsArticle, BlogPosting).
fn extract_json_ld_author(raw: &str) -> Option<String> {
    // Try "author": {"@type": "Person", "name": "..."} or "author": "..."
    if let Some(start) = raw.find(r#""author""#) {
        let rest = &raw[start + 8..];
        if let Some(colon) = rest.find(':') {
            let val = rest[colon + 1..].trim_start();
            if val.starts_with('"') {
                // "author": "Name"
                let end = val[1..].find('"')?;
                return Some(val[1..end].to_string());
            }
            if val.starts_with('{') {
                // "author": {"@type": "Person", "name": "..."}
                if let Some(name_start) = val.find(r#""name""#) {
                    let name_rest = &val[name_start + 6..];
                    if let Some(colon2) = name_rest.find(':') {
                        let name_val = name_rest[colon2 + 1..].trim_start();
                        if name_val.starts_with('"') {
                            let end = name_val[1..].find('"')?;
                            return Some(name_val[1..end].to_string());
                        }
                    }
                }
            }
        }
    }
    None
}

/// Extract datePublished from a JSON-LD raw string.
fn extract_json_ld_date(raw: &str) -> Option<String> {
    if let Some(start) = raw.find(r#""datePublished""#) {
        let rest = &raw[start + 15..];
        if let Some(colon) = rest.find(':') {
            let val = rest[colon + 1..].trim_start();
            if val.starts_with('"') {
                let end = val[1..].find('"')?;
                return Some(val[1..end].to_string());
            }
        }
    }
    None
}

// ─────────────────────────────────────────────────────────────────────────────
// Content analysis helpers
// ─────────────────────────────────────────────────────────────────────────────

fn heading_level(line: &str) -> Option<u8> {
    let trimmed = line.trim_start_matches('#');
    let level = (line.len() - trimmed.len()) as u8;
    if level >= 1 && level <= 6 && !trimmed.is_empty() && trimmed.starts_with(' ') {
        Some(level)
    } else {
        None
    }
}

/// Every inline `[text](target)` link on one line of markdown, as `(text, target)`. A link title
/// (`"..."` after the target) is dropped, and image syntax `![alt](src)` is not a link.
fn markdown_links(line: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let is_image = open > 0 && rest.as_bytes()[open - 1] == b'!';
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(']') else {
            break;
        };
        let text = &after_open[..close];
        let after_close = &after_open[close + 1..];
        match after_close
            .strip_prefix('(')
            .and_then(|inner| inner.find(')').map(|end| (inner, end)))
        {
            Some((inner, end)) => {
                let target = inner[..end].split_whitespace().next().unwrap_or("");
                if !is_image && !target.is_empty() {
                    out.push((text.to_string(), target.to_string()));
                }
                rest = &inner[end + 1..];
            }
            None => rest = after_close,
        }
    }
    out
}

fn origin_of(url: &str) -> String {
    let scheme_end = url.find("://").map(|i| i + 3).unwrap_or(0);
    let rest = &url[scheme_end..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    format!("{}{}", &url[..scheme_end], &rest[..host_end])
}

fn same_origin(origin: &str, url: &str) -> bool {
    if url.starts_with("http://") || url.starts_with("https://") {
        origin_of(url) == *origin
    } else {
        true // relative URL
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Contact extraction (emails + phones, no regex crate)
// ─────────────────────────────────────────────────────────────────────────────

fn extract_contacts(text: &str) -> (Vec<String>, Vec<String>) {
    let mut emails = Vec::new();
    let mut phones = Vec::new();
    let mut seen_emails = std::collections::HashSet::new();
    let mut seen_phones = std::collections::HashSet::new();

    // Scan character by character for emails
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // email scan: word char, then @, then domain
        if bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.' {
            // potential email start
            let remaining = &text[i..];
            if let Some((e, consumed)) = try_email(remaining) {
                if seen_emails.insert(e.clone()) {
                    emails.push(e);
                }
                i += consumed;
                continue;
            }
        }
        // phone scan: look for digit sequences
        if bytes[i].is_ascii_digit()
            || (bytes[i] == b'+' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit())
        {
            let remaining = &text[i..];
            if let Some((p, consumed)) = try_phone(remaining) {
                if seen_phones.insert(p.clone()) {
                    phones.push(p);
                }
                i += consumed;
                continue;
            }
        }
        i += 1;
    }

    (emails, phones)
}

fn try_email(s: &str) -> Option<(String, usize)> {
    // Must contain @ and a . after @
    let at = s.find('@')?;
    let local = &s[..at];
    if local.is_empty() || local.len() > 64 {
        return None;
    }
    for c in local.chars() {
        if !c.is_ascii_alphanumeric() && c != '_' && c != '.' && c != '-' && c != '+' {
            return None;
        }
    }
    let rest = &s[at + 1..];
    let dot = rest.find('.')?;
    let domain = &rest[..dot];
    let tld = &rest[dot + 1..];
    if domain.is_empty() || tld.is_empty() || tld.len() > 10 {
        return None;
    }
    for c in domain.chars() {
        if !c.is_ascii_alphanumeric() && c != '-' {
            return None;
        }
    }
    let email_len = at + 1 + dot + 1 + tld.len();
    Some((s[..email_len].to_string(), email_len))
}

fn try_phone(s: &str) -> Option<(String, usize)> {
    // Accept formats: +CC... or (0x)... or just digit sequences with optional spaces/dashes
    let mut chars = s.chars().peekable();
    let mut digits = String::new();
    let mut consumed = 0;
    let mut parens_open = false;

    // Optional leading +
    if chars.peek() == Some(&'+') {
        digits.push('+');
        chars.next();
        consumed += 1;
    }

    while let Some(c) = chars.next() {
        consumed += 1;
        if c.is_ascii_digit() {
            digits.push(c);
        } else if c == '(' && !parens_open && digits.is_empty() {
            parens_open = true;
        } else if c == ')' && parens_open {
            parens_open = false;
        } else if (c == ' ' || c == '-' || c == '.') && !digits.is_empty() {
            // allow separator mid-number
        } else {
            break;
        }
    }

    // Normalize: strip non-digits except leading +
    let normalized: String = digits
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '+')
        .collect();
    let digit_count = normalized.chars().filter(|c| c.is_ascii_digit()).count();
    if digit_count >= 7 && digit_count <= 15 {
        Some((normalized, consumed))
    } else {
        None
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Social handle extraction
// ─────────────────────────────────────────────────────────────────────────────

fn extract_social_handles(markdown: &str, html: &str) -> SocialHandles {
    let mut h = SocialHandles::default();
    let text = format!("{} {}", markdown, html);

    // Twitter / X handles: @username in text or twitter.com/username in links
    for m in text.split_whitespace() {
        if m.starts_with('@') && !m.contains('@') {
            // single @ not double
            let handle = m
                .trim_start_matches('@')
                .trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_');
            if !handle.is_empty()
                && handle.len() <= 15
                && handle.chars().next().unwrap().is_ascii_alphabetic()
            {
                h.twitter.push(handle.to_lowercase());
            }
        }
        // twitter.com/handle
        if let Some(idx) = m.find("twitter.com/") {
            let after = &m[idx + 12..];
            let handle: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if !handle.is_empty() && handle != "intent" && handle != "share" && handle != "hashtag"
            {
                h.twitter.push(handle.to_lowercase());
            }
        }
        if let Some(idx) = m.find("x.com/") {
            let after = &m[idx + 6..];
            let handle: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if !handle.is_empty() {
                h.twitter.push(handle.to_lowercase());
            }
        }
        if let Some(idx) = m.find("github.com/") {
            let after = &m[idx + 11..];
            let handle: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if !handle.is_empty() && handle != "login" && handle != "signup" && handle != "settings"
            {
                h.github.push(handle.to_lowercase());
            }
        }
        if let Some(idx) = m.find("linkedin.com/in/") {
            let after = &m[idx + 15..];
            let handle: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if !handle.is_empty() {
                h.linkedin.push(handle.to_lowercase());
            }
        }
        if let Some(idx) = m.find("facebook.com/") {
            let after = &m[idx + 13..];
            let handle: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-')
                .collect();
            if !handle.is_empty() && handle != "people" && handle != "pages" {
                h.facebook.push(handle.to_lowercase());
            }
        }
        if let Some(idx) = m.find("instagram.com/") {
            let after = &m[idx + 14..];
            let handle: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
                .collect();
            if !handle.is_empty() {
                h.instagram.push(handle.to_lowercase());
            }
        }
        if let Some(idx) = m.find("youtube.com/@") {
            let after = &m[idx + 12..];
            let handle: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .collect();
            if !handle.is_empty() {
                h.youtube.push(handle.to_lowercase());
            }
        }
        if let Some(idx) = m.find("tiktok.com/@") {
            let after = &m[idx + 11..];
            let handle: String = after
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '_')
                .collect();
            if !handle.is_empty() {
                h.tiktok.push(handle.to_lowercase());
            }
        }
    }

    // Deduplicate
    h.twitter.sort();
    h.twitter.dedup();
    h.github.sort();
    h.github.dedup();
    h.linkedin.sort();
    h.linkedin.dedup();
    h.facebook.sort();
    h.facebook.dedup();
    h.instagram.sort();
    h.instagram.dedup();
    h.youtube.sort();
    h.youtube.dedup();
    h.tiktok.sort();
    h.tiktok.dedup();

    h
}

// ─────────────────────────────────────────────────────────────────────────────
// SEO quality signals
// ─────────────────────────────────────────────────────────────────────────────

fn build_signals(a: &SeoAnalysis) -> Vec<SeoSignal> {
    let mut s = Vec::new();

    // Title
    if a.title.is_empty() {
        s.push(signal(
            SignalSeverity::Fail,
            "MISSING_TITLE",
            "Page has no <title> tag".into(),
        ));
    } else if a.title.len() < 30 {
        s.push(signal(
            SignalSeverity::Warn,
            "TITLE_TOO_SHORT",
            format!("<title> is only {} chars (best: 30–60)", a.title.len()),
        ));
    } else if a.title.len() > 60 {
        s.push(signal(
            SignalSeverity::Warn,
            "TITLE_TOO_LONG",
            format!("<title> is {} chars (best: 30–60)", a.title.len()),
        ));
    } else {
        s.push(signal(
            SignalSeverity::Pass,
            "TITLE_OK",
            "Title length is optimal".into(),
        ));
    }

    // Description
    if a.meta_description.is_empty() {
        s.push(signal(
            SignalSeverity::Fail,
            "MISSING_DESC",
            "Page has no meta description".into(),
        ));
    } else if a.meta_description.len() < 120 {
        s.push(signal(
            SignalSeverity::Warn,
            "DESC_TOO_SHORT",
            format!(
                "Meta description is {} chars (best: 120–160)",
                a.meta_description.len()
            ),
        ));
    } else if a.meta_description.len() > 160 {
        s.push(signal(
            SignalSeverity::Warn,
            "DESC_TOO_LONG",
            format!(
                "Meta description is {} chars (best: 120–160)",
                a.meta_description.len()
            ),
        ));
    } else {
        s.push(signal(
            SignalSeverity::Pass,
            "DESC_OK",
            "Meta description length is optimal".into(),
        ));
    }

    // H1 count
    let h1s: Vec<_> = a.headings.iter().filter(|h| h.level == 1).collect();
    match h1s.len() {
        0 => s.push(signal(
            SignalSeverity::Fail,
            "MISSING_H1",
            "Page has no H1 heading".into(),
        )),
        1 => s.push(signal(
            SignalSeverity::Pass,
            "H1_OK",
            "Exactly one H1 (optimal)".into(),
        )),
        n => s.push(signal(
            SignalSeverity::Warn,
            "MULTIPLE_H1",
            format!("Page has {n} H1 headings (best: 1)",),
        )),
    }

    // Word count
    if a.word_count < 100 {
        s.push(signal(
            SignalSeverity::Warn,
            "THIN_CONTENT",
            format!("Only {} words (thin content may rank poorly)", a.word_count),
        ));
    } else if a.word_count >= 300 {
        s.push(signal(
            SignalSeverity::Pass,
            "CONTENT_OK",
            format!("Content has {} words (good depth)", a.word_count),
        ));
    }

    // Links
    let total_links = a.internal_links + a.external_links;
    if total_links == 0 {
        s.push(signal(
            SignalSeverity::Warn,
            "NO_LINKS",
            "Page has no outbound links".into(),
        ));
    }
    if a.external_links == 0 && a.internal_links > 0 {
        s.push(signal(
            SignalSeverity::Warn,
            "NO_EXTERNAL_LINKS",
            "Page has no external links (consider linking to authoritative sources)".into(),
        ));
    }

    // JSON-LD
    if a.json_ld.is_empty() {
        s.push(signal(
            SignalSeverity::Warn,
            "NO_JSON_LD",
            "No Schema.org JSON-LD structured data found".into(),
        ));
    } else {
        s.push(signal(
            SignalSeverity::Pass,
            "JSON_LD_OK",
            format!("Found {} JSON-LD block(s)", a.json_ld.len()),
        ));
    }

    // Canonical
    if a.canonical.is_none() {
        s.push(signal(
            SignalSeverity::Warn,
            "NO_CANONICAL",
            "No canonical URL declared".into(),
        ));
    }

    s
}

/// Checks on fields `analyze` already extracts but `build_signals` never judged: Open Graph,
/// Twitter Card, favicon, `<html lang>`, robots meta and hreflang.
fn build_page_signals(a: &SeoAnalysis) -> Vec<SeoSignal> {
    let mut s = Vec::new();

    for (key, ok, missing) in [
        ("title", "OG_TITLE_OK", "OG_TITLE_MISSING"),
        ("description", "OG_DESCRIPTION_OK", "OG_DESCRIPTION_MISSING"),
        ("image", "OG_IMAGE_OK", "OG_IMAGE_MISSING"),
    ] {
        if a.og.get(key).is_some_and(|v| !v.trim().is_empty()) {
            s.push(signal(SignalSeverity::Pass, ok, format!("og:{key} is set")));
        } else {
            s.push(signal(
                SignalSeverity::Warn,
                missing,
                format!("No og:{key} meta tag; social previews fall back to scraped text"),
            ));
        }
    }

    if a.twitter.get("card").is_some_and(|v| !v.trim().is_empty()) {
        s.push(signal(
            SignalSeverity::Pass,
            "TWITTER_CARD_OK",
            "twitter:card is set".into(),
        ));
    } else {
        s.push(signal(
            SignalSeverity::Warn,
            "TWITTER_CARD_MISSING",
            "No twitter:card meta tag".into(),
        ));
    }

    if a.favicon.is_none() {
        s.push(signal(
            SignalSeverity::Warn,
            "FAVICON_MISSING",
            "No icon <link> in <head>".into(),
        ));
    }

    match a.lang.as_deref().map(str::trim).filter(|l| !l.is_empty()) {
        Some(lang) => s.push(signal(
            SignalSeverity::Pass,
            "LANG_OK",
            format!("<html lang=\"{lang}\">"),
        )),
        None => s.push(signal(
            SignalSeverity::Warn,
            "LANG_MISSING",
            "<html> has no lang attribute".into(),
        )),
    }

    if let Some(robots) = a.robots.as_deref() {
        let lower = robots.to_ascii_lowercase();
        if lower
            .split(',')
            .any(|d| d.trim() == "noindex" || d.trim() == "none")
        {
            s.push(signal(
                SignalSeverity::Fail,
                "NOINDEX",
                format!("robots meta is \"{robots}\": the page is excluded from search"),
            ));
        }
        if lower
            .split(',')
            .any(|d| d.trim() == "nofollow" || d.trim() == "none")
        {
            s.push(signal(
                SignalSeverity::Warn,
                "NOFOLLOW",
                format!("robots meta is \"{robots}\": links on the page are not followed"),
            ));
        }
    }

    if !a.hreflang.is_empty() {
        let mut bad_code = Vec::new();
        let mut relative = Vec::new();
        let mut seen: HashMap<String, usize> = HashMap::new();
        for (code, href) in &a.hreflang {
            if !is_valid_hreflang(code) {
                bad_code.push(code.clone());
            }
            if !href.starts_with("http://") && !href.starts_with("https://") {
                relative.push(href.clone());
            }
            *seen.entry(code.to_ascii_lowercase()).or_insert(0) += 1;
        }
        let self_ref = a
            .hreflang
            .iter()
            .any(|(_, href)| same_page(href, &a.resolved_url) || same_page(href, &a.url));
        let has_default = a
            .hreflang
            .iter()
            .any(|(c, _)| c.eq_ignore_ascii_case("x-default"));
        let mut duplicates: Vec<&String> = seen
            .iter()
            .filter(|(_, n)| **n > 1)
            .map(|(c, _)| c)
            .collect();
        duplicates.sort();

        if !bad_code.is_empty() {
            s.push(signal(
                SignalSeverity::Warn,
                "HREFLANG_INVALID_CODE",
                format!(
                    "hreflang codes are not valid language tags: {}",
                    bad_code.join(", ")
                ),
            ));
        }
        if !relative.is_empty() {
            s.push(signal(
                SignalSeverity::Warn,
                "HREFLANG_RELATIVE_URL",
                format!("hreflang hrefs must be absolute: {}", relative.join(", ")),
            ));
        }
        if !duplicates.is_empty() {
            let list: Vec<&str> = duplicates.iter().map(|c| c.as_str()).collect();
            s.push(signal(
                SignalSeverity::Warn,
                "HREFLANG_DUPLICATE",
                format!(
                    "hreflang lists a language more than once: {}",
                    list.join(", ")
                ),
            ));
        }
        if !self_ref {
            s.push(signal(
                SignalSeverity::Warn,
                "HREFLANG_SELF_MISSING",
                "hreflang set does not include this page itself".into(),
            ));
        }
        if !has_default {
            s.push(signal(
                SignalSeverity::Warn,
                "HREFLANG_X_DEFAULT_MISSING",
                "hreflang set has no x-default entry".into(),
            ));
        }
        if bad_code.is_empty()
            && relative.is_empty()
            && duplicates.is_empty()
            && self_ref
            && has_default
        {
            s.push(signal(
                SignalSeverity::Pass,
                "HREFLANG_OK",
                "hreflang set is complete".into(),
            ));
        }
    }

    s
}

/// A BCP 47 tag of the form `xx`, `xxx`, `xx-YY` or `xx-Yyyy-ZZ`, or the literal `x-default`.
fn is_valid_hreflang(code: &str) -> bool {
    if code.eq_ignore_ascii_case("x-default") {
        return true;
    }
    let mut parts = code.split('-');
    let Some(lang) = parts.next() else {
        return false;
    };
    if !(2..=3).contains(&lang.len()) || !lang.bytes().all(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    parts.all(|p| (2..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// Two URLs name the same page when they differ only by fragment or a trailing slash.
fn same_page(a: &str, b: &str) -> bool {
    let norm = |u: &str| {
        u.split('#')
            .next()
            .unwrap_or("")
            .trim_end_matches('/')
            .to_ascii_lowercase()
    };
    !a.is_empty() && !b.is_empty() && norm(a) == norm(b)
}

/// The value of `attr` on the first `<tag ...>` element, if it is quoted.
fn first_tag_attr(html: &str, tag: &str, attr: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let start = lower.find(&format!("<{tag}"))?;
    let rest = &html[start..];
    let head = &rest[..rest.find('>')?];
    attr_in(head, attr)
}

/// The quoted value of `attr` inside one tag's text, matched as a whole attribute name.
pub(crate) fn attr_in(elem: &str, attr: &str) -> Option<String> {
    let lower = elem.to_ascii_lowercase();
    let key = format!("{attr}=");
    let mut from = 0usize;
    while let Some(idx) = lower[from..].find(&key) {
        let pos = from + idx;
        let whole_name = pos == 0 || lower.as_bytes()[pos - 1].is_ascii_whitespace();
        if whole_name {
            let after = &elem[pos + key.len()..];
            let quote = after.chars().next()?;
            if quote == '"' || quote == '\'' {
                let inner = &after[1..];
                let close = inner.find(quote)?;
                return Some(inner[..close].trim().to_string());
            }
            return None;
        }
        from = pos + key.len();
    }
    None
}

/// Every `<link rel="alternate" hreflang=".." href="..">` element, as (language, href).
fn hreflang_entries(html: &str) -> Vec<(String, String)> {
    let lower = html.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0usize;
    while let Some(idx) = lower[from..].find("<link") {
        let start = from + idx;
        let Some(end) = lower[start..].find('>') else {
            break;
        };
        let elem = &html[start..start + end];
        let is_alternate = attr_in(elem, "rel").is_some_and(|rel| {
            rel.split_whitespace()
                .any(|token| token.eq_ignore_ascii_case("alternate"))
        });
        if is_alternate {
            if let (Some(lang), Some(href)) = (attr_in(elem, "hreflang"), attr_in(elem, "href")) {
                out.push((lang, href));
            }
        }
        from = start + end + 1;
    }
    out
}

fn signal(severity: SignalSeverity, code: &'static str, message: String) -> SeoSignal {
    SeoSignal {
        severity,
        code,
        message,
    }
}

#[cfg(test)]
mod page_signal_tests {
    use super::*;

    fn codes(html: &str) -> Vec<&'static str> {
        analyze("https://ex.test/", "https://ex.test/", "", html)
            .signals
            .iter()
            .filter(|s| s.severity != SignalSeverity::Pass)
            .map(|s| s.code)
            .collect()
    }

    #[test]
    fn html_lang_is_read_from_the_html_element_only() {
        assert_eq!(
            first_tag_attr("<!doctype html><html lang=\"en-AU\"><head>", "html", "lang").as_deref(),
            Some("en-AU")
        );
        assert_eq!(
            first_tag_attr("<html data-xlang='x'><body>", "html", "lang"),
            None
        );
        assert_eq!(first_tag_attr("<html><body>", "html", "lang"), None);
    }

    #[test]
    fn hreflang_codes_are_bcp47_shaped() {
        assert!(is_valid_hreflang("en"));
        assert!(is_valid_hreflang("en-AU"));
        assert!(is_valid_hreflang("zh-Hant-TW"));
        assert!(is_valid_hreflang("x-default"));
        assert!(!is_valid_hreflang("english"));
        assert!(!is_valid_hreflang("en_US"));
        assert!(!is_valid_hreflang(""));
    }

    #[test]
    fn missing_open_graph_and_lang_are_reported() {
        let c =
            codes("<html><head><title>A page with a reasonable title here</title></head></html>");
        assert!(c.contains(&"OG_TITLE_MISSING"));
        assert!(c.contains(&"OG_IMAGE_MISSING"));
        assert!(c.contains(&"TWITTER_CARD_MISSING"));
        assert!(c.contains(&"LANG_MISSING"));
        assert!(c.contains(&"FAVICON_MISSING"));
    }

    #[test]
    fn noindex_robots_meta_is_a_fail() {
        let html = "<html lang=\"en\"><head><meta name=\"robots\" content=\"noindex, nofollow\"></head></html>";
        let analysis = analyze("https://ex.test/", "https://ex.test/", "", html);
        let noindex = analysis
            .signals
            .iter()
            .find(|s| s.code == "NOINDEX")
            .expect("noindex");
        assert_eq!(noindex.severity, SignalSeverity::Fail);
        assert!(analysis.signals.iter().any(|s| s.code == "NOFOLLOW"));
    }

    #[test]
    fn hreflang_without_self_or_default_is_flagged() {
        let html = "<html lang=\"en\"><head><link rel=\"alternate\" hreflang=\"fr\" href=\"https://ex.test/fr/\"></head></html>";
        let c = codes(html);
        assert!(c.contains(&"HREFLANG_SELF_MISSING"), "{c:?}");
        assert!(c.contains(&"HREFLANG_X_DEFAULT_MISSING"), "{c:?}");
    }

    #[test]
    fn complete_hreflang_set_passes() {
        let html = "<html lang=\"en\"><head>\
            <link rel=\"alternate\" hreflang=\"en\" href=\"https://ex.test/\">\
            <link rel=\"alternate\" hreflang=\"x-default\" href=\"https://ex.test/\">\
            </head></html>";
        let analysis = analyze("https://ex.test/", "https://ex.test/", "", html);
        assert!(analysis.signals.iter().any(|s| s.code == "HREFLANG_OK"));
    }

    #[test]
    fn every_inline_link_on_a_line_is_extracted() {
        let links = markdown_links(r#"[A](/a)[Old](/old "Title")[Chain](https://ex.test/chain)"#);
        assert_eq!(
            links,
            vec![
                ("A".to_string(), "/a".to_string()),
                ("Old".to_string(), "/old".to_string()),
                ("Chain".to_string(), "https://ex.test/chain".to_string()),
            ]
        );
    }

    #[test]
    fn images_and_empty_targets_are_not_links() {
        assert!(markdown_links("![logo](/logo.png)").is_empty());
        assert!(markdown_links("[text]()").is_empty());
        assert_eq!(markdown_links("![i](/i.png) and [t](/t)").len(), 1);
    }

    #[test]
    fn analyze_sees_links_that_share_a_line() {
        let html = "<html><body><h1>Home</h1><a href=\"/a\">A</a><a href=\"/b\">B</a><a href=\"/c\">C</a></body></html>";
        let analysis = analyze(
            "https://ex.test/",
            "https://ex.test/",
            "# Home\n\n[A](/a)[B](/b)[C](/c)",
            html,
        );
        assert_eq!(analysis.internal_links, 3);
        assert_eq!(analysis.links.len(), 3);
    }

    #[test]
    fn fragment_only_href_is_a_same_page_reference_not_an_origin_link() {
        // A skip link must never become `https://host#main`, which a crawler would then fetch.
        assert_eq!(resolve_href("https://ex.test/a/", "#main"), "#main");
        assert_eq!(
            resolve_href("https://ex.test/a/", "https://ex.test/x.html#top"),
            "https://ex.test/x.html"
        );
        let html = "<html><body><h1>Home</h1><a href=\"#main\">Skip</a></body></html>";
        let analysis = analyze(
            "https://ex.test/",
            "https://ex.test/",
            "# Home\n\n[Skip](#main)",
            html,
        );
        assert!(analysis.links.iter().all(|l| l.href == "#main"));
        assert!(analysis
            .links
            .iter()
            .all(|l| !l.href.contains("ex.test#main")));
    }

    #[test]
    fn json_type_reads_type_before_other_keys() {
        assert_eq!(
            json_type(r#"{"@type":"Product","name":"x"}"#).as_deref(),
            Some("Product")
        );
        assert_eq!(
            json_type(r#"{"name":"x", "@type": "Article"}"#).as_deref(),
            Some("Article")
        );
    }
}
