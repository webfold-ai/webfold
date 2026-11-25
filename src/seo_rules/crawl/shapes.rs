//! Two URL shapes the network probes requested from the start page: the upper-cased path (which
//! should redirect to lowercase) and the AMP twin (which should load and point back to the page).
//! Both come from `probes.net.url_shapes`; a probe that failed to request is never judged.

use crate::crawl_plan::{normalize, resolve};
use crate::seo::SignalSeverity;
use crate::seo_audit::{Finding, SiteInputs};
use crate::seo_probe::net::UrlShapeFact;

use super::push;

pub(super) fn site_checks(inputs: &SiteInputs) -> Vec<Finding> {
    let mut out = Vec::new();
    let shapes = &inputs.probes.net.url_shapes;
    if let Some(p) = shapes.iter().find(|s| s.probe == "uppercase_path") {
        if p.error.is_none() && (200..300).contains(&p.status) {
            push(
                &mut out,
                "REDIRECT_CASE_NORMALIZATION",
                SignalSeverity::Warn,
                false,
                None,
                format!(
                    "{} answers HTTP {} without redirecting to its lowercase form, so the page exists at two addresses",
                    p.url, p.status
                ),
            );
        }
    }
    if let Some(p) = shapes.iter().find(|s| s.probe == "amp_twin") {
        if let Some(problem) = amp_problem(p, &inputs.start_url) {
            push(
                &mut out,
                "TECH_AMP_PAIRING",
                SignalSeverity::Warn,
                false,
                None,
                problem,
            );
        }
    }
    out
}

/// Why the AMP twin does not pair with the start page, or `None` when it does.
fn amp_problem(p: &UrlShapeFact, start: &str) -> Option<String> {
    if p.error.is_some() || p.status == 0 {
        return Some(format!("The AMP version {} did not load", p.url));
    }
    if !(200..300).contains(&p.status) {
        return Some(format!(
            "The AMP version {} answers HTTP {}",
            p.url, p.status
        ));
    }
    if p.amp_marker == Some(false) {
        return Some(format!(
            "The AMP version {} has no AMP marker on its html element",
            p.url
        ));
    }
    let back = p
        .canonical
        .as_deref()
        .and_then(|c| resolve(&p.url, c))
        .and_then(|c| normalize(&c));
    if back.is_none() || back != normalize(start) {
        return Some(format!(
            "The AMP version {} does not point back to {start} with its canonical",
            p.url
        ));
    }
    None
}
