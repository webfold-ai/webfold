//! Reads a mobile Computer's screen as a tree.
//!
//! * [`parse_uiautomator`]: a bounded parser for `uiautomator dump` XML. The rules (class names to
//!   roles, clipping to the display, dropping the window decor, keeping a node that has an id, and
//!   rounding so that `x + width <= 1`) are ported from tapflow (MIT, `THIRD_PARTY/tapflow-MIT.txt`).
//!   The XML comes from an app that may be hostile, so the parser is bounded in input size, node
//!   count and text length, and a password field's text is never returned.
//! * [`DumpSource`]: serialises dumps per device, prefers the `TreeDump` helper and falls back to
//!   `uiautomator dump` when the helper is missing or unsupported.
//!
//! A failure is always an explicit [`computer_mobile_core::TreeError`]. An empty tree is never
//! returned in place of one.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod dump;
mod source;

pub use dump::{parse_uiautomator, MAX_NODES, MAX_XML_BYTES};
pub use source::{extract_hierarchy, DumpMode, DumpRunner, DumpSource, Extracted};
