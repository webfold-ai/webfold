//! Reliability rules: JavaScript errors and failed scripts from webfold's engine run, and forms
//! that lose submissions (unnamed controls, dead GET actions, non-production action hosts).

use super::facts;
use super::{examples, flag, Parsed};
use crate::crawl_plan::{host_of, resolve};
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};

/// Host labels that mark a staging, preview, development or local host.
const NON_PRODUCTION: [&str; 5] = ["localhost", "staging", "preview", "dev", "test"];

pub(super) fn page_checks(inputs: &SiteInputs, p: &Parsed, out: &mut Vec<Finding>) {
    script_errors(inputs, p.page, out);
    unnamed_fields(p, p.page.url.as_str(), out);
    dead_and_non_production_actions(inputs, p, out);
}

/// Uncaught script errors and scripts that did not load, as webfold's engine saw them after the
/// page's scripts ran. Renders that did not run are not judged.
fn script_errors(inputs: &SiteInputs, page: &CrawledPage, out: &mut Vec<Finding>) {
    let Some(render) = facts::rendered(inputs, page) else {
        return;
    };
    let url = page.url.as_str();
    if !render.js_errors.is_empty() {
        let message = format!(
            "{} script error(s) when the page ran in webfold's engine: {}",
            render.js_errors.len(),
            examples(&render.js_errors)
        );
        out.push(flag(
            "js_rendering",
            "LINK_JS_ERROR",
            message,
            Some(url),
            true,
        ));
    }
    if !render.failed_scripts.is_empty() {
        let list: Vec<String> = render
            .failed_scripts
            .iter()
            .map(|(u, status)| {
                if *status == 0 {
                    format!("{u} (no response)")
                } else {
                    format!("{u} ({status})")
                }
            })
            .collect();
        let message = format!(
            "{} external script(s) did not load: {}",
            list.len(),
            examples(&list)
        );
        out.push(flag(
            "js_rendering",
            "LINK_SCRIPT_FAILED",
            message,
            Some(url),
            true,
        ));
    }
}

/// Controls inside a form that has a real action but no `name`: the browser never submits them.
/// A form with no action, or `action="#"`, is left alone because a script may read its fields.
fn unnamed_fields(p: &Parsed, url: &str, out: &mut Vec<Finding>) {
    let controls: Vec<_> = p
        .els
        .iter()
        .filter(|e| matches!(e.name.as_str(), "input" | "select" | "textarea"))
        .collect();
    let mut unnamed = 0usize;
    let mut sample: Vec<String> = Vec::new();
    for form in p.named("form") {
        let action = form.attr("action").map(str::trim).unwrap_or("");
        let real = !action.is_empty()
            && action != "#"
            && !action.to_ascii_lowercase().starts_with("javascript:");
        if !real {
            continue;
        }
        for c in controls
            .iter()
            .filter(|c| c.open >= form.body && c.open < form.close)
        {
            let kind = c
                .attr("type")
                .map_or("text", str::trim)
                .to_ascii_lowercase();
            if matches!(kind.as_str(), "submit" | "button" | "reset" | "image") {
                continue;
            }
            if c.attr("name").is_some_and(|n| !n.trim().is_empty()) {
                continue;
            }
            unnamed += 1;
            if sample.len() < 3 {
                sample.push(format!("{} ({kind})", c.name));
            }
        }
    }
    if unnamed > 0 {
        let message = format!(
            "{unnamed} form field(s) have no name, so the browser leaves them out of the submission: {}",
            sample.join(", ")
        );
        out.push(flag(
            "links",
            "LINK_FORM_UNNAMED_FIELD",
            message,
            Some(url),
            true,
        ));
    }
}

/// GET forms whose action the link scan found dead (404 or 410), and actions on a staging, preview,
/// development or local host when the audited page is not itself on such a host.
fn dead_and_non_production_actions(inputs: &SiteInputs, p: &Parsed, out: &mut Vec<Finding>) {
    let url = p.page.url.as_str();
    let page_is_dev = is_non_production(&host_of(url));
    for form in inputs
        .probes
        .linkscan
        .forms
        .iter()
        .filter(|f| f.page == url)
    {
        let Some(action) = form.action.as_deref() else {
            continue;
        };
        if let Some(status) = form.action_status.filter(|s| *s == 404 || *s == 410) {
            let message = format!(
                "Form action {action} answers HTTP {status}, so submissions to it are lost"
            );
            out.push(flag(
                "links",
                "LINK_FORM_ACTION_DEAD",
                message,
                Some(url),
                true,
            ));
        }
    }
    if page_is_dev {
        return;
    }
    let mut hosts: Vec<String> = Vec::new();
    for form in p.named("form") {
        let Some(raw) = form.attr("action").map(str::trim) else {
            continue;
        };
        let Some(abs) = resolve(url, raw) else {
            continue;
        };
        let host = host_of(&abs);
        if is_non_production(&host) && !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    if !hosts.is_empty() {
        let message = format!(
            "Form action(s) point at a staging, preview, development or local host: {}",
            examples(&hosts)
        );
        out.push(flag(
            "links",
            "LINK_FORM_ACTION_NON_PRODUCTION",
            message,
            Some(url),
            true,
        ));
    }
}

/// Whether a host names a staging, preview, development or local host. The top-level label (the
/// TLD) is not read, so `example.test` is not one.
fn is_non_production(host: &str) -> bool {
    let name = host.split(':').next().unwrap_or("");
    if name == "localhost" || name.starts_with("127.") {
        return true;
    }
    let labels: Vec<&str> = name.split('.').collect();
    labels[..labels.len().saturating_sub(1)]
        .iter()
        .flat_map(|label| label.split('-'))
        .any(|token| NON_PRODUCTION.contains(&token))
}
