//! Lighthouse audits, group `seo`. See `audits/mod.rs`.
//!
//! The group registers nine audits. `document-title` and `image-alt` are in this category too, but
//! they are one audit each, registered by the accessibility group, and the SEO weights read those
//! results.
//!
//! - `robots.rs`: robots.txt line rules and the path matcher.
//! - `crawl.rs`: `is-crawlable`, `robots-txt`, `http-status-code`.
//! - `links.rs`: `crawlable-anchors`, `link-text`.
//! - `head.rs`: `canonical`, `hreflang`.
//! - `content.rs`: `meta-description`, `structured-data`.

use crate::lighthouse::AuditDef;

mod content;
mod crawl;
mod head;
mod links;
mod robots;
#[cfg(test)]
mod tests;

/// The audits of this group, one per SEO audit id in `config::categories()` that no other group
/// registers.
#[rustfmt::skip]
pub const AUDITS: &[AuditDef] = &[
    AuditDef { id: "is-crawlable", run: crawl::is_crawlable },
    AuditDef { id: "meta-description", run: content::meta_description },
    AuditDef { id: "http-status-code", run: crawl::http_status_code },
    AuditDef { id: "link-text", run: links::link_text },
    AuditDef { id: "crawlable-anchors", run: links::crawlable_anchors },
    AuditDef { id: "robots-txt", run: crawl::robots_txt },
    AuditDef { id: "hreflang", run: head::hreflang },
    AuditDef { id: "canonical", run: head::canonical },
    AuditDef { id: "structured-data", run: content::structured_data },
];
