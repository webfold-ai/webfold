//! Tech-stack fingerprinting — another web-check (34.9k★) check category webfold didn't have
//! (see `docs/SWOT-BROWSERSKILL-WEBCHECK-BROWSERPANE.md`). Plain substring matching against
//! the already-fetched HTML and response headers — no new network call, no regex (sidesteps
//! this crate's existing `regex` feature-flag gap — see `brand.rs`'s test failures — rather
//! than depending on it).
//!
//! **Honest scope**: a real but modest fingerprint set (~20 signals across CMS/framework/
//! analytics/CDN/hosting categories), not a Wappalyzer-scale database (thousands of
//! signatures, versioned, community-maintained). Named per finding so a caller can see exactly
//! what matched, not just a label.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TechCategory {
    Cms,
    JsFramework,
    CssFramework,
    Analytics,
    Ecommerce,
    Cdn,
    Server,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TechFinding {
    pub name: &'static str,
    pub category: TechCategory,
    /// The literal substring that matched, so a caller can verify the detection isn't a
    /// false positive from an unrelated string that happens to contain the needle.
    pub matched_on: String,
}

/// (name, category, needle) checked as a case-insensitive substring of the page's HTML.
const HTML_SIGNALS: &[(&str, TechCategory, &str)] = &[
    ("WordPress", TechCategory::Cms, "wp-content"),
    ("WordPress", TechCategory::Cms, "wp-includes"),
    ("Drupal", TechCategory::Cms, "drupal.settings"),
    ("Joomla", TechCategory::Cms, "/media/jui/"),
    ("Ghost", TechCategory::Cms, "content=\"ghost"),
    ("Webflow", TechCategory::Cms, "data-wf-site"),
    ("Squarespace", TechCategory::Cms, "static1.squarespace.com"),
    ("Wix", TechCategory::Cms, "static.wixstatic.com"),
    ("Next.js", TechCategory::JsFramework, "__next_data__"),
    ("Next.js", TechCategory::JsFramework, "/_next/static"),
    ("Nuxt.js", TechCategory::JsFramework, "__nuxt"),
    ("React", TechCategory::JsFramework, "data-reactroot"),
    (
        "React",
        TechCategory::JsFramework,
        "__react_devtools_global_hook__",
    ),
    ("Vue.js", TechCategory::JsFramework, "data-v-app"),
    ("jQuery", TechCategory::JsFramework, "jquery.min.js"),
    ("jQuery", TechCategory::JsFramework, "jquery.js"),
    ("Svelte", TechCategory::JsFramework, "svelte-hmr"),
    ("Bootstrap", TechCategory::CssFramework, "bootstrap.min.css"),
    ("Bootstrap", TechCategory::CssFramework, "bootstrap.min.js"),
    (
        "Tailwind CSS",
        TechCategory::CssFramework,
        "tailwind.min.css",
    ),
    (
        "Google Analytics",
        TechCategory::Analytics,
        "google-analytics.com",
    ),
    ("Google Analytics", TechCategory::Analytics, "gtag("),
    (
        "Google Tag Manager",
        TechCategory::Analytics,
        "googletagmanager.com",
    ),
    (
        "Meta Pixel",
        TechCategory::Analytics,
        "connect.facebook.net",
    ),
    (
        "Plausible Analytics",
        TechCategory::Analytics,
        "plausible.io/js",
    ),
    ("Shopify", TechCategory::Ecommerce, "cdn.shopify.com"),
    ("Shopify", TechCategory::Ecommerce, "shopify.theme"),
    ("WooCommerce", TechCategory::Ecommerce, "woocommerce"),
    ("Magento", TechCategory::Ecommerce, "mage/cookies.js"),
];

/// (name, category, header-name substring, value substring) checked against response headers.
/// The header-name filter runs first so e.g. a `Server` check doesn't match an unrelated
/// header that happens to contain the value substring.
const HEADER_SIGNALS: &[(&str, TechCategory, &str, &str)] = &[
    ("Cloudflare", TechCategory::Cdn, "cf-ray", ""),
    ("Cloudflare", TechCategory::Cdn, "server", "cloudflare"),
    ("Fastly", TechCategory::Cdn, "x-served-by", "cache-"),
    ("Fastly", TechCategory::Cdn, "via", "fastly"),
    ("Vercel", TechCategory::Cdn, "server", "vercel"),
    ("Netlify", TechCategory::Cdn, "server", "netlify"),
    ("Nginx", TechCategory::Server, "server", "nginx"),
    ("Apache", TechCategory::Server, "server", "apache"),
    ("PHP", TechCategory::Server, "x-powered-by", "php"),
    ("ASP.NET", TechCategory::Server, "x-powered-by", "asp.net"),
    ("Express", TechCategory::Server, "x-powered-by", "express"),
];

/// Fingerprint `html`/`headers` against the known signal tables above. Dedupes by `name` —
/// several needles can point at the same technology (e.g. two WordPress paths); a caller
/// wants one `WordPress` finding, not two.
pub fn analyze(html: &str, headers: &[(String, String)]) -> Vec<TechFinding> {
    let html_lower = html.to_ascii_lowercase();
    let mut findings: Vec<TechFinding> = Vec::new();

    for &(name, category, needle) in HTML_SIGNALS {
        if findings.iter().any(|f| f.name == name) {
            continue;
        }
        if html_lower.contains(needle) {
            findings.push(TechFinding {
                name,
                category,
                matched_on: needle.to_string(),
            });
        }
    }

    for &(name, category, header_needle, value_needle) in HEADER_SIGNALS {
        if findings.iter().any(|f| f.name == name) {
            continue;
        }
        for (h, v) in headers {
            if !h.to_ascii_lowercase().contains(header_needle) {
                continue;
            }
            if value_needle.is_empty() || v.to_ascii_lowercase().contains(value_needle) {
                findings.push(TechFinding {
                    name,
                    category,
                    matched_on: format!("{h}: {v}"),
                });
                break;
            }
        }
    }

    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_wordpress_from_html() {
        let html = r#"<link rel="stylesheet" href="/wp-content/themes/foo/style.css">"#;
        let findings = analyze(html, &[]);
        assert!(findings.iter().any(|f| f.name == "WordPress"));
    }

    #[test]
    fn dedupes_multiple_matching_needles_for_the_same_technology() {
        let html = "wp-content and also wp-includes on the same page";
        let findings = analyze(html, &[]);
        assert_eq!(findings.iter().filter(|f| f.name == "WordPress").count(), 1);
    }

    #[test]
    fn detects_cloudflare_from_headers_case_insensitively() {
        let headers = vec![("CF-RAY".to_string(), "abc123".to_string())];
        let findings = analyze("<html></html>", &headers);
        assert!(findings.iter().any(|f| f.name == "Cloudflare"));
    }

    #[test]
    fn header_signal_requires_matching_header_name_not_just_value_substring() {
        // "nginx" in the value of a header whose NAME contains "server" (case-insensitively)
        // should match; the same value under an unrelated header name should not, and must
        // never bleed into an unrelated signal (php) just because some substring overlaps.
        let matching = vec![("X-Server".to_string(), "nginx/1.18.0".to_string())];
        let findings = analyze("<html></html>", &matching);
        assert!(findings.iter().any(|f| f.name == "Nginx"));
        assert!(!findings.iter().any(|f| f.name == "PHP"));

        let non_matching = vec![("X-Cache".to_string(), "HIT from nginx-edge".to_string())];
        let findings = analyze("<html></html>", &non_matching);
        assert!(
            !findings.iter().any(|f| f.name == "Nginx"),
            "a header whose NAME doesn't contain 'server' must not match, even if its value does"
        );
    }

    #[test]
    fn no_matches_on_plain_html() {
        let findings = analyze("<html><body>Hello</body></html>", &[]);
        assert!(findings.is_empty());
    }
}
