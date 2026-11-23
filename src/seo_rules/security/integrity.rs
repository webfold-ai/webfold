//! Site-integrity heuristics that judge one page: brand impersonation, phishing-kit markup, and a
//! fake sign-in overlay. Every finding here is a heuristic, labelled as one, and not penalised.
//! The site-wide comparisons (chrome, template, cloaking, doorway) live in `integrity/site.rs`.

use super::*;
use crate::seo_probe::layoutfacts::LayoutFacts;

pub(super) mod site;

pub(super) use site::{
    chrome_outlier_findings, cloaking_findings, doorway_findings, template_findings,
};

/// Brands and the domains they own. A sign-in or login page naming a brand but hosted elsewhere
/// is the heuristic signal.
const BRANDS: [(&str, &[&str]); 13] = [
    ("PayPal", &["paypal.com", "paypalobjects.com"]),
    (
        "Microsoft",
        &[
            "microsoft.com",
            "live.com",
            "office.com",
            "microsoftonline.com",
            "outlook.com",
            "azure.com",
            "windows.net",
        ],
    ),
    (
        "Google",
        &[
            "google.com",
            "gmail.com",
            "googleapis.com",
            "gstatic.com",
            "youtube.com",
            "googleusercontent.com",
        ],
    ),
    ("Apple", &["apple.com", "icloud.com"]),
    ("Amazon", &["amazon.com", "amazonaws.com", "amazon.co.uk"]),
    (
        "Facebook",
        &["facebook.com", "fb.com", "meta.com", "instagram.com"],
    ),
    ("Netflix", &["netflix.com"]),
    ("DocuSign", &["docusign.com", "docusign.net"]),
    ("Dropbox", &["dropbox.com"]),
    ("Adobe", &["adobe.com"]),
    ("Coinbase", &["coinbase.com"]),
    ("Chase", &["chase.com"]),
    ("Wells Fargo", &["wellsfargo.com"]),
];

/// Sign-in phrasings that name a brand, in lowercase.
const SIGNIN_PHRASES: [&str; 6] = [
    "sign in with ",
    "log in with ",
    "login with ",
    "continue with ",
    "sign in to ",
    "log in to ",
];

/// Path fragments of pages that legitimately hold a sign-in form.
const SIGNIN_PATHS: [&str; 6] = ["login", "signin", "sign-in", "log-in", "auth", "account"];

/// File names that phishing kits use to store or relay captured form data.
const KIT_MARKERS: [&str; 5] = [
    "rezult.txt",
    "rezults.txt",
    "/gate.php",
    "sendmail.php",
    "/mailer.php",
];

/// Brand-impersonation heuristics for one page. Two signals, each one finding at most:
/// a sign-in link naming a brand whose target is neither this host nor the brand's domain, and
/// a page title naming a brand, served from a host the brand does not own, with a password field.
pub(super) fn brand_findings(page: &CrawledPage, doc: &Doc, url: Option<&str>) -> Vec<Finding> {
    let mut out = Vec::new();
    let page_host = host_of(&page.url);
    let mut link_hit: Option<String> = None;
    'links: for link in &page.analysis.links {
        let text = link.text.to_ascii_lowercase();
        let href = link.href.as_str();
        if !(starts_with_ci(href, "http://") || starts_with_ci(href, "https://")) {
            continue;
        }
        let target = host_of(href);
        for (brand, domains) in BRANDS {
            let needle = brand.to_ascii_lowercase();
            let names_brand = SIGNIN_PHRASES
                .iter()
                .any(|p| text.contains(&format!("{p}{needle}")));
            if names_brand && target != page_host && !owned_by(&target, domains) {
                link_hit = Some(format!("\"{}\" links to {target}", link.text.trim()));
                break 'links;
            }
        }
    }
    if let Some(hit) = link_hit {
        out.push(finding(
            "security",
            "SECURITY_BRAND_IMPERSONATION",
            SignalSeverity::Warn,
            format!(
                "Heuristic: brand sign-in link points away from the brand and this host: {hit}"
            ),
            url,
            false,
        ));
    }

    if password_field_count(doc) > 0 {
        let title = page.analysis.title.to_ascii_lowercase();
        for (brand, domains) in BRANDS {
            let needle = brand.to_ascii_lowercase();
            if contains_word(&title, &needle) && !owned_by(&page_host, domains) {
                out.push(finding(
                    "security",
                    "SECURITY_BRAND_IMPERSONATION",
                    SignalSeverity::Warn,
                    format!(
                        "Heuristic: page titled for {brand} has a password field and is served from {page_host}"
                    ),
                    url,
                    false,
                ));
                break;
            }
        }
    }
    out
}

/// Phishing-kit file names in a page's markup. A heuristic: the names are common in kits and
/// rare in legitimate sites.
pub(super) fn kit_signature_finding(doc: &Doc, url: Option<&str>) -> Option<Finding> {
    let hits: Vec<&str> = KIT_MARKERS
        .iter()
        .copied()
        .filter(|m| doc.lower.contains(m))
        .collect();
    (!hits.is_empty()).then(|| {
        finding(
            "integrity",
            "INTEGRITY_KIT_SIGNATURE",
            SignalSeverity::Warn,
            format!(
                "Heuristic: markup names phishing-kit file(s) {}",
                hits.join(", ")
            ),
            url,
            false,
        )
    })
}

/// A fixed or sticky element that covers most of the mobile viewport, on a page with a password
/// field outside a sign-in path. The heuristic is that the overlay stands in for a sign-in wall.
/// Layout is judged at the mobile viewport only.
pub(super) fn fake_auth_overlay_finding(
    page: &CrawledPage,
    layout: Option<&LayoutFacts>,
    doc: &Doc,
    url: Option<&str>,
) -> Option<Finding> {
    const COVER: f64 = 0.8;
    let layout = layout?;
    if password_field_count(doc) == 0 {
        return None;
    }
    let path = super::api::path_of(&page.url).to_ascii_lowercase();
    if SIGNIN_PATHS.iter().any(|p| path.contains(p)) {
        return None;
    }
    let cover = layout
        .fixed_overlays
        .iter()
        .find(|o| o.viewport_coverage >= COVER)?;
    Some(finding(
        "integrity",
        "INTEGRITY_FAKE_AUTH_OVERLAY",
        SignalSeverity::Warn,
        format!(
            "Heuristic: fixed element {} covers {:.0}% of the mobile viewport on a page with a password field (mobile layout only)",
            short(&cover.selector, 80),
            cover.viewport_coverage * 100.0
        ),
        url,
        false,
    ))
}

/// True when `host` is one of `domains` or a subdomain of one.
fn owned_by(host: &str, domains: &[&str]) -> bool {
    domains
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// True when `word` occurs in `text` bounded by non-alphanumeric characters.
fn contains_word(text: &str, word: &str) -> bool {
    let bytes = text.as_bytes();
    let mut from = 0;
    while let Some(pos) = text.get(from..).and_then(|s| s.find(word)) {
        let start = from + pos;
        let end = start + word.len();
        let before_ok = start == 0 || !bytes[start - 1].is_ascii_alphanumeric();
        let after_ok = end >= bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        from = start + 1;
        if from >= bytes.len() {
            break;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo::SeoAnalysis;
    use crate::seo_probe::layoutfacts::OverlayFact;

    fn page(url: &str, title: &str, html: &str) -> CrawledPage {
        let mut analysis = SeoAnalysis {
            title: title.to_string(),
            ..Default::default()
        };
        analysis.links.clear();
        CrawledPage {
            url: url.to_string(),
            status: 200,
            analysis,
            html: html.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn brand_title_on_foreign_host_with_password_is_flagged() {
        let html = r#"<form><input type="password"></form>"#;
        let p = page(
            "https://paypal-verify.example/login",
            "PayPal Secure Login",
            html,
        );
        let f = brand_findings(&p, &Doc::parse(html), Some(&p.url));
        assert_eq!(f.len(), 1);
        assert!(!f[0].penalized);
        assert!(f[0].message.starts_with("Heuristic"));
    }

    #[test]
    fn brand_title_on_owner_domain_is_not_flagged() {
        let html = r#"<form><input type="password"></form>"#;
        let p = page("https://www.paypal.com/signin", "PayPal Login", html);
        assert!(brand_findings(&p, &Doc::parse(html), None).is_empty());
    }

    #[test]
    fn word_match_does_not_fire_inside_other_words() {
        let html = r#"<form><input type="password"></form>"#;
        let p = page("https://shop.example/", "Purchase history", html);
        assert!(brand_findings(&p, &Doc::parse(html), None).is_empty());
    }

    #[test]
    fn kit_file_name_is_flagged() {
        let html = r#"<form action="gate.php"><input name="rezult.txt"></form>"#;
        let f = kit_signature_finding(&Doc::parse(html), None);
        assert!(f.is_some_and(|f| f.code == "INTEGRITY_KIT_SIGNATURE"));
        assert!(kit_signature_finding(&Doc::parse("<p>hello</p>"), None).is_none());
    }

    #[test]
    fn overlay_covering_viewport_on_password_page_is_flagged() {
        let html = r#"<input type="password">"#;
        let p = page("https://ex.test/offers", "Offers", html);
        let layout = LayoutFacts {
            fixed_overlays: vec![OverlayFact {
                selector: "div.wall".into(),
                viewport_coverage: 0.95,
            }],
            ..Default::default()
        };
        let f = fake_auth_overlay_finding(&p, Some(&layout), &Doc::parse(html), None);
        assert!(f.is_some_and(|f| f.code == "INTEGRITY_FAKE_AUTH_OVERLAY"));
        // Same overlay on a real sign-in path is expected.
        let login = page("https://ex.test/login", "Login", html);
        assert!(
            fake_auth_overlay_finding(&login, Some(&layout), &Doc::parse(html), None).is_none()
        );
        // No password field, no finding.
        let plain = page("https://ex.test/offers", "Offers", "<p>x</p>");
        assert!(
            fake_auth_overlay_finding(&plain, Some(&layout), &Doc::parse("<p>x</p>"), None)
                .is_none()
        );
    }

    #[test]
    fn contains_word_respects_boundaries() {
        assert!(contains_word("paypal login", "paypal"));
        assert!(!contains_word("paypalx", "paypal"));
        assert!(contains_word("xpaypal paypal", "paypal"));
    }
}
