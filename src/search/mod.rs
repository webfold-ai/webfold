//! Search: engines, independent-index consensus, passage ranking and answers, retrieval metrics.

pub mod answer;
pub mod api;
pub mod consensus;
pub mod engine;
pub mod eval;
pub mod exec;
pub mod fetch_policy;
pub mod pipeline;
pub mod plan;
pub mod rerank;
pub mod resolve;
pub mod route;
pub mod seekstorm; // the seekstorm reference protocol, measured against webfold's index
pub mod service;
pub mod urlset;
