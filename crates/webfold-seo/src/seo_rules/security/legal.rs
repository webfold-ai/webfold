//! Subprocessor disclosure heuristic. When third-party trackers are present on a commercial site,
//! a subprocessor list or a privacy page that names the vendors should exist. Heuristic: the
//! check reads crawled text and links only, and is not penalised.

use super::integrity::site::visible_text;
use super::*;
use crate::seo_rules::is_ok;

/// Tracking vendors: display name, words that name the vendor in prose, and markup needles that
/// show the vendor is loaded. All lowercase.
const VENDORS: [(&str, &[&str], &[&str]); 12] = [
    (
        "Google",
        &["google analytics", "google tag manager", "google"],
        &[
            "google-analytics.com",
            "googletagmanager.com",
            "doubleclick.net",
            "gtag(",
        ],
    ),
    (
        "Meta",
        &["meta pixel", "facebook"],
        &["connect.facebook.net", "facebook.net", "fbq("],
    ),
    ("Hotjar", &["hotjar"], &["hotjar.com"]),
    ("Microsoft Clarity", &["clarity"], &["clarity.ms"]),
    (
        "LinkedIn",
        &["linkedin"],
        &["snap.licdn.com", "px.ads.linkedin.com"],
    ),
    ("TikTok", &["tiktok"], &["analytics.tiktok.com"]),
    ("Criteo", &["criteo"], &["criteo.com"]),
    ("Mixpanel", &["mixpanel"], &["mixpanel.com"]),
    ("Segment", &["segment"], &["segment.com"]),
    ("Amplitude", &["amplitude"], &["amplitude.com"]),
    ("Heap", &["heap analytics"], &["heap.io"]),
    ("FullStory", &["fullstory"], &["fullstory.com"]),
];

/// Link or path words that show a commercial offer, for the gate.
const COMMERCIAL_WORDS: [&str; 5] = ["pricing", "plans", "enterprise", "contact sales", "/plans"];

/// Subprocessor-list words, in URLs and link text.
const SUBPROCESSOR_WORDS: [&str; 2] = ["subprocessor", "sub-processor"];

/// Site-level subprocessor disclosure check.
pub(super) fn subprocessor_findings(inputs: &SiteInputs) -> Vec<Finding> {
    let pages: Vec<&CrawledPage> = inputs.pages.iter().filter(|p| is_ok(p)).collect();
    if pages.is_empty() {
        return Vec::new();
    }
    let link_texts = || {
        pages.iter().flat_map(|p| {
            p.analysis
                .links
                .iter()
                .map(|l| format!("{} {}", l.href, l.text).to_ascii_lowercase())
        })
    };

    let commercial = link_texts().any(|t| COMMERCIAL_WORDS.iter().any(|w| t.contains(w)))
        || pages.iter().any(|p| {
            let path = p.url.to_ascii_lowercase();
            COMMERCIAL_WORDS.iter().any(|w| path.contains(w))
        });
    if !commercial {
        return Vec::new();
    }

    let lowers: Vec<String> = pages.iter().map(|p| p.html.to_ascii_lowercase()).collect();
    let detected: Vec<&(&str, &[&str], &[&str])> = VENDORS
        .iter()
        .filter(|(_, _, needles)| lowers.iter().any(|h| needles.iter().any(|n| h.contains(n))))
        .collect();
    if detected.is_empty() {
        return Vec::new();
    }

    let has_subprocessor_page = pages.iter().any(|p| {
        let path = p.url.to_ascii_lowercase();
        SUBPROCESSOR_WORDS.iter().any(|w| path.contains(w))
    });
    let has_subprocessor_link =
        link_texts().any(|t| SUBPROCESSOR_WORDS.iter().any(|w| t.contains(w)));
    if has_subprocessor_page || has_subprocessor_link {
        return Vec::new();
    }

    let privacy: Vec<(&CrawledPage, String)> = pages
        .iter()
        .zip(&lowers)
        .filter(|(p, _)| p.url.to_ascii_lowercase().contains("privacy"))
        .map(|(p, _)| (*p, visible_text(&p.html)))
        .collect();
    let names: Vec<&str> = detected.iter().map(|(name, _, _)| *name).collect();
    if privacy.is_empty() {
        return vec![finding(
            "legal",
            "LEGAL_SUBPROCESSOR_DISCLOSURE",
            SignalSeverity::Warn,
            format!(
                "Heuristic: third-party trackers ({}) on a commercial site, but no subprocessor list or privacy page was found among the crawled pages",
                names.join(", ")
            ),
            None,
            false,
        )];
    }
    let named = privacy.iter().any(|(_, text)| {
        detected
            .iter()
            .any(|(_, aliases, _)| aliases.iter().any(|a| text.contains(a)))
    });
    if named {
        return Vec::new();
    }
    vec![finding(
        "legal",
        "LEGAL_SUBPROCESSOR_DISCLOSURE",
        SignalSeverity::Warn,
        format!(
            "Heuristic: the privacy page names none of the detected third-party trackers ({})",
            names.join(", ")
        ),
        Some(privacy[0].0.url.as_str()),
        false,
    )]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo::Link;
    use crate::seo::SeoAnalysis;

    fn page(url: &str, html: &str, links: &[(&str, &str)]) -> CrawledPage {
        let analysis = SeoAnalysis {
            links: links
                .iter()
                .map(|(h, t)| Link {
                    href: h.to_string(),
                    text: t.to_string(),
                    internal: h.starts_with('/'),
                })
                .collect(),
            ..Default::default()
        };
        CrawledPage {
            url: url.to_string(),
            status: 200,
            html: html.to_string(),
            analysis,
            ..Default::default()
        }
    }

    const TRACKED: &str =
        r#"<script src="https://www.googletagmanager.com/gtm.js?id=GTM-1"></script>"#;

    #[test]
    fn commercial_site_with_tracker_and_no_disclosure_warns() {
        let home = page(
            "https://ex.test/",
            TRACKED,
            &[("https://ex.test/pricing", "Pricing")],
        );
        let inputs = SiteInputs {
            pages: vec![home],
            ..Default::default()
        };
        let f = subprocessor_findings(&inputs);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].code, "LEGAL_SUBPROCESSOR_DISCLOSURE");
        assert!(!f[0].penalized);
    }

    #[test]
    fn privacy_page_naming_the_vendor_passes() {
        let home = page(
            "https://ex.test/",
            TRACKED,
            &[
                ("https://ex.test/pricing", "Pricing"),
                ("/privacy", "Privacy"),
            ],
        );
        let privacy = page(
            "https://ex.test/privacy",
            "<p>We share data with Google Analytics.</p>",
            &[],
        );
        let inputs = SiteInputs {
            pages: vec![home, privacy],
            ..Default::default()
        };
        assert!(subprocessor_findings(&inputs).is_empty());
    }

    #[test]
    fn privacy_page_not_naming_vendor_warns() {
        let home = page(
            "https://ex.test/",
            TRACKED,
            &[("https://ex.test/pricing", "Pricing")],
        );
        let privacy = page("https://ex.test/privacy", "<p>We value you.</p>", &[]);
        let inputs = SiteInputs {
            pages: vec![home, privacy],
            ..Default::default()
        };
        let f = subprocessor_findings(&inputs);
        assert_eq!(f.len(), 1);
        assert!(f[0].message.contains("names none"));
    }

    #[test]
    fn no_commercial_offer_or_no_tracker_is_silent() {
        let blog = page("https://ex.test/", TRACKED, &[("/about", "About")]);
        let inputs = SiteInputs {
            pages: vec![blog],
            ..Default::default()
        };
        assert!(subprocessor_findings(&inputs).is_empty());
        let shop = page(
            "https://ex.test/",
            "<p>no trackers</p>",
            &[("/pricing", "Pricing")],
        );
        let inputs = SiteInputs {
            pages: vec![shop],
            ..Default::default()
        };
        assert!(subprocessor_findings(&inputs).is_empty());
    }
}
