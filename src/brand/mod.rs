//! **brand.rs — brand asset extraction: colors, fonts, favicon, og:image, apple-touch-icon**.
//!
//! Extends `social.rs` with brand intelligence. Extracts:
//! - Primary + secondary colors from `<meta>` theme-color
//! - All CSS font-family values found in stylesheet links and inline `<style>`
//! - Favicon, apple-touch-icon, og:image hrefs resolved to absolute URLs

use std::collections::HashSet;

/// Brand assets extracted from one page.
#[derive(Debug, Clone, Default)]
pub struct BrandAssets {
    /// Primary theme color from `<meta name="theme-color">`.
    pub primary_color: Option<String>,
    /// Secondary/theme color from `<meta name="msapplication-TileColor">`.
    pub secondary_color: Option<String>,
    /// All CSS font-family values found in stylesheet links + inline styles.
    pub fonts: Vec<String>,
    /// Favicon href resolved to absolute URL.
    pub favicon: Option<String>,
    /// Apple-touch-icon hrefs (may be multiple sizes).
    pub apple_touch_icons: Vec<String>,
    /// og:image href resolved to absolute URL.
    pub og_image: Option<String>,
    /// All discovered image hrefs (og:image, icon, apple-touch-icon... as-is).
    pub all_images: Vec<String>,
}

/// Extract brand assets from raw HTML + the page's base URL (for resolving relative hrefs).
pub fn extract_brand(html: &str, base_url: &str) -> BrandAssets {
    let mut assets = BrandAssets::default();

    // ── Theme-color meta tags ────────────────────────────────────────────────
    if let Some(v) = meta_content(html, "theme-color") {
        assets.primary_color = Some(v);
    }
    if let Some(v) = meta_content(html, "msapplication-TileColor") {
        assets.secondary_color = Some(v);
    }

    // ── Favicon / apple-touch-icon / icon ────────────────────────────────────
    for href in extract_link_hrefs(html, "icon") {
        let resolved = resolve_href(base_url, &href);
        if assets.favicon.is_none() {
            assets.favicon = Some(resolved.clone());
        }
        assets.all_images.push(resolved);
    }
    for href in extract_link_hrefs(html, "apple-touch-icon") {
        let resolved = resolve_href(base_url, &href);
        assets.apple_touch_icons.push(resolved.clone());
        assets.all_images.push(resolved);
    }

    // ── og:image ─────────────────────────────────────────────────────────────
    if let Some(v) = meta_property(html, "og:image") {
        let resolved = resolve_href(base_url, &v);
        assets.og_image = Some(resolved.clone());
        assets.all_images.push(resolved);
    }

    // ── Fonts from stylesheet links + inline <style> ──────────────────────────
    let mut seen_fonts: HashSet<String> = HashSet::new();

    for href in extract_link_hrefs(html, "stylesheet") {
        if href.to_lowercase().contains("font") {
            let resolved = resolve_href(base_url, &href);
            let family = font_family_from_url(&resolved);
            if !family.is_empty() && seen_fonts.insert(family.clone()) {
                assets.fonts.push(family);
            }
        }
    }
    for font in extract_font_families(html) {
        if seen_fonts.insert(font.clone()) {
            assets.fonts.push(font);
        }
    }

    assets
}

// ─── Helpers ─────────────────────────────────────────────────────────────────
//
// Plain string scanning, not regex — brand.rs is part of webfold's zero-Chromium,
// zero-heavy-dependency extraction path, and none of these patterns (tag/attribute lookup,
// a bounded CSS property value, a URL query param) need a real regex engine's power. This
// also fixes two latent bugs the old regex patterns had, invisible because nothing exercised
// them against real HTML end-to-end before this: `content_value`'s pattern searched for a
// literal `"content"` (quotes around the ATTRIBUTE NAME itself) — real HTML never writes that
// (`content="value"`, not `"content"="value"`), so theme-color/og:image extraction has never
// actually worked. And `extract_link_hrefs` required `rel=` to appear *before* `href=` in the
// tag's attribute order, missing any `<link href="..." rel="icon">` (equally valid HTML,
// common in the wild) written the other way around.

/// Finds the next `<{tag} ...>` occurrence at or after `from`. Returns the whole tag's text
/// (from `<` to its closing `>`, inclusive) and the byte offset right after it.
fn next_tag<'a>(html: &'a str, tag: &str, from: usize) -> Option<(&'a str, usize)> {
    let open = format!("<{tag}");
    let rel = html[from..].find(open.as_str())?;
    let start = from + rel;
    // Require the tag name to actually end here (whitespace, `>`, or `/`) — otherwise `<meta`
    // would also match `<metadata`.
    let after_name = start + open.len();
    match html.as_bytes().get(after_name) {
        Some(b) if b.is_ascii_whitespace() || *b == b'>' || *b == b'/' => {}
        _ => return next_tag(html, tag, after_name),
    }
    let end_rel = html[start..].find('>')?;
    let end = start + end_rel + 1;
    Some((&html[start..end], end))
}

/// Finds `{attr}="value"` or `{attr}='value'` inside `tag`, as a whole attribute name (not a
/// suffix of a longer one — `name=` must not match inside `data-name=`), returning `value`.
fn attr_value<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    let mut from = 0;
    loop {
        let rel = tag[from..].find(attr)?;
        let idx = from + rel;
        let before_ok = idx == 0 || {
            let b = tag.as_bytes()[idx - 1];
            b.is_ascii_whitespace() || b == b'<'
        };
        let after = &tag[idx + attr.len()..];
        if before_ok {
            if let Some(rest) = after.strip_prefix('=') {
                let quote = rest.chars().next();
                if let Some(q @ ('"' | '\'')) = quote {
                    let rest = &rest[q.len_utf8()..];
                    if let Some(end) = rest.find(q) {
                        return Some(&rest[..end]);
                    }
                }
            }
        }
        from = idx + attr.len();
    }
}

fn tag_attr_equals(tag: &str, attr: &str, expected: &str) -> bool {
    attr_value(tag, attr) == Some(expected)
}

fn meta_content(html: &str, name: &str) -> Option<String> {
    let mut pos = 0;
    while let Some((tag, next)) = next_tag(html, "meta", pos) {
        if tag_attr_equals(tag, "name", name) {
            return content_value(tag);
        }
        pos = next;
    }
    None
}

fn meta_property(html: &str, prop: &str) -> Option<String> {
    let mut pos = 0;
    while let Some((tag, next)) = next_tag(html, "meta", pos) {
        if tag_attr_equals(tag, "property", prop) {
            return content_value(tag);
        }
        pos = next;
    }
    None
}

fn content_value(tag: &str) -> Option<String> {
    attr_value(tag, "content").map(|s| s.to_string())
}

fn extract_link_hrefs(html: &str, rel: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some((tag, next)) = next_tag(html, "link", pos) {
        if tag_attr_equals(tag, "rel", rel) {
            if let Some(href) = attr_value(tag, "href") {
                out.push(href.to_string());
            }
        }
        pos = next;
    }
    out
}

fn extract_font_families(html: &str) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let needle = "font-family";
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(rel) = lower[pos..].find(needle) {
        let idx = pos + rel;
        let after_needle = idx + needle.len();
        let rest = &html[after_needle..];
        let rest_lower = &lower[after_needle..];

        let mut skip = 0;
        while rest_lower
            .as_bytes()
            .get(skip)
            .is_some_and(u8::is_ascii_whitespace)
        {
            skip += 1;
        }
        if rest_lower.as_bytes().get(skip) == Some(&b':') {
            let value_start = skip + 1;
            let end = rest[value_start..]
                .find(['\n', ';', '}'])
                .map(|e| value_start + e)
                .unwrap_or(rest.len());
            // A `font-family` value is a comma-separated fallback stack (`"Fira Sans", Arial,
            // sans-serif`) — split on commas and clean each name individually. Trimming quotes
            // from the whole un-split string first (the pre-rewrite behavior) only strips the
            // outermost edges, leaving embedded `"` characters around every name but the very
            // first/last — a real, pre-existing bug this rewrite fixes rather than reproduces.
            for name in rest[value_start..end].split(',') {
                let name = name.trim().trim_matches('"').trim_matches('\'').trim();
                if !name.is_empty() {
                    out.push(name.to_string());
                }
            }
        }
        pos = after_needle;
    }
    out
}

fn resolve_href(base_url: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        href.to_string()
    } else if href.starts_with("//") {
        format!("https:{href}")
    } else if href.starts_with('/') {
        let base = base_url.trim_end_matches('/');
        format!("{base}{href}")
    } else {
        let base = base_url.trim_end_matches('/');
        format!("{base}/{href}")
    }
}

fn font_family_from_url(url: &str) -> String {
    match url.find("family=") {
        Some(rel) => {
            let start = rel + "family=".len();
            let end = url[start..]
                .find(['&', ':'])
                .map(|e| start + e)
                .unwrap_or(url.len());
            url[start..end].replace('+', " ")
        }
        None => url.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // `r##"..."##`, not `r#"..."#`: the content contains literal `"#` sequences (hex colors
    // like `content="#ff6600"`), which would otherwise terminate a single-hash raw string early.
    const REAL_PAGE: &str = r##"<!doctype html><html><head>
        <meta name="theme-color" content="#ff6600">
        <meta name="msapplication-TileColor" content="#123456">
        <meta property="og:image" content="/social.png">
        <link rel="icon" href="/favicon.ico">
        <link href="/apple-icon-180.png" rel="apple-touch-icon">
        <link rel="stylesheet" href="https://fonts.googleapis.com/css?family=Roboto+Slab:400,700">
        <style>h1 { font-family: "Fira Sans", sans-serif; }</style>
        </head><body></body></html>"##;

    #[test]
    fn meta_content_extracts_real_unquoted_attribute_name() {
        // Regression: the old regex required a literal `"content"` (quotes around the
        // attribute NAME), which real HTML (`content="..."`, name unquoted) never matches —
        // this was silently broken before the regex-removal rewrite.
        assert_eq!(
            meta_content(REAL_PAGE, "theme-color"),
            Some("#ff6600".to_string())
        );
        assert_eq!(
            meta_content(REAL_PAGE, "msapplication-TileColor"),
            Some("#123456".to_string())
        );
        assert_eq!(meta_content(REAL_PAGE, "does-not-exist"), None);
    }

    #[test]
    fn meta_property_extracts_og_image() {
        assert_eq!(
            meta_property(REAL_PAGE, "og:image"),
            Some("/social.png".to_string())
        );
    }

    #[test]
    fn extract_link_hrefs_finds_both_attribute_orders() {
        // Regression: the old regex required `rel=` before `href=` in the tag; the second
        // <link> here has `href` first, which real HTML allows and the old pattern missed.
        assert_eq!(
            extract_link_hrefs(REAL_PAGE, "icon"),
            vec!["/favicon.ico".to_string()]
        );
        assert_eq!(
            extract_link_hrefs(REAL_PAGE, "apple-touch-icon"),
            vec!["/apple-icon-180.png".to_string()]
        );
    }

    #[test]
    fn extract_font_families_reads_inline_style_value() {
        let fonts = extract_font_families(REAL_PAGE);
        assert!(fonts.iter().any(|f| f == "Fira Sans"), "got {fonts:?}");
    }

    #[test]
    fn font_family_from_url_reads_google_fonts_query_param() {
        assert_eq!(
            font_family_from_url("https://fonts.googleapis.com/css?family=Roboto+Slab:400,700"),
            "Roboto Slab"
        );
        assert_eq!(
            font_family_from_url("https://example.com/font.woff2"),
            "https://example.com/font.woff2"
        );
    }

    #[test]
    fn next_tag_does_not_match_a_longer_tag_name() {
        // `<metadata>` must not be mistaken for a `<meta>` tag just because it starts with
        // the same 5 characters.
        let html = r#"<metadata foo="bar"></metadata><meta name="x" content="y">"#;
        let (tag, _) = next_tag(html, "meta", 0).unwrap();
        assert!(
            tag.starts_with("<meta "),
            "matched {tag:?} instead of the real <meta> tag"
        );
    }

    #[test]
    fn attr_value_does_not_match_a_prefixed_attribute() {
        // Looking up `name=` must not match inside `data-name=`.
        let tag = r#"<meta data-name="wrong" name="right" content="c">"#;
        assert_eq!(attr_value(tag, "name"), Some("right"));
    }

    #[test]
    fn extract_brand_end_to_end_on_a_real_page() {
        let assets = extract_brand(REAL_PAGE, "https://example.com");
        assert_eq!(assets.primary_color.as_deref(), Some("#ff6600"));
        assert_eq!(assets.secondary_color.as_deref(), Some("#123456"));
        assert_eq!(
            assets.favicon.as_deref(),
            Some("https://example.com/favicon.ico")
        );
        assert_eq!(
            assets.og_image.as_deref(),
            Some("https://example.com/social.png")
        );
        assert_eq!(
            assets.apple_touch_icons,
            vec!["https://example.com/apple-icon-180.png".to_string()]
        );
        assert!(
            assets.fonts.iter().any(|f| f == "Fira Sans"),
            "got {:?}",
            assets.fonts
        );
        assert!(
            assets.fonts.iter().any(|f| f == "Roboto Slab"),
            "got {:?}",
            assets.fonts
        );
    }
}
