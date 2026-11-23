//! Categories, audit references with weights and groups, and metric scoring constants, as in
//! Lighthouse 13.6.0's default config. This file owns everything here.

/// One audit's place in a category.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AuditRef {
    pub id: &'static str,
    pub weight: f64,
    pub group: Option<&'static str>,
    /// The metric acronym for the six performance metrics (`FCP`, `LCP`, ...).
    pub acronym: Option<&'static str>,
}

/// One category of the report.
#[derive(Debug, Clone, Copy)]
pub struct Category {
    /// `performance`, `accessibility`, `best-practices`, `seo` or `agentic-browsing`.
    pub id: &'static str,
    pub title: &'static str,
    pub audit_refs: &'static [AuditRef],
}

/// The default config's categories, in report order.
pub fn categories() -> &'static [Category] {
    &[]
}

/// The `p10` and `median` control points of a numeric audit for a form factor; `None` for an
/// audit that is not scored on a curve.
pub fn score_curve(
    audit_id: &str,
    form_factor: crate::lighthouse::FormFactor,
) -> Option<(f64, f64)> {
    let _ = (audit_id, form_factor);
    None
}
