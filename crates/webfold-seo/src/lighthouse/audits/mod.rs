//! One function per Lighthouse audit id, grouped by category. Each group file exports `AUDITS`.
//!
//! Owners: `metrics.rs` (the numeric performance metrics and the metrics summary), `insights.rs`
//! (the `*-insight` audits), `diagnostics.rs` (the other performance audits), `accessibility.rs`
//! (the accessibility category, read from `Artifacts::accessibility`), `best_practices.rs`,
//! `seo.rs` and `agentic.rs`.
//!
//! An audit is written as `AuditDef { id: "<lighthouse id>", run: <fn> }` on one line so the
//! coverage script can find it.

use super::AuditDef;

pub mod accessibility;
pub mod agentic;
pub mod best_practices;
pub mod diagnostics;
pub mod insights;
pub mod metrics;
pub mod seo;

/// Every audit definition.
pub fn all() -> Vec<&'static AuditDef> {
    metrics::AUDITS
        .iter()
        .chain(insights::AUDITS)
        .chain(diagnostics::AUDITS)
        .chain(accessibility::AUDITS)
        .chain(best_practices::AUDITS)
        .chain(seo::AUDITS)
        .chain(agentic::AUDITS)
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn audit_ids_are_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for def in super::all() {
            assert!(seen.insert(def.id), "audit {} is registered twice", def.id);
        }
    }
}
