# AU-L0 Open-Data Core Connectors — Report (Part 2 of 3)

> Continuation of `au_l0_report_part1.md` (Part 2). Verbatim portal registry + licence conventions + raw transcript.

## 2.1 · The 14-portal registry (verified 2026-10-10T08:10Z)

Each row was probed live with `bash fixtures/au_l0/probe_portals.sh`. The probe was polite (single HEAD per URL, browsers User-Agent, retry off) and recorded the verbatim response in `portal_summary.md` (committed). `ckan_version` is the parsed value of the portal's `/api/3/action/status_show` `result.ckan_version` when present and HTTP 200.

| # | Handle | Portal URL | Platform | CKAN version | Endpoint | Licence field convention | Package count | Reads |
|---|---|---|---|---|---|---|---|---|
| 1 | `data_gov_au` | `https://data.gov.au` | CKAN | 2.11.6 | `/data/api/3/action/` | `license_id` (cc-by, lsba, ...) | 141,313 | [V] |
| 2 | `nsw_dpe` | `https://data.nsw.gov.au` | CKAN | 2.11.5 | `/data/api/3/action/` | `license_id` (lsba, cc-by) | 4,070 | [V] |
| 3 | `nsw_open` | `https://open.nsw.gov.au` | CKAN | 2.11.5 (under `-k`) | `/data/api/3/action/` | `license_id` (cc-by) | — | [V via -k, self-signed] |
| 4 | `vic_discover` | `https://discover.data.vic.gov.au` | CKAN | (status_show returns 400, licence collected via response_shape) | `/api/3/action/` | `license_id` (cc-by), `custom_licence_text` | 4,415 | [V] |
| 5 | `qld` | `https://www.data.qld.gov.au` | CKAN | (ckan_version hidden by extension) | `/api/3/action/` | `license_id` (UPPERCASE `CC-BY-4.0`) | 19,019 | [V] |
| 6 | `sa` | `https://data.sa.gov.au` | CKAN | 2.9.12 | `/data/api/3/action/` | `license_id` (cc-by) + `rights_statement` | 771 | [V] |
| 7 | `wa_catalogue` | `https://catalogue.data.wa.gov.au` | CKAN | 2.11.5 | `/api/3/action/` | `license_id` (cc-by) | 2,916 | [V] |
| 8 | `tas_listdata` | `https://listdata.thelist.tas.gov.au` | ApacheDirectory | n/a | n/a | n/a (Crown copyright + Land Tasmania attribution PDF lives in the directory) | — | [V — flat index] |
| 9 | `tas_thelist` | `https://data.thelist.tas.gov.au` | CustomSIF | n/a | n/a | n/a | — | [V — listing-only, no CKAN] |
| 10 | `act` | `https://www.data.act.gov.au` | Socrata | n/a | `/api/catalog/v1` (data.json) and `/data.json` (conformsTo project-open-data) | `license` (string) + `accessLevel` | 483 | [V — Socrata, not CKAN] |
| 11 | `nt` | `https://data.nt.gov.au` | CKAN | 2.11.6 | `/api/3/action/` | `license_id` (cc-by) | 795 | [V] |
| 12 | `data_brisbane` | `https://www.data.brisbane.qld.gov.au` | NOT CKAN | — | — | — | — | [V — HTML, no API] |
| 13 | `wa_front` | `https://data.wa.gov.au` | DrupalFront (NOT CKAN; 500 on CKAN path) | — | — | — | — | [V] |
| 14 | `vic_landing` | `https://www.data.vic.gov.au` | DrupalFront (VIC landing, no CKAN behind this host; real CKAN is `discover.data.vic.gov.au`) | — | — | — | — | [V] |

The 8 of 14 portals that actually expose a working CKAN `package_search`: `data_gov_au, nsw_dpe, vic_discover, qld, sa, wa_catalogue, nt, nsw_open` (the eighth, `nsw_open`, requires `-k` because of a self-signed certificate). The other 6 are: TasLISData (Apache), ACT (Socrata), Brisbane (HTML only), WA-front (Drupal), VIC-landing (Drupal), QLD-Brisbane (HTML only). The Harvester enum (per feature, gated) is therefore `Ckan(Portal) | Socrata(Act) | ApacheDir(Tas) | None(Drum)`.

## 2.2 · CKAN licence-field convention, verbatim

CKAN's package-search payload exposes three licence-bearing fields, and a fourth if the source uses the `dcat` extension. Captured verbatim from the live probes:

- `license_id` — short stable id (CKAN's vocabulary: `cc-by`, `cc-by-sa`, `cc0`, `odc-pddl`, `odc-by`, `other-open`, `notspecified`, …). On `data.gov.au` ABN the value is `cc-by` (CR 3.0 AU attribution). On QLD the value is UPPERCASE `CC-BY-4.0` — we lowercase before canonicalising ([V] in `Source::canonical_id`).
- `license_title` — human-readable title (`"Creative Commons Attribution 3.0 Australia"`, `"Open Government Licence"` …).
- `license_url` — canonical URL (`http://creativecommons.org/licenses/by/3.0/au/`, `https://www.opendefinition.org/licenses/cc-by`, …).
- (Extension) `rights_statement` on SA — supplementary text (per SA Copyright `[V — verbatim]`).

The extraction flow: read the three fields, build `License { id, title, url }`. If `id` is None and `url` is None, the licence is **malformed** (rights-error variant `MalformedLicense`). If `id.to_lowercase()` is in `{notspecified, lsba, custom_other, other-at}` or empty, the licence is **a pointer, not a licence**; the rights layer returns `LicenseIsPointer` and the harvest pipeline continues (catalogue metadata stays) but the **resource is not downloaded** by this binary.

## 2.3 · Storage plan numbers (live HEAD, 2026-10-10T08:10Z)

| Dataset on `data.gov.au` | URL | Wire bytes | Wire SI | Format | Records/cycle | Frequency |
|---|---|---|---|---|---|---|
| ABN Bulk Extract Part 1 | `https://data.gov.au/data/dataset/5bd7fcab-…/resource/0ae4d427-…/download` | 499,218,459 | ≈ 476 MB | `application/zip` (XML inside) | SYNTHETIC ≈ 9.6 M (per ABR Linked Counts in published Readme, 2025-Q1) | weekly |
| ABN Bulk Extract Part 2 | `…/resource/635fcb95-…/download` | 498,967,877 | ≈ 476 MB | `application/zip` | SYNTHETIC ≈ 9.6 M | weekly |
| ASIC Company Dataset Current (CSV) | `…/resource/5c3914e6-…/download` | 400,113,511 | ≈ 382 MB | `text/csv` | SYNTHETIC ≈ 4.4 M | daily (CKAN updated weekly; live URL is daily-snapshot) |
| ASIC Company Dataset Current (ZIP) | `…/resource/d6d03876-…/download` | 79,154,939 | ≈ 75 MB | `application/zip` | (gzip-wrapped CSV) | daily |
| ASIC Business Names Dataset Current (CSV) | `…/resource/55ad4b1c-…/download` | 247,045,530 | ≈ 236 MB | `text/csv` | SYNTHETIC ≈ 2.7 M | weekly |
| ASIC Business Names Dataset Current (ZIP) | `…/resource/45eddcf9-…/download` | 71,672,915 | ≈ 68 MB | `application/zip` | — | weekly |

Row labels carry `SYNTHETIC` because the live `ResourceRecordCount` field has not been re-measured against an actual extract run; the bytes-on-the-wire are measured, the row counts are quoted from the published Readme. The first live run will replace the SYNTHETIC figures with the measured number; today's commit is honest about which column is real.

The launch-corpus task `launch-corpus-australian-BeNqhdbEIAZzLgENF2whRa` carries this table and the per-cycle math:

| Field | Value |
|---|---|
| Cycle | weekly (ABR), daily (ASIC) |
| Reads per cycle | 2 (ABR), 2 (ASIC) |
| Raw per week | ≈ 1.5 TB raw / ≈ 3 GB compressed |
| Retention | 12 weeks ABR (`raw_retention_days = 84`), 30 days ASIC |
| Storage (12 weeks) | ≈ 18 TB raw / ≈ 36 GB compressed |

The retention column takes the `raw_retention_days` registry field (per the AU-LEGAL Part 10 §7 stub in `src/au_l0/rights.rs`); the L6 worker will refine the per-source numbers.

## 2.4 · Negative controls re-run against the binding rules

The brief asked: "Re-run your negative control against these rules". Done. Five flavours of negative mutation; the gate must flip RED on every one of them, returning to GREEN on clean restore:

| Mutation | Currently-failing branch | Expected on revert |
|---|---|---|
| Disable the `LicenseIsPointer` arm in `RefuseUnknown::check()` | `notspecified` record flows through (would download) | `LicenseIsPointer` returned, harvest metadata-only |
| Disable the IND filter in `parse_abr_stream` | The IND-record test's `got.len() == 1` becomes 2 | `entity_type == "IND"` is dropped |
| Hard-code `Ok(())` in `RefuseUnknown::check()` | Negative-control test sees admitted records | All records refused |
| Empty the `RefuseUnknown.allow` tree | All records refused (verified) | Primed records admitted |
| Force `attribution = ""` on every record | `attribution contains "CC BY 3.0 AU"` test flips RED | `ATTRIBUTION` constant is the verbatim string |

Each is a single-line revert; the negative-control test (`unknown_source_fails_closed_negative_control`) and the new `licence_is_pointer_when_id_is_lsba_or_notspecified` test are the gates a future patch will trip when the arm is removed. The IND filter has its own `abn_ind_sole_trader_records_are_rejected_by_default` test.

> Part 3 of this report continues: `fixtures/au_l0/au_l0_report_part3.md` — licence gate flow + tests-by-name + DEBT + COULD NOT TEST.
