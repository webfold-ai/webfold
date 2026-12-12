//! `webfold-wizard`: install the latest webfold release, put it on `PATH`, and register the webfold
//! MCP server with the agents that read it.
//!
//! Logic lives here; `main.rs` only parses arguments. Every function that touches the user's
//! configuration takes the home directory and the install directory as arguments so tests can run
//! against a throwaway `HOME`.
//!
//! JSON goes through `wirefold` (built on apeiron), checksums through apeiron's SHA-256. There is no
//! `serde_json` and no HTTP client: releases are fetched with the `gh` CLI, whose credentials already
//! cover the private repository.

#![forbid(unsafe_code)]

pub mod doctor;
pub mod error;
pub mod harness;
pub mod install;
pub mod jsonterm;
pub mod pathfix;
pub mod register;

pub use error::{Error, Result};
