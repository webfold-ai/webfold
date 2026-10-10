//! **sitemap.rs — sitemap.xml discovery and URL enumeration**
//!
//! Fetches a site's `sitemap.xml` (or `sitemap_index.xml`), recursively follows
//! `<sitemap>` entries, and extracts all `<loc>` URLs with their optional
//! `<lastmod>`, `<changefreq>`, and `<priority>` tags.
//!
//! Pure std, no new dependencies.

use std::collections::HashSet;

/// One URL entry from a sitemap (or sitemap index).
#[derive(Debug, Clone)]
pub struct SitemapEntry {
    /// The URL (`<loc>`).
    pub loc: String,
    /// `<lastmod>` if present.
    pub lastmod: Option<String>,
    /// `<changefreq>` if present.
    pub changefreq: Option<String>,
    /// `<priority>` if present (0.0–1.0, default 0.5).
    pub priority: f64,
}

/// One sitemap node from a sitemap index — points to a sub-sitemap.
#[derive(Debug, Clone)]
pub struct SitemapLoc {
    /// The sitemap URL (`<loc>`).
    pub loc: String,
    /// `<lastmod>` if present.
    pub lastmod: Option<String>,
}

/// Fetch and parse a sitemap.xml (or sitemap_index.xml), recursively following
/// sub-sitemaps. Returns all `<loc>` URL entries with their metadata.
pub fn fetch_sitemap(url: &str) -> Result<Vec<SitemapEntry>, String> {
    fetch_sitemap_depth(url, 0, 4, &mut HashSet::new())
}

fn fetch_sitemap_depth(
    url: &str,
    depth: usize,
    max_depth: usize,
    seen: &mut HashSet<String>,
) -> Result<Vec<SitemapEntry>, String> {
    if !seen.insert(url.to_string()) {
        return Ok(Vec::new()); // already fetched this sitemap
    }

    let xml = quick_fetch(url)?;

    // Detect sitemap index vs URL sitemap
    if contains_tag(&xml, "sitemap") {
        let sitemaps = parse_sitemap_index(&xml);
        let mut entries = Vec::new();
        for SitemapLoc { loc, lastmod: _ } in sitemaps {
            if depth < max_depth {
                // Every discovered `<loc>` is a new hop: check its scheme and resolved
                // addresses before the child fetch opens a socket (repair ledger APP-SSRF-02).
                if let Err(reason) = crate::fetch::hop_guard::check_url(&loc) {
                    return Err(format!("refused sitemap location {loc:?}: {reason}"));
                }
                entries.extend(fetch_sitemap_depth(&loc, depth + 1, max_depth, seen)?);
            }
        }
        Ok(entries)
    } else {
        Ok(parse_url_sitemap(&xml))
    }
}

/// Do a quick HTTP GET for the sitemap — or, for `file://` URLs, a local read. The `file://`
/// path makes `fetch_sitemap` (and so `CrawlIndex::map`, which calls it directly rather than
/// through the pluggable `FetchBackend`) usable against an offline fixture corpus with zero
/// network calls, same as `FileFetchBackend` does for the crawl-fallback layer.
///
/// THREAT MODEL: webfold serves untrusted clients, so the caller's own index URL and every
/// `<loc>` discovered inside it are checked identically — a `file://` root index does not
/// lend its contents any authority, so a discovered `file://` child is refused (local-file
/// access is a separate capability).
fn quick_fetch(url: &str) -> Result<String, String> {
    if let Some(path) = url.strip_prefix("file://") {
        return std::fs::read_to_string(path)
            .map_err(|e| format!("could not read sitemap file {path:?}: {e}"));
    }
    // The hop check runs before the socket for this location is opened, so neither a
    // caller-supplied nor a sitemap-served location can point the process at a loopback,
    // private or link-local endpoint (repair ledger APP-SSRF-02). `--resolve` pins curl's
    // socket to the address that was checked, keeping the URL's host for the `Host` header
    // and TLS SNI, so a DNS answer that changes between the check and the dial cannot move
    // the connection.
    let checked = crate::fetch::hop_guard::check_url(url).map_err(|e| format!("refused {e}"))?;
    let output = std::process::Command::new("curl")
        .args([
            "-sL",
            "--max-time",
            "30",
            "-A",
            "webfold-sitemap/0.1",
            "--resolve",
        ])
        .arg(resolve_arg(url, &checked))
        .arg(url)
        .output()
        .map_err(|e| format!("curl exec error: {e}"))?;

    if !output.status.success() {
        return Err(format!("HTTP {url} — curl exited {}", output.status));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// curl's `--resolve` argument for the first address the guard checked: `host:port:addr`.
/// An IP-literal host needs no pin — the dial target is the literal — and the guard
/// already refused a host that resolved to nothing. Complexity: O(len(host)) time and
/// space for the single formatted argument.
fn resolve_arg(url: &str, checked: &[std::net::SocketAddr]) -> String {
    let (scheme, host, port) = crate::fetch::hop_guard::parse_authority(url)
        .expect("quick_fetch checked this URL immediately before");
    let _ = scheme;
    if host.parse::<std::net::IpAddr>().is_ok() {
        return format!("{host}:{port}:{host}");
    }
    format!("{host}:{port}:{}", checked[0])
}

/// Returns true if `xml` contains `<tag` (opening or self-closing tag).
fn contains_tag(xml: &str, tag: &str) -> bool {
    let open = format!("<{}", tag);
    xml.contains(&open)
}

// ─────────────────────────────────────────────────────────────────────────────
// XML parsing (pure std)
// ─────────────────────────────────────────────────────────────────────────────

/// Parse a sitemap index XML: extract all `<sitemap><loc>...</loc>...</sitemap>` entries.
pub fn parse_sitemap_index(xml: &str) -> Vec<SitemapLoc> {
    let mut out = Vec::new();
    let bytes = xml.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if let Some(start) = find_tag(bytes, i, "sitemap") {
            if let Some((elem_end, inner)) = find_tag_range(bytes, start, "sitemap") {
                let loc = extract_tag_content(inner, "loc");
                let lastmod = extract_tag_content(inner, "lastmod");
                if let Some(loc) = loc {
                    out.push(SitemapLoc { loc, lastmod });
                }
                i = elem_end;
            } else {
                i = start + 1;
            }
        } else {
            break;
        }
    }
    out
}

/// Parse a URL sitemap XML: extract all `<url><loc>...</loc>...</url>` entries.
pub fn parse_url_sitemap(xml: &str) -> Vec<SitemapEntry> {
    let mut out = Vec::new();
    let bytes = xml.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        if let Some(start) = find_tag(bytes, i, "url") {
            if let Some((elem_end, inner)) = find_tag_range(bytes, start, "url") {
                let loc = extract_tag_content(inner, "loc");
                if let Some(loc) = loc {
                    let lastmod = extract_tag_content(inner, "lastmod");
                    let changefreq = extract_tag_content(inner, "changefreq");
                    let priority = extract_tag_content(inner, "priority")
                        .and_then(|s| s.parse::<f64>().ok())
                        .unwrap_or(0.5);
                    out.push(SitemapEntry {
                        loc,
                        lastmod,
                        changefreq,
                        priority,
                    });
                }
                i = elem_end;
            } else {
                i = start + 1;
            }
        } else {
            break;
        }
    }
    out
}

/// Find the byte offset of `<tag` (self-closing or opening tag).
fn find_tag(bytes: &[u8], start: usize, tag: &str) -> Option<usize> {
    let open = format!("<{}", tag);
    let pat = open.as_bytes();
    bytes[start..]
        .windows(pat.len())
        .position(|w| w == pat)
        .map(|n| start + n)
}

/// Given the offset of `<tag...>`, return the offset past `</tag>` and the inner text.
fn find_tag_range<'a>(bytes: &'a [u8], start: usize, tag: &str) -> Option<(usize, &'a [u8])> {
    // Find the closing `>` of the opening tag
    let after_open = start + tag.len() + 1; // skip `<tag`
    let gt = bytes[after_open..].iter().position(|&b| b == b'>')? + after_open + 1;

    // Check for self-closing `/>`
    if bytes.get(gt.saturating_sub(2)) == Some(&b'/')
        && bytes.get(gt.saturating_sub(1)) == Some(&b'>')
    {
        return None; // self-closing
    }

    let close_tag = format!("</{}>", tag);
    let cpat = close_tag.as_bytes();

    if let Some(pos) = bytes[gt..].windows(cpat.len()).position(|w| w == cpat) {
        let elem_end = gt + pos + cpat.len();
        let inner = &bytes[gt..gt + pos];
        Some((elem_end, inner))
    } else {
        None
    }
}

/// Extract the content of the first occurrence of `<tag>...</tag>` inside `inner`.
fn extract_tag_content(inner: &[u8], tag: &str) -> Option<String> {
    let open = format!("<{}", tag);
    let close = format!("</{}>", tag);

    let open_pat = open.as_bytes();
    let close_pat = close.as_bytes();

    let open_pos = inner.windows(open_pat.len()).position(|w| w == open_pat)?;
    let after_open = open_pos + open_pat.len();

    let gt = inner[after_open..].iter().position(|&b| b == b'>')? + after_open + 1;

    let close_pos = inner[gt..]
        .windows(close_pat.len())
        .position(|w| w == close_pat)?;
    let content = &inner[gt..gt + close_pos];

    let s = String::from_utf8_lossy(content).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// JSON serialisation (pure std, no serde)
// ─────────────────────────────────────────────────────────────────────────────

/// Serialise a list of sitemap entries to JSON.
pub fn entries_to_json(entries: &[SitemapEntry]) -> String {
    let mut s = String::from("[\n");
    for (i, e) in entries.iter().enumerate() {
        s.push_str("  {\n");
        s.push_str(&format!("    \"url\": {},\n", json_escape(&e.loc)));
        if let Some(ref lm) = e.lastmod {
            s.push_str(&format!("    \"lastmod\": {},\n", json_escape(lm)));
        }
        if let Some(ref cf) = e.changefreq {
            s.push_str(&format!("    \"changefreq\": {},\n", json_escape(cf)));
        }
        s.push_str(&format!("    \"priority\": {}", e.priority));
        s.push_str("\n  }");
        if i + 1 < entries.len() {
            s.push(',');
        }
        s.push('\n');
    }
    s.push(']');
    s
}

/// Escape a string for JSON string literal.
fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ─────────────────────────────────────────────────────────────────────────────
// Tests
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    const SITEMAP_INDEX: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<sitemapindex xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <sitemap>
    <loc>https://example.com/sitemap-posts.xml</loc>
    <lastmod>2024-01-15</lastmod>
  </sitemap>
  <sitemap>
    <loc>https://example.com/sitemap-pages.xml</loc>
    <lastmod>2024-01-10</lastmod>
  </sitemap>
</sitemapindex>"#;

    const URL_SITEMAP: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">
  <url>
    <loc>https://example.com/</loc>
    <lastmod>2024-01-01</lastmod>
    <changefreq>daily</changefreq>
    <priority>1.0</priority>
  </url>
  <url>
    <loc>https://example.com/about</loc>
    <changefreq>monthly</changefreq>
    <priority>0.8</priority>
  </url>
</urlset>"#;

    #[test]
    fn parse_sitemap_index_smoke() {
        let sitemaps = parse_sitemap_index(SITEMAP_INDEX);
        assert_eq!(sitemaps.len(), 2);
        assert_eq!(sitemaps[0].loc, "https://example.com/sitemap-posts.xml");
        assert_eq!(sitemaps[0].lastmod.as_deref(), Some("2024-01-15"));
    }

    #[test]
    fn parse_url_sitemap_smoke() {
        let entries = parse_url_sitemap(URL_SITEMAP);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].loc, "https://example.com/");
        assert_eq!(entries[0].lastmod.as_deref(), Some("2024-01-01"));
        assert_eq!(entries[0].changefreq.as_deref(), Some("daily"));
        assert!((entries[0].priority - 1.0).abs() < f64::EPSILON);
        assert!((entries[1].priority - 0.8).abs() < f64::EPSILON);
    }

    #[test]
    fn parse_missing_tag_returns_none() {
        let entries = parse_url_sitemap(URL_SITEMAP);
        assert_eq!(entries[1].lastmod, None);
    }

    #[test]
    fn json_escape_roundtrips() {
        let input = "https://example.com/a\"b&c<d>e";
        let escaped = json_escape(input);
        assert!(escaped.starts_with('"'));
        assert!(escaped.ends_with('"'));
        assert!(escaped[1..escaped.len() - 1].contains("\\\""));
    }
}
