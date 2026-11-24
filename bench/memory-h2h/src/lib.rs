//! One adapter boundary for every system under test, so stage 1 (memvid, maw, screenshot-memory) and
//! stage 2 (iotaDB posting BM25, iotaDB/memoryfold hybrid, the .seed boot image, a PageIndex-style tree) run
//! the SAME corpus, queries and metrics.

pub mod backend;
pub mod backends;
pub mod corpus;
pub mod metrics;
pub mod proc;
pub mod report;
pub mod runner;
pub mod screens;
pub mod shots;
