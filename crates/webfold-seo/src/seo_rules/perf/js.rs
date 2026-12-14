//! Rendered-page checks: script errors and links that exist only after scripts run. Both read
//! `probes.render`, which is webfold's own script runtime. Its errors can reflect a browser API the
//! engine does not implement, so the messages say the errors came from webfold's engine.

use super::*;

/// Errors shown in a message before the rest are counted.
const SHOWN_ERRORS: usize = 3;

/// The rendered facts for a page, when the page was rendered without error.
fn rendered_of<'a>(
    inputs: &'a SiteInputs,
    page: &CrawledPage,
) -> Option<&'a crate::seo_probe::render::RenderFacts> {
    let r = inputs.probes.render.get(page_index(inputs, page)?)?;
    (r.error.is_none() && r.ran).then_some(r)
}

pub(super) fn checks(
    inputs: &SiteInputs,
    page: &CrawledPage,
    url: Option<&str>,
    out: &mut Vec<Finding>,
) {
    let Some(r) = rendered_of(inputs, page) else {
        return;
    };
    if !r.js_errors.is_empty() {
        let shown: Vec<String> = r
            .js_errors
            .iter()
            .take(SHOWN_ERRORS)
            .map(|e| e.chars().take(160).collect())
            .collect();
        let more = r.js_errors.len().saturating_sub(SHOWN_ERRORS);
        let tail = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        out.push(finding(
            CATEGORY,
            "JS_CONSOLE_ERRORS",
            SignalSeverity::Warn,
            format!(
                "webfold's script runtime reported {} uncaught script exception(s) while rendering this page{tail}: {} (the engine may lack a browser API the page uses)",
                r.js_errors.len(),
                shown.join(" | ")
            ),
            url,
            false,
        ));
    }
    if !r.links_added_by_script.is_empty() {
        warn(
            out,
            "JS_RENDERED_LINKS_ONLY",
            url,
            false,
            format!(
                "{} link(s) exist only after scripts run, not in the HTML: {}",
                r.links_added_by_script.len(),
                list(&r.links_added_by_script, 5)
            ),
        );
    }
}
