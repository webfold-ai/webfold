//! One function per Lighthouse audit id, grouped by category. Each group file exports `AUDITS`.

use super::AuditDef;

/// Every audit definition, in no particular order.
pub fn all() -> Vec<&'static AuditDef> {
    Vec::new()
}
