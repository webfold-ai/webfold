//! Header values for transport's checked `HeaderValue`.
//!
//! The helper lives in webfold-core (the layer every transport user shares);
//! this re-export keeps the root crate's call sites on one name.

pub use webfold_core::http_header::header_value;
