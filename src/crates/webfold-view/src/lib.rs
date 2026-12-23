//! webfold-view: the standalone in-process browser engine of webfold.
//!
//! Carries the interactive DOM/CDP/CSS/layout/render/a11y/view/page-script engine and its own
//! committed threat model (`THREAT-MODEL.md`, Orca item 422). Depends strictly one way on
//! `webfold-core` (never on `webfold`), so core consumers building `webfold --no-default-features`
//! compile zero browser-engine code.
//!
//! Re-exports `wasm` and `lift` (and the shared `webfold-core` foundation modules) so consumers
//! targeting `webfold-view` directly reach all eight engine modules (`view`, `cdp`, `layout`,
//! `css`, `render`, `wasm`, `a11y`, `lift`).

#![allow(clippy::all)]

pub use webfold_core::fetch::{FetchBackend, FetchOptions, FetchResponse};
pub(crate) use webfold_core::render;
pub use webfold_core::{
    acquisition, charset, chunk_markdown, csp, css_selector, document, dom, fetch, fold, headless,
    html_extract, http_cache, identity, insert_with, lift, links, net_policy, redoc,
    residential_proxy, resolve, stealth, substrate, to_blocks, wasm, webbotauth, Block, ChunkSeed,
    Template, TextChunk,
};

pub mod a11y;
pub mod cdp;
pub mod css;
pub mod engine;
pub mod layout;
pub mod pdf_out;
pub mod perception;
pub mod profile;
pub mod render;
#[cfg(feature = "secrets")]
pub mod secrets;
pub mod syscall;
#[cfg(feature = "secrets")]
pub mod totp;
pub mod view;
pub mod webmcp;
