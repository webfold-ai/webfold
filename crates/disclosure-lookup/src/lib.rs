//! `disclosure-lookup`: where to report a security issue for each domain, from lookup.disclose.io.
//!
//! The contract is the one [disclose/bbot-lookup] publishes: give it domains, get back the verified
//! reporting routes lookup.disclose.io knows for each, as one JSONL row per input. The registered
//! domain of each input is the only thing that leaves the machine, one request per domain, and
//! there is no offline mode.
//!
//! Logic lives here; `main.rs` only parses arguments. The HTTP client sits behind the
//! [`transport::Transport`] trait, so every test runs on synthetic responses and nothing in the
//! test suite touches the network.
//!
//! JSON goes through `wirefold`, the house's serialisation crate (built on apeiron): the API's
//! answer is read from its syntax term and every row is written from one. There is no second
//! serialisation crate in this crate's graph.
//!
//! This crate is an independent Rust implementation of the published contract: the upstream
//! README, the responses upstream recorded, and the lookup.disclose.io OpenAPI document. It
//! contains no code from the upstream Python module, which is AGPL-3.0-or-later; the crate README
//! carries the attribution.
//!
//! [disclose/bbot-lookup]: https://github.com/disclose/bbot-lookup

#![forbid(unsafe_code)]

pub mod domain;
pub mod lookup;
pub mod run;
pub mod term;
pub mod transport;

/// The client name sent to the API and used as the User-Agent prefix.
pub const NAME: &str = "disclosure-lookup";

/// The crate version, as `CARGO_PKG_VERSION`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The lookup endpoint: the only address this program contacts.
pub const DEFAULT_ENDPOINT: &str = "https://lookup.disclose.io/api/lookup";

/// The line every row carries and the help text repeats.
pub const REMINDER: &str = "A reporting route is not permission to test.";
