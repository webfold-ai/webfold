# Attribution

What webfold is built from: the upstream code and designs it adapts, the in-house modules it carries, its
dependencies and its licence history. `NOTICE` carries the notices that must travel with the source;
`THIRD-PARTY-NOTICES.md` covers the bundled fonts, the lifted source files and stored third-party data;
`THIRD-PARTY-LICENSES.md` lists every locked dependency with its licence.

## Upstream code and designs (permissive licences; notices retained)

| what | where in this tree | source | licence |
|---|---|---|---|
| Profile lock, atomic cookie-cache write, expired-cookie drop (reworked onto webfold's cookie jar and error style) | `src/profile.rs` | moli, https://github.com/lexmount/moli at commit 1e08c68 (`moli-browser-profile`, `moli-cookie-cache`) | Apache-2.0 OR MIT |
| Chrome and Firefox cookie-store readers and decryption (adapted; each file names moli in its header) | `src/cookie_import/` | moli at commit 1e08c68 | Apache-2.0 OR MIT |
| `EventSourceParser` (lifted; only module path and visibility changed) | `src/cdp/live/eventsource.rs` | moli, `moli-renderer-v8/src/network_host/event_source/parser.rs` | Apache-2.0 OR MIT |
| Login candidate selectors, their preference order and the origin binding that confines a credential to its site (reworked) | `src/cdp/login.rs` | agent-browser, https://github.com/vercel-labs/agent-browser at commit 372ac5c (`cli/src/native/actions.rs`) | Apache-2.0 |
| SEO/GEO workflow skill package: the scripts, data files, templates and reference notes (carried with attribution headers and reworked onto webfold's tooling and routing) | `skills/seo-suite/` | everyinfra/seo-skills, https://github.com/everyinfra/seo-skills at commit c8395223017149886d3af1f6855005745abe1882 | Apache-2.0 |
| SEO core-audit checks, behavioral ports (method and test expectations only; no source text copied): the news-sitemap module and its collector facts, the per-hop redirect-chain hygiene, the orphan fix planner, the health view with its action plan and fix estimate, the trust-signal score, the CORE-EEAT subset, the hreflang language-code rule, the per-market title and description lengths, the schema rating-range and placeholder rules, the field-data judgments and client (PSI and CrUX shapes, thresholds, merge, the funnel CSV, the exit-code matrix, the input checks), the pre-launch checklist, the fix-artifact generator and the per-category persistence (item 782, slice S2) | `crates/webfold-seo/src/seo_rules/crawl/news_sitemap.rs` (with `seo_probe/sitemap.rs`, `seo_probe/sitemap/xml.rs`), `seo_rules/crawl/redirects.rs`, `seo_rules/links/orphan_fix.rs`, `seo_report/health.rs`, `seo_rules/geo/trust.rs`, `seo_rules/content/core_eeat.rs`, `seo.rs` (`is_valid_hreflang`, `market`), `seo_rules/schema/types.rs`, `seo_field.rs` (with `seo_field/client.rs`, the keyed client, and `cli/seo_field.rs`, its command), `seo_report/launch.rs`, `seo_report/fix_plan.rs` (the fix-artifact generator), `seo_report/envelope.rs` (the per-category persistence and resume) | everyinfra/seo-skills at commit c8395223017149886d3af1f6855005745abe1882 (`news_sitemap_check.py`, `redirect_chain.py`, `orphan_fix.py`, `health_score.py`, `envelope.py`, `fix_plan.py`, `trust_signals.py`, `core_eeat.py`, `hreflang_cluster.py`, `site_audit.py` with `scripts/markets.json`, `schema_lint.py`, `field_data.py`, `launch_check.py` with `data/launch-checklist.json`, and their tests) | Apache-2.0 |
| PageIndex-shaped document tree and its worst-case-search-cost laws (`should_expand` / `should_merge`) | `src/doctree/` | VectifyAI/PageIndex, https://github.com/VectifyAI/PageIndex (`tree_optimize.py`, MIT) | MIT |
| Liberation Fonts 2.1.5, twelve subset faces (bundled behind `bundled-fonts`) | `assets/fonts/` | Liberation Fonts, https://github.com/liberationfonts | SIL OFL 1.1 |

The page-script interpreter under `src/cdp/pw/` follows the behaviour of the injected script that ships with
Playwright; no Playwright source is included. The SSIM in `src/crates/webfold-qa/src/visual/ssim.rs` follows the
scikit-image defaults (window and constants); no scikit-image source is included.

## In-house modules (same owner, moved between in-house repositories)

| module | where | moved from | evidence |
|---|---|---|---|
| `doctree` | `src/doctree/` | the `memoryfold` crate, now the `memory` module of webfold-ai/iotadb | the file header of `src/doctree/mod.rs` (rev bec19e1, MIT OR Apache-2.0) |
| `webfold-qa` (visual regression and QA) | `src/crates/webfold-qa/` | the former `webfold-ai/webfold-qa` repository, archived 2026-11-19 | the crate doc of `src/crates/webfold-qa/src/lib.rs` |
| OSINT faces and collection policy, the embedded render/interaction engine, the JSONL/Parquet/Iceberg sinks, the cookie-store import | `src/osint/`, `src/policy.rs`, `src/view/`, `src/sink/`, `src/cookie_import/` | the former crates `webfold-ee`, `webfold-view`, `extract4llm` (auspublic-core, iceberg-sink) | the feature and dependency comments in `Cargo.toml` |
| Web Bot Auth signing | `src/webbotauth.rs` | primitives from apeiron (`ed25519_*`, `sha256`, `base64`) | the module doc |

## Dependencies

The root lockfile resolves 517 packages: the three workspace members (`webfold`, `webfold-auth`,
`webfold-qa`) and 514 third-party packages with every feature enabled. The default-feature build compiled
327 crates. Every third-party package is listed in [THIRD-PARTY-LICENSES.md](THIRD-PARTY-LICENSES.md) with
its licence and source, generated from `cargo metadata --locked --all-features --format-version 1` on the
build box.

No package is under a copyleft-only or non-OSI licence. The only copyleft licence string in the graph is
`MIT OR Apache-2.0 OR LGPL-2.1-or-later` on `r-efi` 5.3.0 and 6.0.0, satisfied by its MIT and Apache-2.0
alternatives. `deny.toml` enforces the allow-list and the source list; `cargo deny --locked check licenses
sources` and `cargo deny --locked --all-features check licenses sources` (cargo-deny 0.20.2) both exit 0.

Git dependencies, all from public repositories under `github.com/webfold-ai`: `apeiron`, `wirefold`,
`transcode` (MIT), `ruler`, `superdocuments` (which also provides the `sheetfold` spreadsheet reader), `transport`, and
`iotadb-bm25` and `kleis` from `iotadb`. The corpus-review tool (`tools/corpus_review/`) and the benchmark
harnesses (`bench/`) keep their own lockfiles; the harnesses pin older webfold revisions and are described in
`bench/docs/REPRODUCIBILITY.md`.


The `skills/seo-suite/` lift (item 782) records its per-file accounting in
`skills/seo-suite/LEDGER.md`; the capability matrix
(`skills/seo-suite/data/capability-matrix.json`) pins the source commit and
carries each row's landing target and lane. Behavioral ports routed to
`crates/webfold-seo` and the audit-product repository land with their own
slices and are attributed there; the slice S2 ports in `crates/webfold-seo`
are the row above, each module's doc comment naming its source script.

## Relicensing history

The repository's first commit is 2026-09-12. It was licensed `MIT` until 2026-09-17 (commit 6736c134,
"relicense under FSL-1.1-ALv2"), then `FSL-1.1-ALv2` until 2026-11-06 (commits a8ccc9be and d7d04b30,
"License: Apache-2.0 only"). It is Apache-2.0 now (`LICENSE`, the `license` field of `Cargo.toml`). Because
of the FSL period, versions of the source under a licence that is not OSI-approved exist in the git history.

## Owner confirmations

- The copyright holder for first-party code is `TWN Group Pty Ltd` (the owner's recorded decision of
  2026-11-30 on Orca item 59; `NOTICE`, the `src/render/` headers and the packaging metadata carry
  `Copyright 2026 TWN Group Pty Ltd`). guardfold's and terredactal's `NOTICE` carry the same holder;
  caretaker's `NOTICE` carries `Copyright 2026 Webfold contributors` instead.
- Upstream copyright holders, licence texts and attribution for lifted code are retained as published; no
  first-party holder line replaces them.
- The contributors to the MIT and FSL-1.1-ALv2 versions agreeing to Apache-2.0 is recorded for guardfold in
  its own `ATTRIBUTION.md`; no such record exists in this repository.
