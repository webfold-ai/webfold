//! Lighthouse audits, group `seo`. See `audits/mod.rs`.
//!
//! Nine audits live in the submodules below; `document-title` and `image-alt` are shared with the
//! content group and are registered there. `config::SEO_REFS` names all eleven, and a ref with no
//! registered audit counts as an errored audit - which is why an empty registry here left the whole
//! SEO category without a score, and why it was empty: the merge that landed the SEO wave (#216)
//! replaced this file with a stub.

use crate::lighthouse::AuditDef;

mod content;
mod crawl;
mod head;
mod links;
mod robots;
#[cfg(test)]
mod tests;

/// The audits of this group.
#[rustfmt::skip]
pub const AUDITS: &[AuditDef] = &[
    AuditDef { id: "is-crawlable", run: crawl::is_crawlable },
    AuditDef { id: "robots-txt", run: crawl::robots_txt },
    AuditDef { id: "http-status-code", run: crawl::http_status_code },
    AuditDef { id: "meta-description", run: content::meta_description },
    AuditDef { id: "structured-data", run: content::structured_data },
    AuditDef { id: "canonical", run: head::canonical },
    AuditDef { id: "hreflang", run: head::hreflang },
    AuditDef { id: "crawlable-anchors", run: links::crawlable_anchors },
    AuditDef { id: "link-text", run: links::link_text },
];
