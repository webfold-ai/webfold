//! Lighthouse audits, group `best_practices`. See `audits/mod.rs`.
//!
//! - `security.rs`: `is-on-https`, `redirects-http`, `has-hsts`, `origin-isolation`,
//!   `clickjacking-mitigation`, `trusted-types-xss`.
//! - `csp.rs`: `csp-xss` and the Content Security Policy parser and checks.
//! - `console.rs`: `errors-in-console`, `deprecations`, `inspector-issues`, `third-party-cookies`,
//!   `valid-source-maps`, `js-libraries`, `geolocation-on-start`, `notification-on-start`,
//!   `baseline` (in `baseline.rs`).
//! - `content.rs`: `doctype`, `charset`, `paste-preventing-inputs`.
//! - `images.rs`: `image-aspect-ratio`, `image-size-responsive`.
//!
//! `common` holds the helpers the three category groups share. It is visible to the whole
//! `audits` tree, not only this group.

use crate::lighthouse::AuditDef;

pub(in crate::lighthouse::audits) mod common;
mod baseline;
mod console;
mod content;
mod csp;
mod images;
mod security;
#[cfg(test)]
mod tests;

/// The audits of this group, one per best-practices audit id in `config::categories()`.
#[rustfmt::skip]
pub const AUDITS: &[AuditDef] = &[
    AuditDef { id: "is-on-https", run: security::is_on_https },
    AuditDef { id: "redirects-http", run: security::redirects_http },
    AuditDef { id: "geolocation-on-start", run: console::geolocation_on_start },
    AuditDef { id: "notification-on-start", run: console::notification_on_start },
    AuditDef { id: "csp-xss", run: csp::csp_xss },
    AuditDef { id: "has-hsts", run: security::has_hsts },
    AuditDef { id: "origin-isolation", run: security::origin_isolation },
    AuditDef { id: "clickjacking-mitigation", run: security::clickjacking_mitigation },
    AuditDef { id: "trusted-types-xss", run: security::trusted_types_xss },
    AuditDef { id: "paste-preventing-inputs", run: content::paste_preventing_inputs },
    AuditDef { id: "image-aspect-ratio", run: images::image_aspect_ratio },
    AuditDef { id: "image-size-responsive", run: images::image_size_responsive },
    AuditDef { id: "doctype", run: content::doctype },
    AuditDef { id: "charset", run: content::charset },
    AuditDef { id: "baseline", run: baseline::baseline },
    AuditDef { id: "js-libraries", run: console::js_libraries },
    AuditDef { id: "deprecations", run: console::deprecations },
    AuditDef { id: "third-party-cookies", run: console::third_party_cookies },
    AuditDef { id: "errors-in-console", run: console::errors_in_console },
    AuditDef { id: "valid-source-maps", run: console::valid_source_maps },
    AuditDef { id: "inspector-issues", run: console::inspector_issues },
];
