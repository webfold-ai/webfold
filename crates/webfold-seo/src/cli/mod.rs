//! The SEO command-line surfaces, moved out of webfold's binary.
//!
//! Each module is the same entry point webfold used to dispatch (`webfold seo-audit`,
//! `seo-diff`, `seo-gsc`, `seo-logs`, `seo-rules`, `seo-urls`, `lighthouse`); the
//! `webfold-seo` binary in this crate dispatches them, plus `seo-field` (Orca item 782).

pub mod lighthouse;
pub mod seo_audit;
pub mod seo_diff;
pub mod seo_field;
pub mod seo_gsc;
pub mod seo_logs;
pub mod seo_rules;
pub mod seo_urls;
