//! Important images delivered as CSS background images (`seomator:images-background-seo`).
//! Search engines index `<img>` content, not `background-image` URLs. The incumbent counts the
//! inline `style` background-image URLs (data: URLs and gradients left out) and reads the count:
//! one or none passes, two to five warn, more than five fail. webfold counts the background images
//! its layout engine found on the rendered page (`ImageBoxFact::is_css_background`), which also
//! includes background images set by a stylesheet; the thresholds are the incumbent's.

use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_rules::{finding, page_index};

/// Count at which the page warns.
pub(super) const WARN_AT: usize = 2;
/// Count above which the page fails.
pub(super) const FAIL_ABOVE: usize = 5;

/// Background images that are real URLs (not `data:` and not gradients) among the rendered
/// page's image boxes.
fn url_backgrounds(inputs: &SiteInputs, page: &CrawledPage) -> Vec<String> {
    let Some(layout) = page_index(inputs, page).and_then(|i| inputs.probes.layout.get(i)) else {
        return Vec::new();
    };
    layout
        .images
        .iter()
        .filter(|img| img.is_css_background)
        .filter_map(|img| img.src.clone())
        .filter(|url| !url.trim().is_empty() && !url.starts_with("data:"))
        .collect()
}

pub(super) fn page_checks(inputs: &SiteInputs, page: &CrawledPage, out: &mut Vec<Finding>) {
    let found = url_backgrounds(inputs, page);
    let severity = if found.len() > FAIL_ABOVE {
        SignalSeverity::Fail
    } else if found.len() >= WARN_AT {
        SignalSeverity::Warn
    } else {
        return;
    };
    let examples: Vec<String> = found
        .iter()
        .take(3)
        .map(|u| u.chars().take(80).collect())
        .collect();
    out.push(finding(
        "links",
        "LINK_CSS_BACKGROUND_IMAGES",
        severity,
        format!(
            "{} CSS background image(s) on the page; search engines do not index background-image content, so use <img> with alt text for important visuals (e.g. {})",
            found.len(),
            examples.join(", ")
        ),
        Some(&page.url),
        true,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_probe::layoutfacts::{ImageBoxFact, LayoutFacts};
    use crate::seo_rules::Probes;

    fn bg(src: &str) -> ImageBoxFact {
        ImageBoxFact {
            src: Some(src.to_string()),
            is_css_background: true,
            ..Default::default()
        }
    }

    fn run(images: Vec<ImageBoxFact>) -> Vec<Finding> {
        let page = CrawledPage {
            url: "https://ex.test/".into(),
            status: 200,
            ..Default::default()
        };
        let inputs = SiteInputs {
            start_url: page.url.clone(),
            pages: vec![page.clone()],
            probes: Probes {
                layout: vec![LayoutFacts {
                    images,
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        let mut out = Vec::new();
        page_checks(&inputs, &page, &mut out);
        out
    }

    fn many(n: usize) -> Vec<ImageBoxFact> {
        (0..n)
            .map(|i| bg(&format!("https://ex.test/h{i}.jpg")))
            .collect()
    }

    #[test]
    fn one_or_none_passes() {
        assert!(run(many(0)).is_empty());
        assert!(run(many(1)).is_empty());
    }

    #[test]
    fn two_to_five_warn() {
        let f = run(many(2));
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].severity, SignalSeverity::Warn);
        assert_eq!(f[0].code, "LINK_CSS_BACKGROUND_IMAGES");
        assert_eq!(run(many(5))[0].severity, SignalSeverity::Warn);
    }

    #[test]
    fn more_than_five_fail() {
        assert_eq!(run(many(6))[0].severity, SignalSeverity::Fail);
    }

    #[test]
    fn data_urls_and_plain_images_do_not_count() {
        let mut images: Vec<ImageBoxFact> =
            (0..4).map(|_| bg("data:image/png;base64,AAAA")).collect();
        images.push(ImageBoxFact {
            src: Some("https://ex.test/x.jpg".into()),
            is_css_background: false,
            ..Default::default()
        });
        assert!(run(images).is_empty());
    }
}
