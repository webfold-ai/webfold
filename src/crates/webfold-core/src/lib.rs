//! webfold-core: the base layer under `webfold` and `webfold-view`.
//!
//! Cut from `webfold` by the measured module graph in `docs/ENGINE-SPLIT.md` (Orca item 422).
//! Nothing here depends on `webfold` or `webfold-view`: dependencies run strictly one way.

#![allow(clippy::all)]

pub mod acquisition {
    #[cfg(feature = "native")]
    #[path = "browser.rs"]
    pub mod browser;
    #[path = "coordinator.rs"]
    pub mod coordinator;
    #[path = "core.rs"]
    pub mod core;
    #[path = "evaluation.rs"]
    pub mod evaluation;
    #[path = "frames.rs"]
    pub mod frames;
    #[path = "plan.rs"]
    pub mod plan;
    #[path = "readiness.rs"]
    pub mod readiness;
}
#[cfg(feature = "native")]
pub mod charset;
pub mod csp;
pub mod css_selector;
#[cfg(feature = "native")]
pub mod document;
pub mod dom;
#[cfg(feature = "native")]
pub mod fetch;
pub mod fold;
#[cfg(feature = "native")]
pub mod headless;
pub mod hop_guard;
pub mod html_extract;
#[cfg(feature = "native")]
pub mod http_cache;
#[cfg(feature = "native")]
pub mod http_header; // checked header values for transport
pub mod identity;
pub mod lift;
pub mod net_policy;
#[cfg(feature = "native")]
#[path = "acquisition/redoc.rs"]
pub mod redoc;
pub mod residential_proxy;
pub mod stealth;
pub mod substrate;
pub mod wasm;
pub mod webbotauth;

pub use html_extract::{
    chunk_markdown, insert_with, links, render, resolve, to_blocks, Block, ChunkSeed, Template,
    TextChunk,
};
