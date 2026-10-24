//! The OSINT face: what can be said about an IP, a phone number, or a username.
//!
//! Ported from [GhostTrack](https://github.com/HunxByts/GhostTrack), a 300-line
//! menu script whose four options — IP geolocation, self-address, phone-number
//! metadata, username enumeration — are here as four subcommands with a library
//! API and four MCP tools.
//!
//! ```text
//! webfold osint sites                       the probe table
//! webfold osint ip <address> [--json]       geolocate an address
//! webfold osint self [--json]               this host's address, geolocated
//! webfold osint phone <number> [--region ID] [--json]
//! webfold osint username <name> [--json] [--sites a,b] [--concurrency N]
//! ```
//!
//! (`text`, not rust: it is a shell transcript, and rustdoc would otherwise
//! compile the first line as a program and fail the doctest run.)
//!
//! ## The menu is not ported
//!
//! Upstream is a `while True:` loop over `input()`, with `os.system('clear')` and
//! `time.sleep()` between screens. That is a TUI, and it is the one part of
//! GhostTrack with no place in webfold: a flag vocabulary and an exit-code
//! taxonomy are scriptable, composable and testable, and a menu is none of those.
//! The flag names are the ones a caller would want anyway.
//!
//! ## What the port is actually for
//!
//! All four capabilities are already ordinary web requests, and three of them
//! were already doing the requests badly: sequentially, with no timeout, no
//! redirect handling, and no distinction between "this account does not exist"
//! and "this platform refused to tell us". webfold already owns the substrate
//! that fixes all of that — the per-domain rate limiter, the SSRF hop guard,
//! redirect following, the fetch backend, the JSON error taxonomy — so this face
//! is mostly *deciding*, and the decisions are documented at each call site.
//! The per-module docs carry the specific upstream defects corrected; this one
//! does not repeat them.
//!
//! ## What this face will not do
//!
//! - **No storage.** No record of who was looked up, in any form. Per MIG-4 a
//!   durable index of subjects would belong to sangdb/lorelake, and an OSINT
//!   tool that keeps a list of its targets is a different and much worse tool.
//!   Every entry point returns a report and forgets it.
//! - **No live subscriber data.** Phone carrier and geocoder are reported as
//!   `null` with a stated reason rather than guessed — see [`phone`].
//! - **No location of a person.** Every field here describes an *identifier*.
//!   An IP's geolocation is where a network announces from, and a number's
//!   region is where its calling code was assigned. Neither is a person's
//!   whereabouts, and [`ip::IpGeo::accuracy`] says so in the payload.
//! - **No circumvention.** webfold never presents itself as a browser — see
//!   [`WEBFOLD_UA`] for both the intent and why the string is a record rather
//!   than a header. Where a platform refuses a non-browser client, the answer is
//!   [`probe::Verdict::Inconclusive`] and a note, never a forged hit.

#[cfg(feature = "osint")]
pub mod calibrate;
#[cfg(feature = "osint")]
pub mod cli;
#[cfg(feature = "osint")]
pub mod ip;
#[cfg(feature = "osint")]
pub mod mcp;
#[cfg(feature = "osint")]
pub mod phone;
#[cfg(feature = "osint")]
pub mod probe;
#[cfg(feature = "osint")]
pub mod regions;
#[cfg(feature = "osint")]
pub mod sites;
/// The maigret-format engine behind `webfold username` (separate from the `probe` table below).
pub mod username;

#[cfg(feature = "osint")]
mod faces;
#[cfg(feature = "osint")]
pub use faces::*;
#[cfg(feature = "osint")]
pub use ip::IpGeo;
#[cfg(feature = "osint")]
pub use phone::{PhoneInfo, PhoneNumber};
#[cfg(feature = "osint")]
pub use probe::{UsernameReport, Verdict};
#[cfg(feature = "osint")]
pub use regions::Coverage;
#[cfg(feature = "osint")]
pub use sites::Site;
