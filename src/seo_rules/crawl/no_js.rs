//! Main text without JavaScript against the rendered main text (`ansvisor:no-js-content`).
//!
//! The share of the rendered text that the HTML before scripts does not contain is the hidden
//! share. A crawler that runs no scripts reads only the static part. Thresholds are the
//! incumbent's: pass at 10% or less hidden, warn up to 30%, fail above; not applicable under 50
//! main words, or when the page was not rendered. Facts: `RenderFacts::static_text_len` and
//! `rendered_text_len` (visible characters, same counting rule), and the rendered analysis word
//! count.

use crate::seo::SignalSeverity;
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_rules::{finding, page_index};

/// Main-text words the rendered page needs for the comparison to say anything.
const MIN_MAIN_WORDS: usize = 50;
/// Hidden share up to which the page passes.
const PASS_UP_TO: f64 = 0.10;
/// Hidden share up to which the page warns; above it, the page fails.
const WARN_UP_TO: f64 = 0.30;

/// The share of rendered text that is missing from the static HTML, or `None` when the comparison
/// does not apply.
pub(super) fn hidden_share(
    static_len: usize,
    rendered_len: usize,
    main_words: usize,
) -> Option<f64> {
    if rendered_len == 0 || main_words < MIN_MAIN_WORDS {
        return None;
    }
    let hidden = rendered_len.saturating_sub(static_len);
    Some(hidden as f64 / rendered_len as f64)
}

pub(super) fn no_js_findings(inputs: &SiteInputs, page: &CrawledPage, out: &mut Vec<Finding>) {
    let Some(i) = page_index(inputs, page) else {
        return;
    };
    let Some(render) = inputs.probes.render.get(i) else {
        return;
    };
    if !render.ran || render.error.is_some() {
        return;
    }
    let Some(rendered) = render.rendered.as_ref() else {
        return;
    };
    let Some(share) = hidden_share(
        render.static_text_len,
        render.rendered_text_len,
        rendered.word_count,
    ) else {
        return;
    };
    let (severity, penalized) = if share <= PASS_UP_TO {
        return;
    } else if share <= WARN_UP_TO {
        (SignalSeverity::Warn, true)
    } else {
        (SignalSeverity::Fail, true)
    };
    out.push(finding(
        "crawl",
        "CRAWL_NO_JS_CONTENT",
        severity,
        format!(
            "{}% of the main text ({} of {} characters) is not in the HTML a crawler that runs no JavaScript reads",
            (share * 100.0).round() as u32,
            render.rendered_text_len.saturating_sub(render.static_text_len),
            render.rendered_text_len
        ),
        Some(&page.url),
        penalized,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo::SeoAnalysis;
    use crate::seo_probe::render::RenderFacts;
    use crate::seo_rules::Probes;

    fn run(static_len: usize, rendered_len: usize, words: usize, ran: bool) -> Vec<Finding> {
        let page = CrawledPage {
            url: "https://ex.test/a".into(),
            status: 200,
            ..Default::default()
        };
        let render = RenderFacts {
            ran,
            static_text_len: static_len,
            rendered_text_len: rendered_len,
            rendered: Some(SeoAnalysis {
                word_count: words,
                ..Default::default()
            }),
            ..Default::default()
        };
        let inputs = SiteInputs {
            start_url: page.url.clone(),
            pages: vec![page.clone()],
            probes: Probes {
                render: vec![render],
                ..Default::default()
            },
            ..Default::default()
        };
        let mut out = Vec::new();
        no_js_findings(&inputs, &page, &mut out);
        out
    }

    #[test]
    fn fully_static_page_is_silent() {
        assert!(run(1000, 1000, 200, true).is_empty());
        // Ten per cent hidden still passes.
        assert!(run(900, 1000, 200, true).is_empty());
    }

    #[test]
    fn warns_between_ten_and_thirty_per_cent() {
        let f = run(800, 1000, 200, true);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].code, "CRAWL_NO_JS_CONTENT");
        assert_eq!(f[0].severity, SignalSeverity::Warn);
    }

    #[test]
    fn fails_above_thirty_per_cent() {
        let f = run(500, 1000, 200, true);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].severity, SignalSeverity::Fail);
        assert!(f[0].message.contains("50%"));
    }

    #[test]
    fn short_or_unrendered_pages_are_not_applicable() {
        assert!(run(0, 1000, 49, true).is_empty());
        assert!(run(0, 1000, 200, false).is_empty());
        assert!(run(0, 0, 200, true).is_empty());
    }
}
