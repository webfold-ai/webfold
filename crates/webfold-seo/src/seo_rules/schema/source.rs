//! Rules about where structured data comes from and whether it describes what a reader sees:
//! JSON-LD that only script adds, microdata faults, and marked-up content missing from the page.

use super::graph::{clip, is_type, objects, text, Doc, Obj};
use super::visible::Visible;
use super::warn;
use crate::seo_audit::{CrawledPage, Finding};

/// Shortest text worth matching, so a one-letter value does not pass by chance.
const MIN_MATCH: usize = 3;
/// Characters of a value compared against the visible text.
const SNIPPET: usize = 60;

/// Injected JSON-LD and microdata faults.
pub fn sources(doc: &Doc, page: &CrawledPage, out: &mut Vec<Finding>) {
    if doc.injected > 0 {
        let msg = format!(
            "{} JSON-LD block(s) appear only after scripts run; crawlers that do not run them miss this data",
            doc.injected
        );
        out.push(warn(
            "SCHEMA_JSON_LD_INJECTED_BY_SCRIPT",
            &page.url,
            msg,
            false,
        ));
    }
    let f = &doc.micro_faults;
    if f.prop_outside > 0 {
        let msg = format!(
            "{} microdata itemprop attribute(s) sit outside every itemscope",
            f.prop_outside
        );
        out.push(warn(
            "SCHEMA_MICRODATA_PROPERTY_OUTSIDE_ITEM",
            &page.url,
            msg,
            true,
        ));
    }
    if let Some(first) = f.not_schema_url.first() {
        let msg = format!(
            "{} microdata itemtype value(s) are not absolute schema.org URLs, for example {}",
            f.not_schema_url.len(),
            clip(first)
        );
        out.push(warn(
            "SCHEMA_MICRODATA_ITEMTYPE_NOT_SCHEMA_URL",
            &page.url,
            msg,
            true,
        ));
    }
    if f.no_type > 0 {
        let msg = format!("{} microdata itemscope(s) have no itemtype", f.no_type);
        out.push(warn(
            "SCHEMA_MICRODATA_ITEMSCOPE_NO_ITEMTYPE",
            &page.url,
            msg,
            true,
        ));
    }
}

/// Review text, FAQ questions and answers, and Product names must appear in the visible text.
pub fn visible_content(doc: &Doc, page: &CrawledPage, vis: &Visible, out: &mut Vec<Finding>) {
    let mut checks: Vec<(&str, String)> = Vec::new();
    for m in doc.nodes.iter().filter(|m| is_type(m, &["Review"])) {
        if let Some(body) = text(m, "reviewBody").or_else(|| text(m, "description")) {
            checks.push(("Review text", body.to_string()));
        }
    }
    for m in doc.nodes.iter().filter(|m| is_type(m, &["FAQPage"])) {
        for q in objects(m.get("mainEntity")) {
            if let Some(name) = text(q, "name") {
                checks.push(("FAQ question", name.to_string()));
            }
            for a in objects(q.get("acceptedAnswer")) {
                if let Some(t) = text(a, "text") {
                    checks.push(("FAQ answer", t.to_string()));
                }
            }
        }
    }
    for m in doc.nodes.iter().filter(|m| is_type(m, &["Product"])) {
        if let Some(name) = name_of(m) {
            checks.push(("Product name", name.to_string()));
        }
    }
    let mut missing: Vec<&str> = Vec::new();
    for (label, value) in &checks {
        let snippet = plain(value);
        let snippet: String = snippet.chars().take(SNIPPET).collect();
        if snippet.trim().chars().count() < MIN_MATCH {
            continue;
        }
        if !vis.shows(&snippet) && !missing.contains(label) {
            missing.push(label);
        }
    }
    if missing.is_empty() {
        return;
    }
    let basis = if vis.estimated {
        "the static HTML text (estimated, no layout facts)"
    } else {
        "the visible page text"
    };
    let msg = format!(
        "Structured data describes {} that does not appear in {basis}",
        missing.join(", ")
    );
    out.push(warn(
        "SCHEMA_STRUCTURED_DATA_NOT_VISIBLE",
        &page.url,
        msg,
        true,
    ));
}

fn name_of(m: &Obj) -> Option<&str> {
    text(m, "name")
}

/// The value with HTML tags removed.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}
