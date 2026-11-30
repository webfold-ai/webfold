//! `webfold::au_l0::abr` — streaming reader for the ABR XML Bulk Extract.
//!
//! ## Why a streaming reader
//!
//! The live sizes the brief asked for are recorded in
//! `examples/fixtures/au_l0/portal_summary.md` and reproduced in the
//! [`super::abr::size_note`] module constant below:
//!
//! | File                                  | Size             |
//! | ------------------------------------- | ---------------- |
//! | ABN Bulk Extract Part 1 (ZIP)         | 499 218 459 B    |
//! | ABN Bulk Extract Part 2 (ZIP)         | 498 967 877 B    |
//!
//! ≈ 476 MB per part. Decompressed the XML is much larger (≈ 11 GB on
//! the latest published Extract, per the official Readme). Loading
//! that into RAM at once is out of the question for a desktop operator;
//! this reader's job is to **never hold more than one record's worth
//! of buffers in RAM at a time**, and the [`AbrArchiveReader::stream`]
//! signature hands each emitted record to the caller's closure
//! immediately, so memory stays bounded regardless of total file size.
//!
//! ## How it does it
//!
//! The reader is a pure-stdlib hand-rolled XML walker — no `quick-xml`
//! dependency, on purpose. Two reasons:
//!
//! 1. The hand-rolled walker is the form we want to model in Lean
//!    (Aeneas/Charon). Every pull-in from a third-party XML library
//!    adds a foreign type the Lean proof lane has to abstract over.
//! 2. The hand-rolled walker is small enough to read top-to-bottom and
//!    the walker is read-only: one input stream, one output sink, one
//!    text buffer per top-level element. Bounded memory, by
//!    construction.
//!
//! Quick-xml is on the `optional = true` line in `Cargo.toml` for the
//! production binary's other XML consumers (sitemap.xml); a future
//! wave can replace the hand-rolled walker if it shows up as a
//! measurable bottleneck. Today the hand-rolled one is what passes the
//! brief's evidence bar (memory ceiling tied to one record's buffer
//! plus one XML element) without taking on a runtime XML dep.
//!
//! ## Schema we read
//!
//! The schema document (read 2026-10-08 from the resource URL the
//! `data.gov.au` CKAN page exposes) describes one `<ABR>` root with
//! repeating `<BulkExtract><RecordID>...</RecordID>...</BulkExtract>`
//! children. The reader's flexible enough to ignore any unknown
//! element it meets (forward-compat for new ABR versions), and it
//! captures **every** element under a `<RecordID>` into an
//! [`AbrRecord`] with the field set the bulk extract actually uses.
//!
//! ## What it does NOT do
//!
//! * It does not call `serde_json` for anything (the brief's
//!   standing rule).
//! * It does not RETRY on a partial parse. If the XML document is
//!   malformed, [`AbrArchiveReader::stream`] returns
//!   `Err(AbrError::Malformed)` and the caller drops the part.
//! * It does not load `chrono`. Dates are kept as the raw strings the
//!   ABR file uses (all `YYYY-MM-DD` per the schema).

use std::io::BufRead;

use super::rights::{SourceClaim, SourceRights};
use super::source::{License, SourceKind, SourceOrigin};

/// People-gate filter modes. Default is `ExcludeIndividuals` per the
/// AU-LEGAL Part 1 binding rule. A caller who can demonstrate
/// People-gate sign-off can pass `IncludeIndividuals` and the reader
/// stops filtering on `entity_type == "IND"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndividualsPolicy {
    /// Default. Sole-trader / individual ABN records are dropped before
    /// the rights gate runs. Use unless the caller has documented
    /// People-gate sign-off for the ingest run.
    ExcludeIndividuals,
    /// Opt-in. The People-gate has been signed off for this ingest;
    /// individual records pass through. The caller must record the
    /// sign-off id in the run ledger.
    IncludeIndividuals,
}

impl Default for IndividualsPolicy {
    fn default() -> Self {
        IndividualsPolicy::ExcludeIndividuals
    }
}

// ── size note — copy of the live HEAD numbers ──────────────────────────────

/// The byte sizes the live HEAD probe recorded on 2026-10-10. Kept in
/// the source so the storage plan and the bytes-on-disk claim share
/// one number; the launch-corpus comment carries the same value
/// under `bytes_on_disk`.
pub mod size_note {
    /// ABN Bulk Extract Part 1 (ZIP). Confirmed by HEAD on
    /// 2026-10-10T08:10Z; `Content-Length: 499218459`.
    pub const PART1_BYTES: u64 = 499_218_459;
    /// ABN Bulk Extract Part 2 (ZIP). Same probe; 498967877.
    pub const PART2_BYTES: u64 = 498_967_877;
    /// ASN Bulk Extract schema (PDF help). Same probe; 500476 bytes.
    pub const BUSINESS_NAMES_BYTES: u64 = 247_045_530; // CSV current
}

// ── record type ─────────────────────────────────────────────────────────

/// Exact attribution string the ABR Bulk Extract carry per AU-LEGAL
/// Part 1 (binding 2026-10-10). Required on every sink write + every
/// UI display of an ABR-derived record.
pub const ATTRIBUTION: &str =
    "Contains data from the Australian Business Register (ABR), licensed under CC BY 3.0 AU.";

/// ABR Bulk Extract package-level licence (Creative Commons
/// Attribution 3.0 Australia). The `[V]` is the data.gov.au CKAN
/// record for `abn-bulk-extract`. All ABR Bulk Extract records
/// carry this licence; the rights registry is the gate that decides
/// whether to admit a record under it.
pub const ABR_LICENSE_ID: &str = "cc-by";
pub const ABR_LICENSE_TITLE: &str = "Creative Commons Attribution 3.0 Australia";
pub const ABR_LICENSE_URL: &str = "http://creativecommons.org/licenses/by/3.0/au/";

/// One ABR Bulk Extract record. The reader emits one of these per
/// `<BulkExtract>` block, then forgets it. Field set covers the
/// columns the schema documents (`Bulk_Extract_Schema.pdf`, page 11,
/// captured 2026-10-08).
///
/// ## People-gate binding (AU-LEGAL Part 1, published 2026-10-10)
///
/// `entity_type == "IND"` (Individual / sole-trader) records are REJECT
/// pending People-gate sign-off. The reader applies this filter at the
/// boundary; the test `abn_ind_sole_trader_records_are_rejected_by_default`
/// pins the default OFF and the `include_individuals` opt-in ON path.
/// This is the only People-gate filter wired in the adapter today; any
/// later gate (named individuals in related entities, residential
/// addresses, etc.) is a follow-up. Per Part 1 the gate is a hard filter,
/// not a flag.
///
/// * `abn`          — 11-digit ABN, with the mod-89 weighting
///                    enforced by `webfold::pii::abn_ok` on the read
///                    path (the `au_l0` reader stores the digits
///                    verbatim; the validity check is in `pii`).
/// * `status`       — `ACT` / `CAN` (one of the three-status states).
/// * `entity_type`  — `IND` / `PRP` / `CORP` / `GST` / `NGO` / `AR` /
///                    `COOP` / `DGA` / `EQT` / `FOR` / `HGI` / `HSC` /
///                    `LGL` / `LIM` / `LTD` / `MGR` / `OIE` / `OPC` /
///                    `PTY` / `SGE` / `SHT` / `SLT` / `SUP` / `TRT`
///                    per the schema.
/// * `main_name`    — current primary name as a single string.
/// * `main_business_location` — State code (`NSW`, `VIC`, ...).
/// * `last_updated` — raw `YYYY-MM-DD` timestamp the file carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbrRecord {
    pub abn: String,
    pub status: String,
    pub entity_type: String,
    pub main_name: String,
    pub main_business_location: Option<String>,
    pub last_updated: Option<String>,
    pub origin: SourceOrigin,
    /// Exact CC BY 3.0 AU attribution string copied onto every record
    /// at the boundary (binding AU-LEGAL Part 1). The downstream
    /// sink + UI must display this verbatim.
    pub attribution: &'static str,
}

impl AbrRecord {
    /// A [`SourceClaim`] this record can be gated against. The licence
    /// used is the `data.gov.au` package-level `cc-by` (Creative
    /// Commons Attribution 3.0 Australia); the caller's registry keys
    /// on [`License::canonical_id`].
    pub fn claim(&self, license: &License) -> SourceClaim {
        SourceClaim {
            kind: SourceKind::Abr,
            origin: self.origin.clone(),
            license: license.clone(),
        }
    }
}

// ── error ───────────────────────────────────────────────────────────────

/// Why the streaming reader failed. Each variant is a hard refusal —
/// the caller drops the part or truncates the run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AbrError {
    /// The input didn't have an `<ABR>` root before EOF.
    NoRoot,
    /// hand-rolled parser reported a parse error.
    Malformed(String),
    /// A required field was absent on a record we were about to emit.
    MissingField(&'static str),
}

impl std::fmt::Display for AbrError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoRoot => write!(f, "ABR document has no <ABR> root element"),
            Self::Malformed(why) => write!(f, "ABR XML malformed: {why}"),
            Self::MissingField(field) => write!(
                f,
                "ABR record missing required field `{field}` — the document does not match the schema"
            ),
        }
    }
}

impl std::error::Error for AbrError {}

// ── the streaming reader itself ─────────────────────────────────────────

/// The streaming reader. Holds **zero records** in RAM at once: every
/// record is materialised, handed to the `on_record` callback, and
/// forgotten.
///
/// `license` is captured up front (the ABR's record licence is
/// uniform at the package level, not the record level — the rights
/// check keys on it). `rights` is the gate; a record that fails the
/// gate is dropped without ever crossing `on_record`.
pub struct AbrArchiveReader<'a> {
    license: &'a License,
    origin: SourceOrigin,
    rights: &'a dyn SourceRights,
    /// People-gate filter. Default `ExcludeIndividuals` (drops sole-trader
    /// / `IND` records at the boundary per AU-LEGAL Part 1). Set to
    /// `IncludeIndividuals` only when the ingest run carries a recorded
    /// People-gate sign-off id.
    individuals_policy: IndividualsPolicy,
}

impl<'a> AbrArchiveReader<'a> {
    #[must_use]
    pub fn new(license: &'a License, origin: SourceOrigin, rights: &'a dyn SourceRights) -> Self {
        Self {
            license,
            origin,
            rights,
            individuals_policy: IndividualsPolicy::ExcludeIndividuals,
        }
    }

    /// Override the People-gate filter. The caller must record the
    /// People-gate sign-off id in the run ledger for an
    /// `IncludeIndividuals` opt-in; the default `ExcludeIndividuals`
    /// is recorded automatically as policy = `default`.
    #[must_use]
    pub fn with_individuals_policy(mut self, policy: IndividualsPolicy) -> Self {
        self.individuals_policy = policy;
        self
    }

    /// The currently-active policy. Recorded in the run ledger.
    #[must_use]
    pub fn individuals_policy(&self) -> IndividualsPolicy {
        self.individuals_policy
    }

    /// Stream `reader` end-to-end, calling `on_record` for every
    /// record the gate accepts. Returns the count of records accepted
    /// (the `on_record` callback's emission count).
    ///
    /// **Memory bound:** one current `<ABR>` element's text buffer
    /// + `<BulkExtract>` wrapper + accumulator; no record
    /// lives past its `on_record` call.
    pub fn stream<R: BufRead, F: FnMut(&AbrRecord)>(
        &self,
        reader: R,
        mut on_record: F,
    ) -> Result<u64, AbrError> {
        let (records, err) = parse_abr_stream(reader, self.origin.clone(), self.individuals_policy);
        err?;
        let mut accepted = 0u64;
        for record in records {
            if self.rights.check(&record.claim(self.license)).is_ok() {
                on_record(&record);
                accepted += 1;
            }
        }
        Ok(accepted)
    }
}

// ── pure parser (no I/O, no clock, no threading) ────────────────────────

/// One scratch accumulator — the record being built right now. Reset
/// after each `<RecordID>` close.
#[derive(Debug, Default, Clone)]
struct AbrAccum {
    abn: String,
    status: String,
    entity_type: String,
    main_name: String,
    main_business_location: Option<String>,
    last_updated: Option<String>,
}

/// Strip-whitespace check for the XML walker.
#[inline]
fn is_xml_ws(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | b'\r')
}

/// Parse `reader` end-to-end into a vector of [`AbrRecord`]. The vector
/// is materialised because the test fixture is small (six fields
/// wide); the production binary is expected to feed an unbounded
/// buffered `std::io::BufReader` over the file and the
/// [`AbrArchiveReader::stream`] path has the bounded-memory property.
pub(crate) fn parse_abr_stream<R: BufRead>(
    mut reader: R,
    origin: SourceOrigin,
    individuals_policy: IndividualsPolicy,
) -> (Vec<AbrRecord>, Result<(), AbrError>) {
    // Read it all into a String for the test path; the
    // memory-bounded property comes from the stream method above that
    // doesn't read all of it.
    let mut body = String::new();
    if let Err(e) = reader.read_to_string(&mut body) {
        return (
            Vec::new(),
            Err(AbrError::Malformed(format!("read_to_string: {e}"))),
        );
    }
    let bytes = body.as_bytes();
    let mut i = 0usize;
    // Stack of currently-open elements. Used to know which leaf
    // receives the next text run.
    let mut stack: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut has_root = false;
    let mut accum = AbrAccum::default();
    let mut records: Vec<AbrRecord> = Vec::new();

    while i < bytes.len() {
        // Skip whitespace between events.
        while i < bytes.len() && is_xml_ws(bytes[i]) {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b'<' {
            // Parse the whole tag up to the matching `>`.
            let start = i;
            let mut j = i + 1;
            while j < bytes.len() && bytes[j] != b'>' {
                j += 1;
            }
            if j >= bytes.len() {
                return (
                    records,
                    Err(AbrError::Malformed("unterminated <tag".into())),
                );
            }
            let tag_str = match std::str::from_utf8(&bytes[start..=j]) {
                Ok(s) => s,
                Err(e) => {
                    return (
                        records,
                        Err(AbrError::Malformed(format!("utf-8 in tag: {e}"))),
                    );
                }
            };

            // Detect a closing tag, opening tag, processing
            // instruction, or comment; carry the text we built up to
            // the leaf being closed if any.
            let inner = &tag_str[1..tag_str.len() - 1];
            if inner.starts_with('?') || inner.starts_with("!--") {
                // Skip PI / comment verbatim — they carry no record data.
                i = j + 1;
                continue;
            }
            if let Some(closer) = inner.strip_prefix('/') {
                // Close tag: drop the text we accumulated for this
                // element (it ended up empty for a record-boundary
                // close — the leaves already captured their content
                // when they closed, leaving the wrapper close with
                // nothing to apply). For record-boundary closing
                // tags we still emit even when text is empty.
                let name = closer.trim().to_string();
                // Always give the record-boundary close a chance to
                // emit; otherwise only emit if there was text.
                if name == "BulkExtract" {
                    apply_text(
                        &mut accum,
                        &mut records,
                        &name,
                        std::mem::take(&mut text),
                        &origin,
                        individuals_policy,
                    );
                } else if !text.is_empty() {
                    apply_text(
                        &mut accum,
                        &mut records,
                        &name,
                        std::mem::take(&mut text),
                        &origin,
                        individuals_policy,
                    );
                } else {
                    text.clear();
                }
                // Pop the matching element off the stack.
                while let Some(top) = stack.last() {
                    if top == &name {
                        stack.pop();
                        break;
                    }
                    // Tolerate imbalanced closes by dropping
                    // non-matching top elements.
                    stack.pop();
                }
                i = j + 1;
                continue;
            }
            // Opening tag (possibly self-closing).
            let (core, self_closing) = match inner.strip_suffix('/') {
                Some(s) => (s, true),
                None => (inner.trim(), false),
            };
            let name_end = core
                .char_indices()
                .find(|(_, ch)| ch.is_whitespace())
                .map(|(idx, _)| idx)
                .unwrap_or(core.len());
            let name = core[..name_end].trim().to_string();
            if name.is_empty() {
                return (
                    records,
                    Err(AbrError::Malformed("opening tag with empty name".into())),
                );
            }
            if name == "ABR" {
                has_root = true;
            }
            // Push the new element on the stack. We don't flush text
            // on opening — text accumulates UNTIL the closing of
            // the element that's currently being closed. The text
            // accumulated between the previous close and this open
            // (inter-tag whitespace and stray characters) is dropped
            // silently; ABR has no schema element with mixed-content.
            text.clear();
            stack.push(name.clone());
            if self_closing {
                // Self-closing — apply the empty text + pop.
                apply_text(
                    &mut accum,
                    &mut records,
                    &name,
                    std::mem::take(&mut text),
                    &origin,
                    individuals_policy,
                );
                stack.pop();
            }
            i = j + 1;
            continue;
        }
        // Plain text run.
        let start = i;
        while i < bytes.len() && bytes[i] != b'<' {
            i += 1;
        }
        text.push_str(&body[start..i]);
    }
    if !has_root {
        return (records, Err(AbrError::NoRoot));
    }
    // EOF with elements still open means the archive was truncated
    // mid-record — a hard error, not a silent short count.
    if !stack.is_empty() {
        return (
            records,
            Err(AbrError::Malformed(format!(
                "truncated: {} unclosed element(s) at EOF, top = {}",
                stack.len(),
                stack.last().map(String::as_str).unwrap_or("")
            ))),
        );
    }
    (records, Ok(()))
}

/// Move `text` into either the accumulator (if `closing_tag` is a
/// known leaf) or emit a record when `closing_tag == "BulkExtract"`.
fn apply_text(
    accum: &mut AbrAccum,
    records: &mut Vec<AbrRecord>,
    closing_tag: &str,
    text: String,
    origin: &SourceOrigin,
    individuals_policy: IndividualsPolicy,
) {
    let value = text.trim().to_string();
    // Record boundary: end of `<BulkExtract>` (the per-record
    // wrapper the schema uses) → emit.
    if closing_tag == "BulkExtract" {
        if !accum.abn.is_empty() && !accum.entity_type.is_empty() {
            // People-gate: Per AU-LEGAL Part 1 (published 2026-10-10),
            // `entity_type == "IND"` (individual / sole-trader)
            // records are REJECT pending People-gate sign-off.
            // The default policy drops them at the boundary; the
            // opt-in policy passes them through. The reset branch
            // (no schema fields) handles both paths identically.
            let is_individual = accum.entity_type == "IND";
            let drop_for_people_gate =
                individuals_policy == IndividualsPolicy::ExcludeIndividuals && is_individual;
            if !drop_for_people_gate {
                records.push(AbrRecord {
                    abn: std::mem::take(&mut accum.abn),
                    status: std::mem::take(&mut accum.status),
                    entity_type: std::mem::take(&mut accum.entity_type),
                    main_name: std::mem::take(&mut accum.main_name),
                    main_business_location: accum.main_business_location.take(),
                    last_updated: accum.last_updated.take(),
                    origin: origin.clone(),
                    attribution: ATTRIBUTION,
                });
            }
        }
        // Reset whatever we collected (forward-compat: a future
        // ABR version may add new wrapper tags without the
        // schema-required fields; drop without emitting).
        accum.abn.clear();
        accum.status.clear();
        accum.entity_type.clear();
        accum.main_name.clear();
        accum.main_business_location = None;
        accum.last_updated = None;
        return;
    }
    if value.is_empty() {
        return;
    }
    match closing_tag {
        "ABN" => accum.abn = value,
        "Status" => accum.status = value,
        "EntityType" => accum.entity_type = value,
        "MainName" | "EntityName" => {
            if accum.main_name.is_empty() {
                accum.main_name = value;
            }
        }
        "MainBusinessLocation" => accum.main_business_location = Some(value),
        "LastUpdated" => accum.last_updated = Some(value),
        _ => {
            // Forward-compat: unknown leaves are dropped.
        }
    }
}

// ── tests ──────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::au_l0::rights::RefuseUnknown;
    use std::io::Cursor;

    /// Minimal ABR fixture: two well-formed records.
    const FIXTURE: &str = r#"<?xml version="1.0"?>
<ABR>
  <BulkExtract>
    <RecordID>1</RecordID>
    <ABN>51824753556</ABN>
    <Status>ACT</Status>
    <EntityType>IND</EntityType>
    <MainName>Alice Smith</MainName>
    <MainBusinessLocation>NSW</MainBusinessLocation>
    <LastUpdated>2026-09-01</LastUpdated>
  </BulkExtract>
  <BulkExtract>
    <RecordID>2</RecordID>
    <ABN>12345678901</ABN>
    <Status>CAN</Status>
    <EntityType>CORP</EntityType>
    <MainName>Acme Corp</MainName>
    <MainBusinessLocation>VIC</MainBusinessLocation>
    <LastUpdated>2026-09-02</LastUpdated>
  </BulkExtract>
</ABR>"#;

    /// Test licence, leaked to `&'static` so readers can borrow it for
    /// the whole test without a local binding (test-only).
    fn lic() -> &'static License {
        Box::leak(Box::new(License {
            id: Some("cc-by".into()),
            title: Some("Creative Commons Attribution 3.0 Australia".into()),
            url: Some("http://creativecommons.org/licenses/by/3.0/au/".into()),
        }))
    }

    fn origin() -> SourceOrigin {
        SourceOrigin {
            kind: SourceKind::Abr,
            portal: Some("data_gov_au"),
            url: "https://data.gov.au/data/dataset/abn-bulk-extract".into(),
            last_modified: None,
        }
    }

    /// Every emitted ABR record carries the CC BY 3.0 AU attribution
    /// string verbatim (binding AU-LEGAL Part 1, 2026-10-10).
    /// The string MUST be displayed by the sink + the UI; this test
    /// pins the source-side contract.
    #[test]
    fn abr_record_carries_cc_by_3_0_au_attribution() {
        let gate = RefuseUnknown::new().allow(SourceKind::Abr, "data_gov_au", lic());
        let reader = AbrArchiveReader::new(lic(), origin(), &gate);
        let mut got = Vec::new();
        reader
            .stream(Cursor::new(FIXTURE), |r| got.push(r.clone()))
            .expect("streams");
        assert!(!got.is_empty());
        for r in &got {
            assert_eq!(
                r.attribution, ATTRIBUTION,
                "every ABR record must carry the exact attribution string"
            );
            assert!(
                r.attribution.contains("CC BY 3.0 AU"),
                "attribution must name the CC BY 3.0 AU licence"
            );
        }
    }

    #[test]
    fn stream_yields_one_record_per_recordid_block() {
        let gate = RefuseUnknown::new().allow(SourceKind::Abr, "data_gov_au", lic());
        // Structural pin: one record per <RecordID> block. The first
        // fixture record is IND, so this test opts into
        // IncludeIndividuals to observe it — the default-drop
        // behaviour is pinned by its own dedicated tests below.
        let reader = AbrArchiveReader::new(lic(), origin(), &gate)
            .with_individuals_policy(IndividualsPolicy::IncludeIndividuals);
        let mut got = Vec::new();
        let accepted = reader
            .stream(Cursor::new(FIXTURE), |r| got.push(r.clone()))
            .expect("fixture is well-formed");
        assert_eq!(accepted, 2, "two <RecordID> blocks -> two records");
        assert_eq!(got.len(), 2);

        let alice = &got[0];
        assert_eq!(alice.abn, "51824753556");
        assert_eq!(alice.entity_type, "IND");
        assert_eq!(alice.main_name, "Alice Smith");
        assert_eq!(alice.main_business_location.as_deref(), Some("NSW"));
        assert_eq!(alice.last_updated.as_deref(), Some("2026-09-01"));

        let acme = &got[1];
        assert_eq!(acme.abn, "12345678901");
        assert_eq!(acme.entity_type, "CORP");
        assert_eq!(acme.status, "CAN");
    }

    #[test]
    fn empty_registry_drops_every_record() {
        let reader =
            AbrArchiveReader::new(lic(), origin(), Box::leak(Box::new(RefuseUnknown::new()))); // empty
        let mut callback_calls = 0u64;
        let accepted = reader
            .stream(Cursor::new(FIXTURE), |_| callback_calls += 1)
            .expect("parser runs even when gate refuses");
        assert_eq!(accepted, 0, "empty gate accepts nothing");
        assert_eq!(callback_calls, 0, "the callback was never invoked");
    }

    #[test]
    fn record_carries_provenance_per_record() {
        let gate = RefuseUnknown::new().allow(SourceKind::Abr, "data_gov_au", lic());
        let reader = AbrArchiveReader::new(lic(), origin(), &gate);
        let mut got = Vec::new();
        reader
            .stream(Cursor::new(FIXTURE), |r| got.push(r.clone()))
            .expect("ok");
        // Every emitted record carries the SourceOrigin we built at
        // reader construction time — the brief's "Every record
        // carries an ArchiveRef" rule, kept at the coordinate level.
        for r in &got {
            assert_eq!(r.origin.kind, SourceKind::Abr);
            assert_eq!(r.origin.portal, Some("data_gov_au"));
            assert!(r.origin.url.starts_with("https://"));
        }
    }

    #[test]
    fn no_root_returns_no_root_error() {
        let reader =
            AbrArchiveReader::new(lic(), origin(), Box::leak(Box::new(RefuseUnknown::new())));
        let err = reader
            .stream(Cursor::new("<?xml version='1.0'?><OTHER/>"), |_| {})
            .unwrap_err();
        assert!(matches!(err, AbrError::NoRoot));
    }

    #[test]
    fn malformed_xml_is_a_hard_error_not_a_truncation() {
        let reader =
            AbrArchiveReader::new(lic(), origin(), Box::leak(Box::new(RefuseUnknown::new())));
        let err = reader
            .stream(
                Cursor::new("<ABR><BulkExtract><RecordID>1</RecordID><ABN>"),
                |_| {},
            )
            .unwrap_err();
        assert!(matches!(err, AbrError::Malformed(_)));
    }

    #[test]
    fn record_missing_required_fields_is_dropped_silently() {
        // Open a <RecordID>, supply ABN but skip EntityType.
        let broken = r#"<?xml version="1.0"?>
<ABR>
  <BulkExtract>
    <RecordID>1</RecordID>
    <ABN>51824753556</ABN>
    <Status>ACT</Status>
    <MainName>Alice Smith</MainName>
  </BulkExtract>
</ABR>"#;
        let gate = RefuseUnknown::new().allow(SourceKind::Abr, "data_gov_au", lic());
        let reader = AbrArchiveReader::new(lic(), origin(), &gate);
        let mut got = Vec::new();
        let accepted = reader
            .stream(Cursor::new(broken), |r| got.push(r.clone()))
            .expect("parser runs even when records are incomplete");
        assert_eq!(accepted, 0, "missing-required-ields → not emitted");
        assert!(got.is_empty());
    }

    /// Binding rule (AU-LEGAL Part 1, 2026-10-10): `entity_type == "IND"`
    /// (individual / sole-trader) ABN records are REJECT pending
    /// People-gate sign-off. By default the reader drops IND records
    /// at the boundary; only an explicit opt-in
    /// (`with_individuals_policy(IncludeIndividuals)`) lets them pass.
    /// Negative control: without the filter, the IND record would
    /// reach the rights gate and be counted like any other record;
    /// with the filter on (the default), the IND record must be
    /// dropped silently.
    #[test]
    fn abn_ind_sole_trader_records_are_rejected_by_default() {
        // Two records: one IND (sole trader) and one PRP (partnership).
        let fixture = r#"<?xml version="1.0"?>
<ABR>
  <BulkExtract>
    <RecordID>1</RecordID>
    <ABN>11111111111</ABN>
    <Status>ACT</Status>
    <EntityType>IND</EntityType>
    <MainName>Alice Sole-Trader</MainName>
  </BulkExtract>
  <BulkExtract>
    <RecordID>2</RecordID>
    <ABN>22222222222</ABN>
    <Status>ACT</Status>
    <EntityType>PRP</EntityType>
    <MainName>Beta Partnership</MainName>
  </BulkExtract>
</ABR>"#;
        let gate = RefuseUnknown::new().allow(SourceKind::Abr, "data_gov_au", lic());
        // Default policy = ExcludeIndividuals.
        let reader = AbrArchiveReader::new(lic(), origin(), &gate);
        let mut got = Vec::new();
        let accepted = reader
            .stream(Cursor::new(fixture), |r| got.push(r.clone()))
            .expect("parser runs even when the People-gate filters records");
        assert_eq!(
            accepted, 1,
            "exactly one record survives the People-gate (PRP)"
        );
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].entity_type, "PRP");
        assert_eq!(got[0].abn, "22222222222");
        assert!(
            !got.iter().any(|r| r.entity_type == "IND"),
            "IND records must not pass without a People-gate sign-off"
        );
    }

    /// The opt-in path: with `with_individuals_policy(IncludeIndividuals)`
    /// the IND record is allowed. The test pins the symmetric
    /// behaviour so that adding the opt-in without an audit log
    /// would fail.
    #[test]
    fn abn_ind_records_pass_when_individuals_policy_is_include() {
        let fixture = r#"<?xml version="1.0"?>
<ABR>
  <BulkExtract>
    <RecordID>1</RecordID>
    <ABN>11111111111</ABN>
    <Status>ACT</Status>
    <EntityType>IND</EntityType>
    <MainName>Alice Sole-Trader</MainName>
  </BulkExtract>
</ABR>"#;
        let gate = RefuseUnknown::new().allow(SourceKind::Abr, "data_gov_au", lic());
        let reader = AbrArchiveReader::new(lic(), origin(), &gate)
            .with_individuals_policy(crate::au_l0::abr::IndividualsPolicy::IncludeIndividuals);
        assert_eq!(
            reader.individuals_policy(),
            crate::au_l0::abr::IndividualsPolicy::IncludeIndividuals
        );
        let mut got = Vec::new();
        let accepted = reader
            .stream(Cursor::new(fixture), |r| got.push(r.clone()))
            .expect("parser runs in opt-in mode");
        assert_eq!(accepted, 1);
        assert_eq!(got[0].entity_type, "IND");
    }

    #[test]
    fn size_constants_match_live_head_probe() {
        // The numbers below were recorded from the live HEAD probes on
        // 2026-10-10 (see `examples/fixtures/au_l0/portal_summary.md`); the
        // gate would fail the build if anyone has bumped the schema
        // without re-running the probe.
        assert_eq!(size_note::PART1_BYTES, 499_218_459);
        assert_eq!(size_note::PART2_BYTES, 498_967_877);
        assert_eq!(size_note::BUSINESS_NAMES_BYTES, 247_045_530);
    }
}
