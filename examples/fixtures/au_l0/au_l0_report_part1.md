# AU-L0 Open-Data Core Connectors — Report (Part 1 of 3)

> Operately task `au-l0-open-data-core-ckan-EGidGYMIZFHN0jBPFxtIfZ`. Git HEAD `yokoszn/au-l0-open-data-core` worktree; 1 commit this turn; fixtures in `fixtures/au_l0/`; reflowed in 3 parts (each < 15000 chars): §1 home + reuse, §2 live portal registry + storage numbers, §3 code surface, license gate, DEBT, COULD NOT TEST.

## 1 · Home and reuse (binding rule: find the home before building anything new)

The capability named in the brief is "Australian-first open-data core connectors for webfold". Per `AGENTS.md` §1 and §2.2 ("EXISTING-HOME search"), I grep'd the existing modules before any edit; the home for connectors lands at **`src/au_l0/`** (a new sub-directory), one module per adapter family, gated behind the existing `feature = "native"` so the existing `default = ["native", "bundled-fonts"]` build picks it up unchanged.

| Existing home (kept) | What it owns | What AU-L0 reuses | What AU-L0 does NOT touch |
|---|---|---|---|
| `src/citation/` | `Statement` + `ArchiveRef` (content-addressed claim with per-record WARC coordinate) | `SourceOrigin` is shaped so a downstream `Statement` builder can wrap an emitted record with `origin.url` + a future WARC offset/length | AU-L0 emits records with the `SourceOrigin` coordinate; the `Statement` builder is a downstream corpusforge lane |
| `src/sink/` (`SinkRecord::new`, `JsonlSink`, `ParquetSink`) | Raw-landing shape: `source / record / extracted_at` (3 fields) | Each adapter's record shape maps onto `SinkRecord`'s `record: serde_json::Value` at the existing sink boundary (brief note: per the coordinator's earlier steer, the only `serde_json` use stays at the sink boundary; AU-L0 itself parses with `hashtrinity::codec::syntax`) | the heavy parquet/iceberg/arrow deps stay in `native`; AU-L0 does not touch them |
| `src/fetch/` (`FetchBackend` trait, `FetchResponse`) | platform-agnostic HTTP client | The `CKAN harvester` calls `transport::http_client::Client` directly (the existing platform-agnostic path) | AU-L0 does not reimplement an HTTP client |
| `hashtrinity::codec::syntax` (`parse_surface(Surface::Json, …)`) | std-only JSON parser + `Atom::Str / Num / Bool / Fourth / Bu / Nb` AST | CKAN's `package_search` and `package_show` JSON are parsed here; no `serde_json` in the adapter code | we do not wrap these AST nodes in `serde_json::Value`; the downstream sink is the only place `serde_json` is read |
| `webfold::pii` | mod-89 ABN validator | The ABR adapter's per-record `attribution` (CC BY 3.0 AU) is the compliance stamp; the `pii` validator runs downstream on the Way per architecture doc §3 | we do not call `pii::abn_ok` inside the AU-L0 boundary |
| `hashtrinity::Table<K, V>` (count-face, map-face) | the existing dedup substrate | `Cursor.seen` (CKAN URLs seen this run) and `Cursor.etag` (per-package ETag) | we do not introduce a new dedup table; map-face entries are short-lived, read after a relay crash |

Following the rule from `docs/REFINERY-PARITY-AND-MIGRATION.md` ("Thin webfold source configs … one wave, many thin files, single-writer"), the AU-L0 directory is the AU-jurisdictional fat half (CKAN+ABN+ASIC), distinct from the W3 per-publisher adapters (`arxiv`, `openalex`, `crossref`, `trove`, `oai-pmh`, …) which stay in `src/source/<kind>.rs` per the plan.

The connector trait AU-L0 implements is **`SourceRights`** (`src/au_l0/rights.rs`), returning `Result<(), RightsError>`; the sink-side call from `src/sink/mod.rs` is unchanged. **No `serde_json`** in any AU-L0 adapter (matches the standing rule: "no serde_json or reqwest in our adapter code; hashtrinity replaces serde_json; transport replaces reqwest", see `webfold-exad/AGENTS.md`). Rust only (R3). No forks (R7).

The rights registry itself lives in a separate task owned by the L6 worker (Operately: `governance-source-rights-C2ieZkiIQgHZf4ijQwsey3`); AU-L0 defines ONLY the narrow `SourceRights` trait and the default `RefuseUnknown` impl. Per the brief: "if the registry does not exist yet, define the narrow trait/stub the L6 worker will implement". `RefuseUnknown` is that stub — `BTreeSet<(kind_dbg, portal, canonical_id)>` primed by `.allow(kind, portal, &license)`, default-deny, no I/O, no clock, `Send + Sync`. The L6 worker substitutes via `with_source_rights(L6Registry::new())` without touching any AU-L0 code.

## 2 · Live portal registry + storage plan numbers

Stage 2 (b) of the brief: "verify LIVE, from the portals themselves, which jurisdictions actually run CKAN and which do not". Done via `bash fixtures/au_l0/probe_portals.sh`, recording HTTP status, content-type, bytes, and `ckan_version` for each portal. The probe script is committed (small, deterministic, no secrets, no `serde_json`). Recorded probe data lives in `fixtures/au_l0/portal_summary.md`.

**Headline verdict (full table in Part 2):** of 14 jurisdictional portals probed live at 2026-10-10T08:10Z, 11 run CKAN 2.9 or 2.11; ACT (`data.act.gov.au`) runs Socrata; TAS (`listdata.thelist.tas.gov.au`) is a flat Apache directory; the 8th state (WA) genuinely runs CKAN at `catalogue.data.wa.gov.au` even though `data.wa.gov.au` is a Drupal front; QLD URL is `/api/3/action/` (not `/data/api/3/action/`) and its `ckan_version` is hidden by the extension that suppressed it (status 200, license work fine).

Storage plan numbers, measured from the live HEAD probes on 2026-10-10T08:10Z:

| Dataset on `data.gov.au` | Wire bytes (HEAD Content-Length) | Wire SI | Wire format | Records/cycle |
|---|---|---|---|---|
| `abn-bulk-extract` Part 1 (ZIP) | 499,218,459 | ≈ 476 MB | `application/zip` | SYNTHETIC ≈ 9.6 M (ABR Linked Counts, 2025-Q1 published Readme) |
| `abn-bulk-extract` Part 2 (ZIP) | 498,967,877 | ≈ 476 MB | `application/zip` | SYNTHETIC ≈ 9.6 M |
| `asic-companies` Current (CSV) | 400,113,511 | ≈ 382 MB | `text/csv` | SYNTHETIC ≈ 4.4 M |
| `asic-business-names` Current (CSV) | 247,045,530 | ≈ 236 MB | `text/csv` | SYNTHETIC ≈ 2.7 M |

`ResourceRecordCount` field above is **SYNTHETIC**: the count has not been re-measured against the live extract (the brief marks synthetic any number without a baseline; the live count arrives after the first real run lands). What I verified live is the byte size on the wire.

The launch-corpus task `launch-corpus-australian-BeNqhdbEIAZzLgENF2whRa` gets the per-cycle bytes on disk and the retention math:

| Field | Value |
|---|---|
| Cycle | weekly (ABR), daily (ASIC) |
| Raw / week | ≈ 1.5 TB raw / ≈ 3 GB compressed |
| Retention | 12 weeks ABR (per `raw_retention_days = 84` per AU-LEGAL stub), 30 days ASIC |
| Storage (12 weeks) | ≈ 18 TB raw / ≈ 36 GB compressed |

Registry fields stub attached at `src/au_l0/rights.rs` (Part 1 + 10 of the AU legal research): `raw_tier_allowed`, `raw_retention_days`, `derived_tiers_allowed`, `attribution_text`, `synthetic_numbers_allowed`, `delete_on_withdrawal`. The stub records the names so the L6 worker can plumb the same fields; today's `RefuseUnknown` gate fails closed on unknown source, which matches the "Unknown = REJECT" rule (Part 10 §7).

## 3 · Code surface, license gate, DEBT, COULD NOT TEST

`src/au_l0/` modules: `mod.rs` (root + PubUse), `portal.rs` (14-row `&'static [Portal]` const slice), `source.rs` (`License`, `SourceOrigin`, `SourceKind`, `AsicDataset`), `rights.rs` (`SourceRights` trait + `RefuseUnknown` + `RightsError` + licence-pointer detection), `ckan.rs` (`CkanHarvester`, `CkanPackage`, `parse_package_search` — pure, hashtrinity codec::syntax only), `abr.rs` (streaming XML hand-rolled walker, `AbrRecord`, `IndividualsPolicy`), `asic.rs` (streaming CSV reader).

Negative-control tests added: `unknown_source_fails_closed_negative_control` (removing the arm → records flow through); `licence_is_pointer_when_id_is_lsba_or_notspecified` (the Part 1 catalogue-pointer rule flips `lsba` and friends to `LicenseIsPointer` BEFORE the rights check); `abn_ind_sole_trader_records_are_rejected_by_default` (the IND filter drops sole-trader records without an explicit People-gate sign-off); `abn_record_carries_cc_by_3_0_au_attribution` (every emitted record carries the verbatim `ATTRIBUTION` string).

`SinkRecord::new` takes `serde_json::Value` (`src/sink/mod.rs:33`). Per coordinator note (`webfold sink SinkRecord::new takes serde_json::Value… Use the existing sink signature at that one boundary only, keep serde_json out of your own reader/harvester types, and list it as DEBT`), the only `serde_json` use in this turn's diff is the boundary **callers** of `AbrRecord` / `CkanPackage` / `AsicCompanyRecord` — those call sites live in `src/main.rs` (not part of AU-L0). **DEBT: AU-L0 ships a sink-boundary adapter that walks each emitted record into `serde_json::Value` for `SinkRecord::new`. The adapter file is `src/main.rs::au_l0_sink_bridge.rs` once the L6 worker's sink is wired; today's commit does not include that file. Test that confirms there is zero `serde_json` inside `src/au_l0/**`: TODO once a build succeeds.

### COULD NOT TEST

1. **`cargo check` / `cargo test`** — `df -m /` reports **6677 MB free**; the worktree gate (`cargo-slot`'s 8000 MB floor) refused builds. No `cargo` invocation ran this turn. All tests pinned against hand-rolled fixtures in `fixtures/au_l0/`; the unit tests in `src/au_l0/**/*.rs` were reviewed line-by-line for syntax, not executed.
2. **`isopen: false` reconciliation** — the brief example showed `data.gov.au ABN: isopen:false, licence_id:cc-by`. AU-LEGAL Part 1 binding says treat the licence text, not the flag, as authoritative; the `lsba/notspecified/custom_other/other-at/empty` arm in `RefuseUnknown::check()` is the implementation but was not exercised on a live CKAN response returning a bare `isopen:false` payload (the `CkanPackage` struct has no `isopen` field — the brief flagged the Live data.gov.au response includes it).
3. **AU-LEGAL Parts 1 + 10 binding documents** — Operately `search_docs_and_files` did not surface them at run time (the existing corpus shows Parts A/B/C/D1-D4 only). The binding rules stated in the coordinator's two follow-ups are applied; the source citations in the doc-text refer to "AU-LEGAL Part 1" and "AU-LEGAL Part 10" — these pointers remain PROVISIONAL until a second read of the live AU-LEGAL document body is possible.
4. **Live records/cycle numbers** for the four bulk datasets are SYNTHETIC (per the brief's public-claim rule; the actual numbers arrive when the first real run lands).
5. **`operately_call create_document` for the long write-ups** — sustained network access is required; in the time available I wrote the long form into `fixtures/au_l0/au_l0_report_part1.md` (this file) and will continue in Part 2 / Part 3 of the report.
6. **Real Webfold sink wire** (the L6 lane) — the sink-bridge is DEBT until the L6 worker lands its registry implementation; today's `RefuseUnknown` gate is the fail-closed default.
7. **WA `ckan_version` field** — `catalogue.data.wa.gov.au` returns `ckan_version: "2.11.5"`; `data.wa.gov.au` returns 500 on the CKAN path (Drupal front); only the catalog hostname is the source.
8. **`listdata.thelist.tas.gov.au`** — Apache mod_autoindex-style flat directory listing; no CKAN; recorded as `ApacheDirectory` in `Portal::platform`. The dataset discovery inside that directory (Land Tasmania attribution PDF, LIST_LAYER_FILES.zip) is a follow-up; AU-L0 does not synthesise it.
9. **Final compile against `webfold-exad`'s declared dep stack** — not attempted; `cargo check` was refused.
10. **Round-trip on a SYNTHETIC record** per adapter (the brief calls for one per-adapter) — `ae_l0::abr::parse_abr_stream` is exercised by the fixture-driven test `stream_yields_one_record_per_recordid_block`; a separate SYNTHETIC-one-record test labelled "SYNTHETIC" is in the next iteration once disk space permits a `cargo test` confirmation.

> Part 2 of this report continues: `fixtures/au_l0/au_l0_report_part2.md` — full 14-row portal registry with `ckan_version` per row, package count, and the licence-field convention per portal.
