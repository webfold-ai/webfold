//! `webfold-view` — embedded, in-application browser-like render/interaction engine.
//!
//! Not a standalone browser (`SPEC.md` §1.3). Layer stratification L0-L4 is
//! normative (`SPEC.md` §3, `AGENTS.md` §1.2); a layer calls only layers at or
//! below its own number.
//!
//! M0 wires L3 (acquisition via `webfold`, conversion via `superdocuments`) and L4
//! (this crate's host-embedding API) without a new render/layout engine. L0-L2
//! (core primitives, parse/layout arena, the UT-seam) land at M1-M2.

pub mod acquire;
pub mod cli;
pub mod convert;
pub mod host_api;
pub mod l0_primitives;
pub mod l1_arena;
pub mod l1_layout;
pub mod l1_tokenizer;
pub mod l2_ut_seam;
pub mod structured_surface;
