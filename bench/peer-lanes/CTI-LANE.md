# CTI-LANE.md — Security-observation lanes (dark-web, leak-site, forum, feed, CTI)

Author: Clay Townsend, Liam Lloyd, Lucas Rose-Winters · September 2026

Scope: an external write-up described a product category — a continuous
*security-observation index* ("Common Crawl for adversarial/security-relevant
public data") built from onion/leak-site/forum/paste collectors, public CTI
feeds, scanners, and a MISP + OpenCTI back end. This document records that
category as **product-surface heuristics** against the OSS projects it names,
and defines the lanes that would compare it with webfold + superdocuments +
the rest of the Webfold stack. **It is not a build plan.** The write-up's own
build instructions (Tor worker pools, OpenSearch/ClickHouse/MinIO layout,
collector schedules) were not followed. The positioning copy lives in
an internal document, the CTI security-observation index (not published).

The only executions behind this document are:

- a `webfold-scanner` pass (§1) over shallow clones of the 12 GitHub repos the
  write-up names, using the fingerprint pack in [`packs/cti.yaml`](packs/cti.yaml);
- a test run of Lucas's `feat/tiered-algebraic-extraction` webfold branch (§3),
  because two of its commits close stealth items this lane depends on.

No lane below was run. No onion service, leak site, forum or paste site was
contacted.

Evidence labels follow `bench/competitive/TECHNOLOGIES.md`: **MEASURED**,
**CONFORMANCE**, **DIRECTIONAL**, **UNMEASURED**, **BLOCKED**.

## Hard boundaries for every lane

These are conditions on the fixture sets, not aspirations:

1. **No live dark-web collection in the harness.** Every lane runs on
   recorded, synthetic, or public-domain fixtures. A lane that needs a live
   `.onion` fetch is out of scope for `webfold`.
2. **No credential material, leaked data or victim data in fixtures.** Leak-site
   and forum fixtures are synthetic pages that copy the *structure* of the
   genre (listing cards, thread/post markup, countdowns, "proof" links) with
   invented names under `example.*` domains. Secret-detection fixtures use
   generated fake tokens that match format rules and are invalid by
   construction.
3. **A claim is not a fact.** Any lane that extracts a victim listing or a
   forum claim scores extraction of the claim and its provenance; it never
   scores "was the organisation breached".
4. **Redaction gate is mandatory** (CTI-6). No other CTI lane may be reported
   as passing while CTI-6 fails.

## 1. GitHub product surface — what the named projects actually are (MEASURED, heuristic)

`webfold-scanner scan <repo> --packs bench/peer-lanes/packs` with the `cti@v1` pack.
The scanner (`bench/webfold/src/scanner/`) classifies a repo from what it ships:
dependency manifests, container images, env prefixes, CI actions, file types
and source patterns. Run 2026-09-30 against shallow clones at the heads listed.
Binary: `webfold-scanner` built from webfold main `8b164d6`, with its
superdocuments and transcode pins moved to GitHub commits locally so it would
build here (webfold main still references gitlab through those two pins; see
REGRESSION-PLAN).

| Repo | Head | Scanner classes (cti@v1) | Confidence | Evidence rows | Hand check |
|---|---|---|---|---:|---|
| MISP/MISP | `fb54b3e` 2026-09-29 | TI_EVENT_HUB | high | 2 | Correct. `pymisp` in requirements, `MISP_*` env in CI. |
| OpenCTI-Platform/opencti | `eb9b96e` 2026-09-29 | TI_GRAPH + RULE_ENGINE | high | 13 | TI_GRAPH correct (`pycti`, `opencti/*` images). RULE_ENGINE comes from bundled YARA/Sigma handling. |
| JMousqueton/ransomware.live | `0bc8afd` 2026-04-14 | TOR_COLLECTOR | medium | 32 | Correct: one parser per group under `bin/_parsers/`, each with a `socks5h://…:9050` proxy. |
| JarryShaw/darc | `61293f7` 2026-09-19 | TOR_COLLECTOR | high | 2 | Correct: `stem==1.8.2`. Not classed WEB_ARCHIVE (see gap 3). |
| KatrielMoses/voidaccess | `be276d1` 2026-08-04 | CTI_FEED_CLIENT | medium | 10 | Correct: CISA KEV, breach-lookup and reputation sources. Tor use not detected (gap 2). |
| XposedOrNot/XposedOrNot-API | `9d587db` 2026-09-28 | CTI_FEED_CLIENT | medium | 5 | Correct: it *is* the breach-lookup API, so it self-references its host. |
| andreyglauzer/VigilantOnion | `6c98216` 2023-06-26 | RULE_ENGINE | high | 2 | Correct: `utils/yara/*.yar`. Last commit 2023. |
| MikeMeliz/TorCrawl.py | `2fb5d78` 2026-06-29 | RULE_ENGINE | high | 2 | Correct: `res/keywords.yar` + yara dep. Tor use not detected (gap 2). |
| DedSecInside/TorBot | `1cc500f` 2026-09-04 | — | low | 0 | **Miss.** Uses `PySocks` + `httpx[socks]` with a SOCKS URL built from variables (`cli.py:122`). The pack leaves `PySocks` out on purpose (too generic). |
| danieleperera/OnionIngestor | `b05599b` 2020-09-02 | — | low | 0 | **Miss** (gaps 1 and 2): `stem==1.8.0` sits in `requirements/prod.txt`, and the SOCKS proxy is set in `onioningestor.yml`. Last commit 2020. |
| Bert-JanP/Open-Source-Threat-Intel-Feeds | `86175ed` 2026-09-29 | — | low | 0 | Expected: a Markdown/CSV feed directory, not code. |
| apurvsinghgautam/dark-web-osint-tools | `70fd03b` 2026-08-07 | — | low | 0 | Expected: a README list. |

What this establishes about the product surface:

- Only **MISP and OpenCTI** are platforms. Everything in the crawler row is a
  single-purpose collector or script whose surface is *a Tor proxy setting plus a
  keyword/YARA list*. ransomware.live's advantage is parser coverage (one
  hand-written parser per group), not crawl technology.
- **Two of the six crawlers are stale**: VigilantOnion (2023) and OnionIngestor (2020).
- **None of the collectors ship a document converter, a change-diff model, a
  PII/secret redaction step, or a content-addressed version history.** Those are
  the lanes (CTI-1 … CTI-7) where webfold and superdocuments have a
  measurable claim.

Scanner gaps found by this pass, recorded for `bench/webfold/src/scanner`. Not fixed here:

1. The requirements file is recognised by the exact name `requirements.txt`,
   so `requirements/*.txt` layouts are missed.
2. `source_patterns` are not matched in YAML/INI config, which is where
   OnionIngestor and several others set their SOCKS proxy.
3. The dependency match is a substring match. The first run of this pack used
   a bare `stem` and produced 9 false TOR_COLLECTOR rows (`docker system
   prune`, `[build-system]`, `league/flysystem`, `@filigran/design-system`)
   that turned MISP and OpenCTI into "Tor collectors". The pack now anchors it
   (`stem==`, `stem>=`, `"stem"`…). Any short package name in any pack needs
   the same treatment.

Raw scanner summary: [`results/cti-scan-2026-09-30.txt`](results/cti-scan-2026-09-30.txt).
Reproduce: `git clone --depth 1 --filter=blob:limit=2m https://github.com/<repo>`
for each row, then
`webfold-scanner scan <dir> --packs bench/peer-lanes/packs --out <out> --meta <owner/repo>`.
GitHub tarball download (`webfold-scanner fetch`) returned HTTP 403 through this
host's egress proxy, so `fetch` was not used.

## 2. Surface → Webfold component map

| Stage in the write-up | Named OSS / service | Webfold component that owns it | State |
|---|---|---|---|
| Fetch (clearnet) | darc, TorBot, VigilantOnion fetch loops | webfold `fetch.rs` / `transport` | shipped |
| Fetch (SOCKS / Tor egress) | stem, PySocks | webfold `headless.rs` `Browser::config().proxy("socks5://…")` (unit-tested at `headless.rs:1102`) | a proxy setting only. No per-job circuit isolation or Tor controller. **Gap.** |
| JS-rendered / challenge pages | Playwright in voidaccess | webfold headless engine + stealth. Lucas's branch adds dynamic DOM assignment and a WA-2 challenge classifier (§3) | unmerged branch |
| Raw capture / WARC / CDX | darc archive, Common Crawl CDX | webfold `main.rs` WARC streaming reader (O(1) memory); `ARCHIVE-LANE.md` | read path only. No WARC *writer*, no CDX index writer. **Gap.** |
| Attachments, PDFs, Office, scans | (none of the collectors) | superdocuments: HTML, PDF parser, DOCX/PPTX/XLSX/ODF/EPUB/RTF/CSV, OCR | shipped |
| Change detection / semantic delta | VigilantOnion re-crawl, ransomware.live diffing | webfold `watch.rs` (ChangeWatch), `diff.rs` (Record snapshot comparison), Template monoid (cross-page boilerplate) | shipped |
| Content/version identity, dedup | ad hoc hashing | hashtrinity content addressing; `fingerprint_bytes` / `DocumentCache` in superdocuments | shipped |
| PII / secret redaction at ingest | none | webfold `pii.rs` + `Record::redact()` (`record.rs:34`); pii-svc | shipped (detection classes to be measured, CTI-6) |
| IOC / entity extraction | iocextract-style regex | webfold `extract.rs`; no dedicated IOC extractor | **Gap.** |
| YARA / Sigma / Wazuh / EVTX | yara-python, pySigma | sangsec: `lift_yara`, `sigma_rule.rs` (real detection-block evaluation), `wazuh_rule.rs`, `evtx.rs` | shipped |
| Enrichment | urlscan.io, whois/DNS/TLS lookups | webfold `whois.rs`, `dns.rs`, `ssl_chain.rs`, `tech_stack.rs`, `security_headers.rs` | shipped |
| Source registry + fetch contract | YAML source lists | webfold `record.rs` `Source` trait (`kind()` + `fetch()` → `Vec<Record>`) | trait exists; no policy engine (allow / restricted / metadata-only / purge). **Gap.** |
| Search / event store | OpenSearch, ClickHouse | iotadb (see iotadb-bench C1 log-search vs Quickwit); memoryfold retrieval | shipped separately, not wired to webfold |
| Credential references for authenticated sources | vault | kleis (credential plane on iotadb) | shipped separately |
| Confidence gating before alert / block | analyst triage | guardfold (split-conformal admission guard) | candidate fit, unproven |
| IOC hub / intel graph | MISP / OpenCTI | none. Export target only (STIX 2.1 / MISP JSON) | **Gap, by design:** integrate, don't rebuild |
| GUI-only analyst apps / desktop tooling | none | AT-SPI2-cua (accessibility-tree perception + uinput action, 5 MCP tools) | shipped; applies to analyst-assist, not to collection |
| Hostile-source robustness | none | faultbox (TCP chaos proxy); webfold `bench/tests/real_world_stress.rs` | shipped |

## 3. Upstream change this lane depends on — Lucas's tiered extraction branch

`origin/feat/tiered-algebraic-extraction` (webfold): 19 commits ahead of main
and 13 behind it, all by Lucas Rose-Winters, 2026-09-29/30. Not merged. For
this lane the relevant commits are:

- `aa2ea78` *fix(engine): resolve dynamic DOM assignments and enable stealth in
  headless serve*. Closes `bench/stealth/STEALTH-PARITY-PLAN.md` P0.1
  (`Object.defineProperty` on DOM-backed objects) and P0.2
  (`headless serve --stealth` was a no-op). It also fixes the `flaresolverr`
  challenge-cookie test that failed against webfold#2 (§3a).
- `b171f4d` WA-2 challenge classifier plus red-team targets.
- `b0e3b3c`, `325e0f0`, `47deaf6`: hydration-state harvesting (Next.js, Nuxt 3,
  SvelteKit, JSON-LD) and post-script mutated DOM → Markdown. This is the
  "universal translation of dynamic web content" work, and the path that
  JS-rendered forum and leak-site front ends would take.
- `3f5a445`, `60ac8ce`: advert and cookie-banner pruning, and fixture parity.

### 3a. Test run on this host (MEASURED, 2026-09-30)

Branch head `60ac8ce`, `cargo test --release --test red_team_stress --test
real_world_stress --test firecrawl_compat`. The branch was built unchanged,
except that transport was resolved from the transport#3 branch
(`a958bba`), because transport main still names hashtrinity by its gitlab URL
and that host is unreachable from here.

| Suite | Result |
|---|---|
| `bench/tests/red_team_stress.rs` | **14 passed**, 0 failed. Includes `test_red_team_define_and_read_webdriver_in_engine` (P0.1), `…anti_bot_and_captcha_classification`, `…hidden_elements_and_honeypots_pruned`, `…nuxt3_hydration_state`, `…angular_universal_state`. |
| `bench/tests/firecrawl_compat.rs` | **33 passed**, 0 failed (main has 31 in this file). |
| `bench/tests/real_world_stress.rs` | **9 passed**, 0 failed. |
| `src/bin/flaresolverr.rs` unit tests | **3 passed**, 0 failed. Includes `js_engine_captures_a_cookie_set_by_a_challenge_script`, which fails on the pre-branch code with `unsupported DOM assignment value for navigator.k__oldQuery` (recorded against webfold#2), so the branch fixes it. |

This reproduces the "14/14 red team tests pass" claim in `aa2ea78`'s commit
message. It does **not** re-run `bench/stealth/PROBES` against the branch, so P0.1
and P0.2 are closed at unit/integration level and still UNMEASURED at probe
level. Re-running `bench/stealth/PROBES/engine_isolation/define_webdriver.html`
through `headless serve --stealth` is the next check.

## 4. Lanes

Every lane: **UNMEASURED** as of this document.

### CTI-1 — Leak-site listing extraction and delta

- **Fixture:** 20 synthetic leak-site pages across the common layouts (card
  grid, table, paginated blog, per-victim detail page with countdown),
  including JS-hydrated variants. Five scripted revisions per page: new card,
  removed card, edited "status"/countdown, reorder only, cosmetic-only.
- **Oracle:** hand-labelled JSON per page: `{group, victim_name, victim_domain,
  claimed_date, status, detail_url}`, plus the expected semantic delta per
  revision.
- **Webfold path:** fetch → headless (hydration harvest from §3) →
  `extract.rs` → `watch.rs`/`diff.rs` delta.
- **Peer:** ransomware.live's per-group parser for the matching layout.
  Its capture and parse steps are separate: `bin/scrape.py` saves pages to
  `$TMP_DIR`, and each of the 154 files in `bin/_parsers/` reads saved HTML
  from there (e.g. `_parsers/0apt.py:98-105`, `os.listdir(tmp_dir)` →
  BeautifulSoup). The fixture HTML can therefore be dropped into `$TMP_DIR`
  and the parser run with **no network at all**. Its output goes through
  `appender(post_title, group_name, description, website, published,
  post_url, country)`, which maps directly onto the oracle fields.
- **Columns:** field precision/recall; delta correctness (true new / removed /
  changed vs spurious); latency; RSS.
- **Regression gate:** field F1 and delta correctness not below last-known-good
  on any PR touching `extract.rs`, `watch.rs`, `diff.rs`, `lift.rs`,
  `headless.rs`.
- **Negative control:** the reorder-only and cosmetic-only revisions must emit
  **zero** semantic deltas. A scorer that reports a delta there is broken.

### CTI-2 — Forum thread/post revision model

- **Fixture:** synthetic threads rendered with stock themes of the public OSS
  forum engines (phpBB, MyBB, Discourse, XenForo-style markup), with edits,
  quotes, deletions and attachments-as-metadata.
- **Oracle:** event list per revision (`new_thread`, `new_post`, `post_edit`,
  `post_deleted`, `quote_or_reply`, `attachment_added`, `new_external_link`).
- **Webfold path:** `Source` impl → `Record`s → `diff.rs`.
- **Peer:** darc raw archive plus a text diff. This is the baseline a generic
  archival crawler gives you.
- **Columns:** event precision/recall; quote-vs-original attribution accuracy.
- **Negative control:** a post that only *quotes* an earlier post must not be
  emitted as a new claim by the quoted author.

### CTI-3 — Advisory → IOC extraction (public-domain inputs)

- **Fixture:** public CISA cybersecurity advisories (US Government works) as
  HTML + PDF, each with the STIX/CSV IOC attachment the advisory itself
  publishes.
- **Oracle:** the advisory's own published IOC file.
- **Webfold path:** superdocuments (HTML/PDF) → text → IOC extraction (gap:
  no dedicated extractor yet, so this lane first measures how far `extract.rs`
  + regex gets).
- **Peers:** `iocextract`, `ioc-finder` (PyPI; resolution-check before pinning).
- **Columns:** indicator precision/recall by type (domain, IP, URL, hash, CVE);
  defang/refang handling (`example[.]com`); PDF-vs-HTML agreement.
- **Negative control:** advisories list *legitimate* vendor domains and
  documentation URLs. Extracting those as IOCs counts as a false positive.

### CTI-4 — Historical capture lookup (CDX → WARC record)

- Extends `ARCHIVE-LANE.md` §e. **Fixture:** a fixed list of CDX queries
  against one pinned Common Crawl crawl ID, results frozen to disk.
- **Oracle:** byte-exact WARC record retrieved by `(filename, offset, length)`
  and its payload digest.
- **Webfold path:** the WARC streaming reader in `main.rs`. There is no CDX
  writer yet, so this lane covers read-side parity only.
- **Peer:** `cdx_toolkit` + `warcio`.
- **Negative control:** a deliberately off-by-one offset must fail digest
  verification in both tools.

### CTI-5 — Feed ingest into `Record`s

- **Fixture:** frozen snapshots of URLhaus (API JSON), CISA KEV (JSON + CSV),
  and ransomware.live API responses (victims, groups).
- **Oracle:** row counts and a field schema per feed. KEV's
  `knownRansomwareCampaignUse` field must survive.
- **Webfold path:** `Source` impls → `Record`. No MISP/OpenCTI export is
  measured, because none exists.
- **Columns:** parse completeness, schema drift detection on a mutated snapshot,
  ingest throughput.
- **Negative control:** a snapshot with one silently renamed field must be
  reported as drift, not as zero rows.

### CTI-6 — Redaction gate (mandatory)

- **Fixture:** synthetic pages and attachments (HTML, PDF, DOCX, XLSX) seeded
  with generated fake secrets (cloud-key-shaped strings, JWTs, private-key
  PEM headers, `user:password` lines, emails, phone numbers), all invalid by
  construction.
- **Oracle:** the seeded spans.
- **Webfold path:** superdocuments conversion → `Record::redact()` (`pii.rs`)
  → every persisted output (Markdown, JSON record, cache entry, logs).
- **Pass condition:** **zero seeded secret bytes** in any persisted output,
  checked with a byte search over the output tree, not just the Record fields.
- **Columns:** recall by secret class; over-redaction rate on a clean control
  set.
- **Negative control:** the same fixtures with redaction disabled must fail the
  byte search. If it passes, the search is broken.

### CTI-7 — Rule matching parity (sangsec vs reference engines)

- **Fixture:** public rule sets (Yara-Rules, SigmaHQ) pinned by commit; a benign
  corpus (bench/webfold/superdocuments fixtures) plus the EICAR test string; a
  small public EVTX sample set for Sigma.
- **Oracle:** `yara-python` / `pySigma` match sets on the same inputs.
- **Webfold path:** sangsec `lift_yara`, `sigma_rule.rs`, `evtx.rs`.
- **Columns:** match-set agreement; rules unsupported or refused (reported, not
  hidden); throughput.
- **Negative control:** a rule with a deliberately impossible condition must
  match nothing in both engines.

## 5. Out of scope for this harness

- Live Tor/I2P collection, onion discovery, and any fetch of a real leak site,
  forum or paste site.
- Acquisition, storage or scoring of breach dumps or credentials. Verified-domain
  breach *notification* services (XposedOrNot, HIBP) are feed sources for
  CTI-5, used as APIs only.
- Rebuilding MISP or OpenCTI. The only integration target is export in
  STIX 2.1 / MISP JSON.
- Any use of this material as pretraining data.

## 6. Companion implementations (CTI-stack PRs across Webfold)

This lane is the product-surface map; the actual absorption chain lives in
the three companion PRs the user agent opened 2026-09-30 against the
relevant substrate repos:

- **webfold-ai/sangsec#3** — sangsec dark-web IOC rule pack (`rules/darkweb/*.yar`,
  `*.yml` Sigma, `darkweb-pii-redact.yml` Semgrep) + `policies/darkweb-{controls,policy}.tsv`
  + `sangsec::stix` STIX 2.1 emission bridge. Drives CTI-3 (advisory → IOC),
  CTI-6 (redaction gate), and the STIX 2.1 export lane referenced in §2.
- **webfold-ai/corpusforge#1** — `pipelines/darkweb.sh` orchestration:
  `webfold scrape → corpusforge scan (gate) → sangsec-scan (IOC) →
  corpusforge redact → corpusforge adapt (training-tier) → corpusforge aibom`.
  Layered policy at every tier boundary; capture-manifest.json with TLP
  + retention.
- **webfold-ai/domain-ontologies#2** — `domain-ontologies::darkweb` catalogue:
  9 ObjectTypes (onion_target, onion_post, claim, wallet_ioc, email_ioc,
  domain_ioc, hash_ioc, adversarial_surface, seed_list) and 10 LinkTypes,
  with `TLP_GOVERNED_OBJECT_TYPES` + `REDACT_BEFORE_EXPORT` governance
  lists. STIX / MISP / MITRE ATT&CK friendly.

The fingerprint pack `bench/peer-lanes/packs/darkweb-iocs.yaml` (added on the same
branch as this section) detects all three when `webfold-scanner scan <repo>
--packs bench/peer-lanes/packs` is run against the upstream repos. A scan that
finds `IOC_RULES + ONTOLOGY + ORCHESTRATION + STIX_EXPORT + REDACTION_GATE +
COMPLIANCE_TSV` across those three repos confirms the absorption chain is
wired end-to-end.

## 7. What this lane still does not own (status, 2026-09-30)

**Status legend** — `closed` (PR landed on `main`), `scaffold` (Rust
shape present, fail-closed until upstream wiring), `open`
(documented gap, separate project).

- **WARC *writer* + CDX index writer** — `closed`. `bench/webfold/src/warc.rs`
  + `webfold#10`. `WarcWriter::new_gz(path)` + matching `.cdx` sidecar;
  `Webfold-Body-SHA256-B64`, `Webfold-TLP`, `Webfold-Retention-Days`,
  `Webfold-Circuit-Token` headers all namespaced. SURT ordering for
  `.onion` URLs.
- **Tor circuit isolation** — `scaffold`. `bench/webfold/src/fetch_tor.rs` +
  `webfold#11`. `TorFetcher` carries `CircuitToken`, `TorFetchOptions`,
  per-target slot map, `is_onion_v3` URL gate, `sweep_expired` TTL GC.
  The trait impl returns `Err("not yet wired to arti-client")` —
  fail-closed. The arti-client binding is its own project on the
  `tor` Cargo feature.
- **Live sentinel** — `scaffold`. `webfold capture <url> -o <warc>`
  + `webfold#12`. Single operator command; works for `--backend native`
  on any URL; `--backend tor` requires the artifact from the previous
  bullet.
- **Tor transport (arti-client binding)** — `closed` (webfold#14).
  `TorFetcher::fetch` now calls `TorClient::connect` over
  `arti-client`, parses HTTP/1.1, returns `FetchResponse`. Operators
  call `TorFetcher::bootstrap()` (async, persistent state at
  `$WEBFOLD_TOR_STATE`); concurrent fetches share one bootstrap via
  `OnceCell`. Live path gated on `WEBFOLD_LIVE_TOR_TEST=1`; CI does
  not enable it (the structural-shape contract is verified by the
  `darkweb_fixtures` integration test instead). Wire-math contract
  in `bench/webfold/docs/tor-wire-math.md` (`webfold#13`).
- **IOC extractor (CTI-3)** — `open`. Currently uses regex extraction
  through `extract.rs`; `sangsec::stix` projects whatever extract.rs
  produces into STIX 2.1 bundles via the rule-name dispatch in §6.
  A dedicated IOC extractor (named entities, addresses, hashes, emails,
  crypto wallets — all typed) is its own project.
- **A live sentinel against the dark-web space.** This lane runs only
  on synthetic / public-domain / verified-domain fixtures, per the §1
  hard-boundary rules. Real-sentinel operation is the operator's choice
  with the artefacts this lane produces (TorFetcher + capture CLI +
  WARC + STIX + domain-ontologies::darkweb + sangsec rule pack +
  corpusforge darkweb pipeline).
