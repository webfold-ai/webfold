//! `webfold::au_l0` — Australian-first open-data core connectors (W3/W4 of
//! `docs/REFINERY-PARITY-AND-MIGRATION.md`).
//!
//! This module is the L3-layer "source" surface for AU jurisdiction portals:
//!
//! | Sub-module  | Backed portal / dataset                         | Wire format |
//! | ----------- | ---------------------------------------------- | ----------- |
//! | [`ckan`]    | data.gov.au + every CKAN-portal jurisdiction    | `application/json` (CKAN action API) |
//! | [`abr`]     | ABR XML Bulk Extract (weekly via data.gov.au)  | `application/xml` + `application/zip` |
//! | [`asic`]    | ASIC Companies + Business Names (via data.gov.au) | `text/csv` + `application/zip` |
//!
//! Per `docs/CITATION-GRAPH-SPEC.md` and the owner rule in `AGENTS.md`, every record
//! emitted by an `au_l0` adapter carries:
//!
//! * an [`ArchiveRef`] coordinate back to its origin (the live `Source::origin`
//!   URL is recorded as the resource URL; `offset`/`length` are 0 until the
//!   raw payload is captured into a WARC by a future `webfold capture` lane);
//! * a [`source::License`] triple (`license_id` / `license_title` /
//!   `license_url`) so [`source::RefuseUnknown`] can do the read-path check
//!   the brief calls for and fail closed.
//!
//! ## Where this fits in the existing home
//!
//! `webfold::sink` (W1) and `webfold::citation` are the existing owned modules;
//! this crate does not reimplement either. Adapters emit shapes that fit
//! `sink::SinkRecord` (provenance + record JSON + extracted_at) and call the
//! rights check in [`source::RefuseUnknown`] before `Sink::write`. The
//! transfer to a `webfold::citation::Statement` happens on the read path,
//! not here — a downstream corpusforge lane wraps each landed record into
//! a `Statement` using the WARC coordinates a future capture produces.
//!
//! ## Why this is its own module, not a `webfold source <kind>` binary
//!
//! The REFINERY-PARITY plan reserves `webfold src/source/<kind>.rs` for the
//! "thin source configs" the W3/W4 sweep lands (arxiv/github/openalex/...):
//! read-shape adapters that read JSON or XML and pipe to `webfold sink`.
//! Australian jurisdictional bulk-file ingestion is the heavier subset
//! (multi-GB weekly XML, multi-100 MB CSVs, rights-registry gating) and the
//! plan calls out ABR/ASIC explicitly as "CSV/PSV/XML bulk files, often
//! GB-scale" — i.e. the streaming-parallel shape, not a request shape.
//! Keeping the bulk half in `au_l0` keeps the W3 single-writer rule
//! intact on `source/`, and keeps `au_l0` discoverable as one cohesive
//! AU-jurisdictions program slice.

#[cfg(feature = "native")]
pub mod abr;
#[cfg(feature = "native")]
pub mod asic;
#[cfg(feature = "native")]
pub mod ckan;
pub mod portal;
pub mod rights;
pub mod source;

#[cfg(feature = "native")]
pub use abr::{AbrArchiveReader, AbrRecord};
#[cfg(feature = "native")]
pub use asic::{AsicCompanyRecord, AsicReader};
#[cfg(feature = "native")]
pub use ckan::{CkanHarvester, CkanPackage, CkanResource};
pub use portal::{Portal, Platform, PORTALS};
pub use rights::{RefuseUnknown, RightsError, SourceClaim, SourceRights};
pub use source::{AsicDataset, License, SourceKind, SourceOrigin};
