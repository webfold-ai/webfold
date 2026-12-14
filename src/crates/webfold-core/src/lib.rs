//! webfold-core: the base layer under `webfold` and the engine.
//!
//! The lowest-dependency modules of the engine, cut from `webfold` by the measured module
//! graph in `docs/ENGINE-SPLIT.md` (Orca item 422). Nothing here depends on `webfold`: the
//! dependency runs one way, `webfold` -> `webfold-core`.
//!
//! `substrate` is the 64 KiB buffer the interpreter runs on; `wasm` is the WebAssembly
//! sandbox; `lift` is the page-script lifter; `fold` the algebra folds; `identity`,
//! `stealth` and `webbotauth` the network identity surface; `csp` the
//! Content-Security-Policy check.

pub mod csp;
pub mod fold;
pub mod identity;
pub mod lift;
pub mod stealth;
pub mod substrate;
pub mod wasm;
pub mod webbotauth;
