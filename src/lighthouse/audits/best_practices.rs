//! Lighthouse audits, group `best_practices`. See `audits/mod.rs`.
//!
//! `common` holds the helpers the three category groups share. It is visible to the whole
//! `audits` tree, not only this group.

use crate::lighthouse::AuditDef;

pub(in crate::lighthouse::audits) mod common;

/// The audits of this group.
pub const AUDITS: &[AuditDef] = &[];
