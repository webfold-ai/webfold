//! Console facts from webfold's own engine run of each page (`probes.render[i]`). These are the
//! errors and deprecation notices the page's scripts produced when webfold ran them. They are not
//! DevTools output: the engine's console is the source, so a page that the engine cannot run
//! reports nothing.

use super::*;

/// Most error messages quoted in one finding.
const QUOTED_ERRORS: usize = 3;

/// Console errors the engine recorded while running the page's scripts.
pub(super) fn console_error_finding(
    inputs: &SiteInputs,
    page: &CrawledPage,
    url: Option<&str>,
) -> Option<Finding> {
    let render = inputs
        .probes
        .render
        .get(crate::seo_rules::page_index(inputs, page)?)?;
    if !render.ran || render.js_errors.is_empty() {
        return None;
    }
    let shown: Vec<String> = render
        .js_errors
        .iter()
        .take(QUOTED_ERRORS)
        .map(|e| short(e, 120))
        .collect();
    Some(finding(
        "js_rendering",
        "SECURITY_CONSOLE_ERRORS",
        SignalSeverity::Warn,
        format!(
            "{} console error(s) while the engine ran the page's scripts: {}",
            render.js_errors.len(),
            shown.join(" | ")
        ),
        url,
        false,
    ))
}

/// Deprecation notices the engine's console recorded for the page. A heuristic: it matches the
/// word "deprecated" in console lines, so a script that prints the word itself also matches.
pub(super) fn deprecation_finding(
    inputs: &SiteInputs,
    page: &CrawledPage,
    url: Option<&str>,
) -> Option<Finding> {
    let render = inputs
        .probes
        .render
        .get(crate::seo_rules::page_index(inputs, page)?)?;
    if !render.ran {
        return None;
    }
    let hits: Vec<String> = render
        .console
        .iter()
        .filter(|line| line.to_ascii_lowercase().contains("deprecat"))
        .map(|line| short(line, 120))
        .collect();
    if hits.is_empty() {
        return None;
    }
    Some(finding(
        "js_rendering",
        "SECURITY_DEPRECATION_WARNING",
        SignalSeverity::Warn,
        format!(
            "Heuristic: {} console line(s) mention a deprecated API: {}",
            hits.len(),
            hits.iter()
                .take(QUOTED_ERRORS)
                .cloned()
                .collect::<Vec<_>>()
                .join(" | ")
        ),
        url,
        false,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_probe::render::RenderFacts;
    use crate::seo_rules::Probes;

    fn inputs_with(render: RenderFacts) -> (SiteInputs, CrawledPage) {
        let page = CrawledPage {
            url: "https://ex.test/".into(),
            status: 200,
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
        (inputs, page)
    }

    #[test]
    fn engine_errors_warn_and_clean_run_is_silent() {
        let (i, p) = inputs_with(RenderFacts {
            ran: true,
            js_errors: vec!["ReferenceError: x is not defined".into()],
            ..Default::default()
        });
        let f = console_error_finding(&i, &p, None);
        assert!(f.is_some_and(|f| f.code == "SECURITY_CONSOLE_ERRORS" && !f.penalized));
        let (clean, p2) = inputs_with(RenderFacts {
            ran: true,
            ..Default::default()
        });
        assert!(console_error_finding(&clean, &p2, None).is_none());
    }

    #[test]
    fn deprecation_line_is_a_heuristic_warning() {
        let (i, p) = inputs_with(RenderFacts {
            ran: true,
            console: vec!["warn: 'escape' is deprecated".into(), "log: hi".into()],
            ..Default::default()
        });
        let f = deprecation_finding(&i, &p, None);
        assert!(f.is_some_and(|f| f.message.starts_with("Heuristic")));
    }

    #[test]
    fn unrendered_page_reports_nothing() {
        let (i, p) = inputs_with(RenderFacts::default());
        assert!(console_error_finding(&i, &p, None).is_none());
        assert!(deprecation_finding(&i, &p, None).is_none());
    }
}
