// Same lint policy as webfold itself (see its lib.rs): the moved engine code keeps its shape
// rather than being rewritten for style lints in a move-only change.
#![allow(clippy::all)]

//! webfold-seo — the SEO surface as a consumer of webfold.
//!
//! Everything here reads webfold's engine (fetch, crawl planning, extraction, DOM/CSS, the
//! page-script engine, accessibility rules) and never the other way round: webfold has no
//! dependency on this crate. The modules were moved out of webfold's library so a build of
//! webfold core carries no SEO code.
//!
//! The re-exports below keep the moved modules' existing `crate::<engine module>` paths
//! resolving unchanged: in this crate `crate::fetch` is `webfold::fetch`, while
//! `crate::seo_probe` and the rest are local modules.

pub use webfold::{
    a11y, cdp, crawl_plan, css, dataset, dom, engine, fetch, headless, html_extract, layout, llm,
    net_policy, render, ssl_chain, tech_stack,
};

pub mod cli;
pub mod lighthouse;
pub mod mcp;
pub mod scanner;
pub mod seo;
pub mod seo_audit;
pub mod seo_field;
pub mod seo_gsc;
pub mod seo_logs;
pub mod seo_probe;
pub mod seo_report;
pub mod seo_rules;
pub mod seo_score;
pub mod seo_urls;
