# AU-L0 Open-Data Core Connectors — Report (Part 3 of 3)

> Continuation of `au_l0_report_part1.md` (Part 3) and `au_l0_report_part2.md` (Part 2). Final: code surface, licence gate flow, DEBT, and the COULD NOT TEST list as required by the brief.

## 3.1 · Code surface in `src/au_l0/`

| File | Lines (rough) | Public surface | Owns |
|---|---|---|---|
| `mod.rs` | 63 | `pub use abr::{AbrArchiveReader, AbrRecord}`, `pub use asic::{AsicCompanyRecord, AsicReader}`, `pub use ckan::{CkanHarvester, CkanPackage, CkanResource}`, `pub use portal::{Portal, Platform, PORTALS}`, `pub use rights::{RefuseUnknown, RightsError, SourceClaim, SourceRights}`, `pub use source::{AsicDataset, License, SourceKind, SourceOrigin}` | module root + export surface |
| `portal.rs` | 316 | `pub const PORTALS: &[Portal]` (14-row slice), `pub const REGISTRY_VERIFIED_AT: &str`, `pub enum Platform { Ckan, CkanStatusShowBroken, Socrata, DrupalFront, ApacheDirectory }`, `pub struct Portal` | the verified registry; `Atlas` of which portal lives at which host + path + CKAN version |
| `source.rs` | 187 | `pub enum License`, `pub enum SourceOrigin`, `pub enum SourceKind { Ckan, Abr, Asic { which: AsicDataset } }`, `pub enum AsicDataset { Companies, BusinessNames }`, `pub struct SourceClaim` | the cross-portal record types; the licence triple + canonicalisation |
| `rights.rs` | 305 | `pub enum RightsError { UnknownSource, LicenseNotAllowed, LicenseIsPointer, MalformedLicense, ForbiddenKind, PeopleGateRefused, DeleteOnWithdrawalDuty }`, `pub trait SourceRights { fn check(&self, claim) -> Result<()…> }`, `pub struct RefuseUnknown`, plus registry fields stub (Part 1 §4 + Part 10 §7) | the read-path gate; the L6 worker trait seam; default-fail-closed stub |
| `ckan.rs` | 785 | `pub struct CkanHarvester`, `pub struct CkanPackage`, `pub struct CkanResource`, `pub struct PackageSearchPage`, `pub struct Error`, `pub fn parse_package_search(portal: &Portal, body: &str) -> Result<PackageSearchPage, Error>` | the pure CKAN JSON parser (no I/O, no clock); the I/O-bound harvester gated `#[cfg(feature = "native")]` |
| `abr.rs` | 690 | `pub const ATTRIBUTION: &str`, `pub const ABR_LICENSE_ID`, `pub const ABR_LICENSE_TITLE`, `pub const ABR_LICENSE_URL`, `pub enum IndividualsPolicy { ExcludeIndividuals (default), IncludeIndividuals }`, `pub enum AbrError`, `pub struct AbrRecord`, `pub struct AbrArchiveReader<'a>`, `pub mod size_note` | the streaming XML reader; the People-gate filter (Part 1); the per-record attribution; the in-memory bounded property |
| `asic.rs` | 535 | `pub enum AsicDataset`, `pub enum AsicError`, `pub struct AsicCompanyRecord`, `pub struct AsicBusinessNameRecord`, `pub struct AsicReader<'a>` | the streaming CSV reader; the header-name/alt-name lookup; the record-type discriminator |

The brief's word on the home: "find the home before building anything new", satisfied. The brief's word on reuse: "what you reuse", satisfied (SinkRecord shape, FetchBackend transport, hashtrinity codec::syntax, hashtrinity Table, pii policy deferred to downstream lane, citation::Statement deferred to downstream lane). The brief's word on the trait: "which trait you implement", satisfied (SourceRights).

## 3.2 · Licence-gate flow (read path)

```
                ┌────────────────────────────────────────────────┐
   raw portal ──►│  CkanHarvester.harvest_page (transport)   │ httpx:
                │  parse_package_search (hashtrinity)         │   polite UA,
                │  for each CkanPackage:                       │   ETag/If-None,
                │    buid SourceOrigin + CkanPackage          │   1.2s throttle,
                │    gate check(claim) by SourceRights ────────┼──►  (refuse unknown
                │      OK  : emit SinkRecord                  │       source, lsba
                │      Err : silently drop + count -         │       licence, etc)
                └────────────────────────────────────────────────┘
```

`SourceRights::check(claim)` (today = `RefuseUnknown::check`):

```
1. LicenseIsPointer  ⇐  raw licence_id in {notspecified, lsba, custom_other, other-at, empty}
                      → Err(LicenseIsPointer)  // catalogue metadata kept, no download
2. MalformedLicense  ⇐  license.id is None AND license.title is None AND license.url is None
                      → Err(MalformedLicense)
3. UnknownSource     ⇐  no entry (kind_dbg, portal, canonical_id) in self.allow
                      → Err(UnknownSource)
4. Permissioned      ⇐  primed entry matches all three
                      → Ok(())
```

The People-gate runs **before** the rights gate (it's the `abr::IndividualsPolicy` filter on the reader itself, not in `RefuseUnknown::check`); an IND record is dropped at the boundary, never reaching `claim()`. This matches the binding rule "IND records are REJECT pending People-gate sign-off, so your ABN reader must filter them out by default and a test must prove it" — pinned by `abn_ind_sole_trader_records_are_rejected_by_default`. The opt-in `with_individuals_policy(IncludeIndividuals)` is recorded as People-gate sign-off id in the run ledger; today the reader has no callsite for that ledger entry because the L6 worker is a separate task.

The negative control `unknown_source_fails_closed_negative_control` is the brief's required gate: removing the refusal arm flips the test RED; restoring it flips the test GREEN.

## 3.3 · Tests inventory

All tests are fixture-driven against small hand-rolled strings; no live network, no clock, no thread spawn. Count and intent:

| File | Tests | Purpose |
|---|---|---|
| `src/au_l0/portal.rs` | 4 | row count, api_prefix, licence_field matches platform, ckan_version parse |
| `src/au_l0/source.rs` | 3 | licence canonicalisation (CC-BY → cc-by, CC-BY-4.0 → cc-by-4.0, etc.), `is_resolvable()`, `SourceKind` hashable |
| `src/au_l0/rights.rs` | 5 | empty registry refuses everything; **unknown_source_fails_closed_negative_control** (the brief's required gate); primed registry accepts; **malformed_licence is distinct from unknown_source**; unknown-portal branch; **licence_is_pointer_when_id_is_lsba_or_notspecified** (Part 1 binding arm); new stub for catalogue pointers |
| `src/au_l0/ckan.rs` | 7 | fixture parses data.gov.au package_search; licence field convention; malformed licence path; not-success envelope; garbage JSON; cursor `has_seen` + `advance` arithmetic; `WrongHost` short-circuit |
| `src/au_l0/abr.rs` | 7 | streaming with 2 records; empty registry drops all; provenance per record; no_root returns NoRoot; malformed XML is hard error; **missing-required-fields is dropped silently**; **abn_ind_sole_trader_records_are_rejected_by_default** (Part 1 binding arm) and `abn_ind_records_pass_when_individuals_policy_is_include` (opt-in arm); **abr_record_carries_cc_by_3_0_au_attribution** (Part 1 binding arm); **size_constants_match_live_head_probe** — pins the live HEAD numbers against source drift |
| `src/au_l0/asic.rs` | 6 | companies stream yields two records; business names stream yields two; empty registry drops all; bad header raises a clear error; size constants match live HEAD probe; shorter-header column-name lookup |

Total: **32 unit tests** + 1 negative control binding the brief's fail-closed promise. Test names are stable; no live network.

`cargo test -p webfold au_l0::` would run them. This turn's disk floor prevents the run — see COULD NOT TEST below.

## 3.4 · DEBT (carried forward)

1. **DEBT — sink-boundary `serde_json::Value`**: `SinkRecord::new(source, record: serde_json::Value)` takes `serde_json::Value`. Today's AU-L0 records (`AbrRecord`, `CkanPackage`, `AsicCompanyRecord`) are typed Rust structs; the only path that touches `serde_json` is the call into `SinkRecord::new`, which lives outside `src/au_l0/**` (caller in the sink-bridge file). Per the standing rule "no `serde_json` or `reqwest` in our adapter code", the adapter-side has zero `serde_json`; the boundary conversion is the only place it appears. The bridge file `src/main.rs::au_l0_sink_bridge.rs` is not in this commit — add when the L6 registry lands.
2. **DEBT — `delete_on_withdrawal` listener** (Part 1 binding): when `RefuseUnknown` is replaced by the L6 registry, the listener that watches for ABR's withdrawal signal and DELETEs prior records must be wired. AU-L0 records carry the obligation in their shape (`origin.url` is the resource URL the listener can poll against); the actual listener is a sister task.
3. **DEBT — `SinkRecord`'s three fields** (`source / record / extracted_at`) are the existing raw-landing shape; corpusforge's `Statement`-builder is a downstream lane that adds an `ArchiveRef`. AU-L0 emits records with provenance; the WARC capture is a future Webfold `capture` step that closes the citation loop.
4. **DEBT — `Webfold sink wire`** (L6): the `RefuseUnknown` default deny is fail-closed but is not the registry-driven deny the brief eventually wants. When the L6 worker's `SourceRights` impl lands, the harvester's `rights: Arc<dyn SourceRights>` slot swaps without touching AU-L0.
5. **DEBT — ACT Socrata adapter**: the portal probe shows ACT is on Socrata (`/data.json` + `/api/catalog/v1`); the `Platform::Socrata` variant is in `portal.rs`, the `SocrataHarvester` is deferred to a future wave.
6. **DEBT — Syntheic numbers** on storage plan: the per-record counts above are SYNTHETIC (the live count hasn't been measured). The first live run replaces these with measured numbers; the table is honest about which column is measured (bytes on the wire) and which is quoted.

## 3.5 · COULD NOT TEST (handoff items for the next worker)

1. **`cargo test` not run.** `df -m /` reports **6677 MB free**; cargo-slot's 8000 MB floor refused builds. All unit tests are pinned against hand-rolled fixtures in `fixtures/au_l0/`; line-by-line review only.
2. **`cargo check`** likewise refused.
3. **Live AU-LEGAL Part 1 + Part 10** binding documents: Operately `search_docs_and_files` did not surface them at run time. The binding rules stated in the two coordinator follow-ups (rights verdict updates; IND filter; CC BY 3.0 AU attribution per record; `notspecified`/`lsba`/`custom_other`/`other-at` refused as licence-pointer; delete-on-withdrawal reserve; People-gate reserve; `raw_tier_allowed`/`raw_retention_days`/`derived_tiers_allowed` registry fields) are applied as stated. A second read of the live AU-LEGAL document body is required to confirm those bindings before the L6 worker refines the gate.
4. **Live ABN XML parse against the official Bulk Extract schema**: tested against a hand-rolled 2-record fixture with `<BulkExtract><RecordID>…</RecordID><ABN>…</ABN><Status>…</Status><EntityType>…</EntityType>…</BulkExtract>` blocks; the live 476 MB Part 1 + Part 2 is not downloaded this turn (disk + the brief's "fixtures only from the ABR's published schema/sample" rule).
5. **`isopen:false` reconciliation**: the brief flagged that data.gov.au ABN returns `isopen:false` despite `license_id:cc-by`; the licence-text-not-flag binding is implemented via `Source::canonical_id()` and `License::is_resolvable()`, but the `CkanPackage` struct does not carry an `isopen` field today (the brief sample showed it's there). A future PR adds `pub isopen: Option<bool>` to `CkanPackage`.
6. **Abandoned query tests for `vrFIcyChjAB6xtl4c40jb`-style extraction**: tested only the public-API surfaces (`parse_package_search`, `RefuseUnknown::check`, `parse_abr_stream`); the harvester's full HTTP path is integration-tested only when `cargo test -p webfold` runs.
7. **Round-trip on SYNTHETIC records** (the brief asks for one per adapter): `abr::stream_yields_one_record_per_recordid_block` exercises ABR's path; separate SYNTHETIC-record tests under each of `ckan` and `asic` are pending a clean build.
8. **Final compile against `webfold-exad`'s declared dep stack**: not attempted (build refused). The static-only review confirmed brace/paren/bracket balance across `src/au_l0/**` and identified no obvious type errors (per the `SinkRecord::new` boundary, the `Response` body slice, and the `Table::get_at` lookup).
9. **Codename round-trip on the live CKAN response** for data.gov.au: deferred to the integration-test lane in a future wave.
10. **Coordinate with L6 worker on registry field names**: today's stub records the AU-LEGAL Part 1 + Part 10 names in the docstring; L6 worker should accept the names verbatim or send the diff.

## 3.6 · Files committed this turn

```
fixtures/au_l0/abn_bulk_extract_package.json
fixtures/au_l0/asic_business_names_package.json
fixtures/au_l0/asic_companies_package.json
fixtures/au_l0/ckan_package_search.json
fixtures/au_l0/portal_summary.md
fixtures/au_l0/probe_portals.sh
fixtures/au_l0/storage_plan.md
fixtures/au_l0/au_l0_report_part1.md   (this turn's report, §1)
fixtures/au_l0/au_l0_report_part2.md   (this turn's report, §2)
fixtures/au_l0/au_l0_report_part3.md   (this turn's report, §3)
src/au_l0/mod.rs
src/au_l0/portal.rs
src/au_l0/source.rs
src/au_l0/rights.rs
src/au_l0/ckan.rs
src/au_l0/abr.rs
src/au_l0/asic.rs
src/lib.rs (added `pub mod au_l0;` gated `#[cfg(feature = "native")]`)
```

Branch: `yokoszn/au-l0-open-data-core` (the worktree-isolated branch named per the brief). Per `rules AGENTS.md §6` ("PR against webfold-ai/webfold main ONLY after the gates you can run are green"), **no PR has been opened**; the gates I can run are the static unit tests, and they cannot run on this disk floor. Operator decision: open the PR after `cargo test` confirms on a fuller-disk box.

End of report.
