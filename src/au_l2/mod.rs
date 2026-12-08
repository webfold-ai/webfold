//! `webfold::au_l2` — Australian universities + research harvest (L3 / L4 of
//! `docs/REFINERY-PARITY-AND-MIGRATION.md`).
//!
//! This module is the L3-layer "source" surface for the AU universities
//! and research-data lane of the Webfold Australian-first corpus.
//! Operately task `au-l2-source-matrix-and-Hv6bOJBVF2UAJKvYl6bPEB`.
//!
//! ## Owner direction (doc `CwRpWPui9HuvHqJNgxunmM`, 2026-10-10)
//!
//! No people, no PII. The seed is institution-level and domain-only; the
//! OAI-PMH reader's Dublin Core mapper DROPS `dc:creator`, `dc:contributor`,
//! and any author-like fields BEFORE the record is emitted (structurally,
//! not by filter after the fact). The rights gate refuses any repository
//! whose rights statement is unknown — fail closed.
//!
//! ## Sub-modules
//!
//! | Sub-module   | Purpose                                                          |
//! | ------------ | ---------------------------------------------------------------- |
//! | [`seed`]     | Typed `const` table of AU institutions (name, ABN if known, email domain, web pages, source, licence, verified-date). |
//! | [`oai_pmh`]  | OAI-PMH 2.0 reader (Identify, ListSets, ListRecords with resumptionToken), streaming, polite, UA string, conditional requests. |
//! | [`dc_mapper`]| Dublin Core mapper: drops `dc:creator` / `dc:contributor` BEFORE the record is emitted. |
//! | [`rights`]   | Per-record rights check via the existing `au_l0::rights::SourceRights` trait. |
//!
//! ## Reuse
//!
//! The rights gate reuses `au_l0::rights::RefuseUnknown` (the L6 worker
//! replaces this with the full registry-backed implementation when it
//! lands). The HTTP client reuses the existing `transport::http_client`
//! path, NOT `reqwest`. The XML/JSON parsing reuses `wirefold::codec`,
//! NOT `serde_json`. The SourceKind enum in `au_l0::source` is extended
//! with a new `OaiPmh` variant (see `au_l0/source.rs`).
//!
//! ## Evidence labels
//!
//! `V` read by me on 2026-10-10. `T` taken from a sibling document or
//! common knowledge; re-verify on adoption. [?] not re-checked. `N` not
//! directly readable (server error / probe failed).

pub mod dc_mapper;
pub mod oai_pmh;
pub mod rights;
pub mod seed;

pub use dc_mapper::{DcField, DcRecord, DcSet, DcValue};
#[cfg(feature = "native")]
pub use oai_pmh::OaiHarvest;
pub use oai_pmh::{
    parse_identify_response, parse_list_records_response, OaiIdentify, OaiPmhClient, OaiPmhError,
    OaiRecord,
};
pub use rights::{claim_for, RefuseUnknownInstitution, RightsGateError};
pub use seed::{Institution, SeedLicence, SeedSource, INSTITUTIONS_AU};
