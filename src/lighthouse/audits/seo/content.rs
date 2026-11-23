//! Content audits: `meta-description` (the description meta tag) and `structured-data` (manual).

use crate::lighthouse::audits::best_practices::common::{base, error, list_gap, scored};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

pub fn meta_description(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "meta-description",
        ScoreDisplayMode::Binary,
        "Page has a meta description",
        "The page has a description meta tag with text in it, which search engines may show in results.",
    );
    let metas = &cx.artifacts.meta_elements;
    if let Some(reason) = list_gap(cx.artifacts, metas, "MetaElements") {
        return error(out, reason);
    }
    let Some(description) = metas
        .iter()
        .find(|m| m.name.as_deref() == Some("description"))
    else {
        return scored(out, 0.0);
    };
    let text = description.content.as_deref().unwrap_or("");
    if text.trim().is_empty() {
        out.display_value = Some("Description text is empty".to_string());
        return scored(out, 0.0);
    }
    scored(out, 1.0)
}

/// Structured data is checked by hand with an external validator, so the result is manual: no
/// score, and it does not count in the category.
pub fn structured_data(_cx: &AuditCx<'_>) -> AuditResult {
    base(
        "structured-data",
        ScoreDisplayMode::Manual,
        "Structured data is valid",
        "Structured data should be checked with a validator such as the Rich Results Test, because it cannot be judged from the page alone.",
    )
}
