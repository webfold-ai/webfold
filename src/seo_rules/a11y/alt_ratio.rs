//! Alt-text coverage of the images that need a description (ansvisor:alt-text). An image needs
//! one unless its alt is empty, its role is presentation or none, or it is aria-hidden. Pass at
//! 80% or more with non-empty alt, warn at 50% to 79%, fail below 50%; no such image means
//! nothing to judge.

use super::html::Doc;
use super::rules::is_presentational;
use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding};
use crate::seo_rules::finding;

/// Findings for one page's images. Empty when the page has no image that needs a description.
pub(super) fn findings(doc: &Doc, page: &CrawledPage) -> Vec<Finding> {
    let mut needing = 0usize;
    let mut described = 0usize;
    for i in doc.all() {
        if doc.tag(i) != "img" {
            continue;
        }
        let decorative = doc.attr(i, "alt").is_some_and(|a| a.trim().is_empty())
            || is_presentational(doc, i)
            || doc
                .attr(i, "aria-hidden")
                .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
        if decorative {
            continue;
        }
        needing += 1;
        if doc.attr(i, "alt").is_some_and(|a| !a.trim().is_empty()) {
            described += 1;
        }
    }
    if needing == 0 {
        return Vec::new();
    }
    let pct = described * 100 / needing;
    if pct >= 80 {
        return Vec::new();
    }
    let severity = if pct >= 50 {
        SignalSeverity::Warn
    } else {
        SignalSeverity::Fail
    };
    vec![finding(
        "accessibility",
        "A11Y_ALT_TEXT_RATIO",
        severity,
        format!("{described} of {needing} image(s) that need a description have alt text ({pct}%; 80% expected)"),
        Some(&page.url),
        false,
    )]
}

#[cfg(test)]
mod tests {
    use super::super::html::parse;
    use super::findings;
    use crate::seo_audit::CrawledPage;

    fn run(html: &str) -> Vec<&'static str> {
        let page = CrawledPage {
            url: "https://example.com/p".into(),
            status: 200,
            html: html.into(),
            ..Default::default()
        };
        findings(&parse(html), &page)
            .iter()
            .map(|f| f.code)
            .collect()
    }

    #[test]
    fn no_image_needing_a_description_is_not_judged() {
        assert!(
            run("<p>text</p><img src=a.png alt=\"\"><img src=b.png aria-hidden=\"true\">")
                .is_empty()
        );
    }

    #[test]
    fn coverage_bands_are_pass_warn_and_fail() {
        let all = "<img src=a alt=\"x\"><img src=b alt=\"y\"><img src=c alt=\"z\"><img src=d alt=\"w\"><img src=e alt=\"v\">";
        assert!(run(all).is_empty());
        let three_of_four =
            "<img src=a alt=\"x\"><img src=b alt=\"y\"><img src=c alt=\"z\"><img src=d>";
        assert_eq!(run(three_of_four), vec!["A11Y_ALT_TEXT_RATIO"]);
        let one_of_four = "<img src=a alt=\"x\"><img src=b><img src=c><img src=d>";
        assert_eq!(run(one_of_four), vec!["A11Y_ALT_TEXT_RATIO"]);
    }
}
