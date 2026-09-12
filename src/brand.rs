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

fn meta_content(html: &str, name: &str) -> Option<String> {
    let escaped = regex::escape(name);
    let pattern = format!(r#"<meta\s[^>]*\bname=["']{}["'][^>]*>"#, escaped);
    let re = regex::Regex::new(&pattern).ok()?;
    re.captures(html)
        .and_then(|c| c.get(0))
        .and_then(|m| content_value(&html[m.start()..]))
}

fn meta_property(html: &str, prop: &str) -> Option<String> {
    let escaped = regex::escape(prop);
    let pattern = format!(r#"<meta\s[^>]*\bproperty=["']{}["'][^>]*>"#, escaped);
    let re = regex::Regex::new(&pattern).ok()?;
    re.captures(html)
        .and_then(|c| c.get(0))
        .and_then(|m| content_value(&html[m.start()..]))
}

fn content_value(tag: &str) -> Option<String> {
    let re = regex::Regex::new(r#""content"\s*=\s*["']([^"']*)["']"#).ok()?;
    re.captures(tag)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

fn extract_link_hrefs(html: &str, rel: &str) -> Vec<String> {
    let escaped_rel = regex::escape(rel);
    let pattern = format!(
        r#"<link[^>]+rel=["']{}["'][^>]+href=["']([^"']*)["'][^>]*>"#,
        escaped_rel
    );
    let re = regex::Regex::new(&pattern).unwrap();
    re.captures_iter(html)
        .filter_map(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .collect()
}

fn extract_font_families(html: &str) -> Vec<String> {
    let re = regex::Regex::new(r"(?i)font-family\s*:\s*([^;}\n]+)").unwrap();
    re.captures_iter(html)
        .filter_map(|c| c.get(1))
        .map(|m| {
            m.as_str()
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty())
        .collect()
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
    let re = regex::Regex::new(r"family=([^&:]+)").unwrap();
    re.captures(url)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().replace('+', " "))
        .unwrap_or_else(|| url.to_string())
}
