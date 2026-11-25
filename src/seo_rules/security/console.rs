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
    if !render.ran {
        return None;
    }
    // Every console call and uncaught exception the engine recorded at level `error`.
    let errors: Vec<&str> = render
        .console_entries
        .iter()
        .filter(|e| e.level == "error")
        .map(|e| e.text.as_str())
        .collect();
    if errors.is_empty() {
        return None;
    }
    let shown: Vec<String> = errors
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
            errors.len(),
            shown.join(" | ")
        ),
        url,
        false,
    ))
}

/// Deprecation notices for the page: console calls whose text contains "deprecated", and the
/// deprecated APIs named in the scripts' text (`deprecated_apis`). A heuristic: a script that prints
/// the word itself also matches, and an API name in a comment matches too.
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
    // Console lines (text without the level prefix) and the APIs the scripts' text names.
    let mut hits: Vec<String> = render
        .console_entries
        .iter()
        .filter(|e| e.text.to_ascii_lowercase().contains("deprecat"))
        .map(|e| short(&e.text, 120))
        .collect();
    hits.extend(render.deprecated_apis.iter().map(|api| short(api, 120)));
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
    use crate::seo_probe::render::{ConsoleEntry, RenderFacts};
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
            console_entries: vec![ConsoleEntry {
                level: "error".into(),
                source: "exception".into(),
                text: "ReferenceError: x is not defined".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        let f = console_error_finding(&i, &p, None);
        assert!(f.is_some_and(|f| f.code == "SECURITY_CONSOLE_ERRORS" && !f.penalized));
        let (clean, p2) = inputs_with(RenderFacts {
            ran: true,
            console_entries: vec![ConsoleEntry {
                level: "log".into(),
                source: "console.log".into(),
                text: "hi".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        assert!(console_error_finding(&clean, &p2, None).is_none());
    }

    #[test]
    fn deprecation_line_is_a_heuristic_warning() {
        let (i, p) = inputs_with(RenderFacts {
            ran: true,
            console_entries: vec![
                ConsoleEntry {
                    level: "warning".into(),
                    source: "console.warn".into(),
                    text: "'escape' is deprecated".into(),
                    ..Default::default()
                },
                ConsoleEntry {
                    level: "log".into(),
                    source: "console.log".into(),
                    text: "hi".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        });
        let f = deprecation_finding(&i, &p, None);
        assert!(f.is_some_and(|f| f.message.starts_with("Heuristic")));
    }

    #[test]
    fn deprecated_api_in_script_text_warns() {
        let (i, p) = inputs_with(RenderFacts {
            ran: true,
            deprecated_apis: vec!["document.write".into()],
            ..Default::default()
        });
        assert!(deprecation_finding(&i, &p, None).is_some());
    }

    #[test]
    fn warn_prefix_in_text_is_not_a_level() {
        // A `warn: ` prefix is no longer the level: only `level == "error"` counts for errors.
        let (i, p) = inputs_with(RenderFacts {
            ran: true,
            console_entries: vec![ConsoleEntry {
                level: "warning".into(),
                source: "console.warn".into(),
                text: "error: looks bad".into(),
                ..Default::default()
            }],
            ..Default::default()
        });
        assert!(console_error_finding(&i, &p, None).is_none());
    }

    #[test]
    fn unrendered_page_reports_nothing() {
        let (i, p) = inputs_with(RenderFacts::default());
        assert!(console_error_finding(&i, &p, None).is_none());
        assert!(deprecation_finding(&i, &p, None).is_none());
    }
}
