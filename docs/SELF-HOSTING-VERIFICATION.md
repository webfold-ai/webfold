# Standalone search/crawl verification — 2026-11-16

Operately: `replace-the-searxng-link-EwGTvI7bDKkA7OW1b06cnT`.
Core PR [161](https://github.com/webfold-ai/webfold/pull/161); hosted integration
PR [74](https://github.com/webfold-ai/webfold-saas-api/pull/74).

## Source and runtime identities

- Core implementation: `9430482786ef376576444b32eceb8f287dcdf935`.
- Hosted wrapper: `eb3fea8cae5c8f71575b3978ff819262cb27c806`, including main
  `c24d6e5` (bookmark hardening, cross-process leases, event log and OSINT routes preserved).
- Authoritative store source: `webfold-ai/iotadb`, `7313947d79ebc6538202be5028a30caad57f8e2a`
  (merged posting PR24 and event-log PR25). A GitHub source snapshot was built locally
  with `cargo build --offline -p sangdb-server`. Its committed lock required refreshing
  locally; this is **not** evidence of a successful `--locked` store build.
- Verified store binary SHA-256:
  `1a4f21b1029d7cbb8ccc6219790fc753be790d5e02eb46d985fc3c7aefe46d4f`.
- Verified standalone API binary SHA-256:
  `9262aa039586118b569513cd9a5b377719fa7625f2415622270c21706b45b985`.
  Built with `--locked --offline --no-default-features --features native,secrets,osint`.

These hashes identify local development binaries, not published release images.
Shared Cargo targets can be overwritten by another checkout's build: the smoke script
copies its API binary into its own work directory before starting either process.
Baseline test archives were built sequentially; the current root was rebuilt afterwards
and nonzero focused test counts checked explicitly.

## Tested gates and named baselines

| Gate | Named baseline | Implementation |
|---|---|---|
| Core lib, same CDP test excluded explicitly | `1554658`: 1915 passed, 4 ignored, 1 filtered | 1937 passed, 7 ignored, 1 filtered |
| Core `clippy --lib --no-deps` | `1554658`: 10 root + 10 transport warnings, 0 errors | same 10 + 10, 0 errors |
| Core ordinary dependency-inclusive clippy | `1554658`: vendored transport 21 warnings / 1 error | same dependency error; not clean |
| Core real-store search service, including ignored | baseline had no service | 12 passed, 0 failed |
| Core real-store RESP/posting/reconnect tests, including ignored | `1554658`: 3 RESP tests | 14 passed, 0 failed |
| Existing flaresolverr binary tests after ingress bounds | not rerun on baseline | 10 passed, 0 failed |
| SaaS real-store binary suite, `--include-ignored --test-threads=4` | main `c24d6e5`: 243 passed | 236 passed |
| SaaS `clippy --all-targets` | main `c24d6e5`: 54 binary / 30 binary-test warnings, 0 errors | 52 / 28 warnings, 0 errors |
| SaaS ordinary no-fail-fast suite | earlier main `44f498a`: 39 lib + 177 binary, 30 ignored | after preserving newer main: 43 lib + 192 binary + 2 preview tests; 44 binary + 7 race tests ignored |

SaaS's seven fewer real-store binary tests are accounted for: nine RESP reconnect
cases and one index namespace case moved to core; three native-search wrapper cases
were added. The namespace case was also compiled into the old library test target.
The later ordinary-suite count additionally includes preserved upstream tests; it is
not an attribution of those additions to this refactor.

The seven cross-process race scenarios **passed** with `--test-threads=1`. Each scenario
still runs two real API processes and concurrent client operations. Running scenarios
in parallel first failed (1 passed / 6 failed): upstream `tests/races.rs` uses one
process-ID-only directory for every scenario, causing KLEIS lock collisions and 401s.
No production lock or test oracle was weakened; scenarios were isolated by serializing
only the outer test runner. Unit/live-store suites otherwise used the settings shown above.

An older posting-only store binary initially failed seven new event/OSINT cases with
explicit event-log 404s; another test could not bind/start under the parallel fixture load.
Those failures were not discarded as successful evidence. Building canonical `7313947`
and rerunning the full live suite produced 236/236.

## Native binary smoke: no SaaS environment

Reproducer:

```sh
python3 tools/webfold/selfhost_smoke.py \
  --api-bin /path/to/webfold-api \
  --iotadb-bin /path/to/sangdb-server \
  --work-dir /path/to/a-new-owned-directory
```

The script passes only PATH, HOME and explicit standalone settings to the children.
No SaaS URL, billing/identity service, provider key or cloud credential is inherited.
It ran the API from the core implementation above against the identified store binary:

```json
{
  "security_statuses": [401, 400, 400],
  "crawl_indexed": 1,
  "private_destination_refused": true,
  "native_results": 5,
  "cache_survives_SIGKILL": true,
  "corpus_survives_SIGKILL": true
}
```

The crawl was `https://example.com`; native search was Wikipedia for `Rust programming
language`. Both API and store were SIGKILLed. A fresh query after reopening also found
the crawled corpus URL, not merely a cached native answer. The three security statuses
are missing bearer, request-supplied scope, and request-supplied BYOK engines respectively.
These are functional smoke cases, not held-out relevance or latency measurements.

The smoke first exposed a real ranking boundary: query `example domain` had 1 corpus
hit and 50 native hits, but raw BM25 was below flat native scores and the corpus URL
fell outside top 50. The assertion was retained. Voters now contribute
`weight / (rank + 1)` on a common scale; the same smoke passes. The `webfold-index`
weight is operator-configurable. No competitor superiority follows from this result.

## Negative controls

Each source mutant was restored before clean verification:

1. Remove scope from the posting table namespace: live isolation gate **0 passed / 1 failed**.
2. Disable crawl's robots-policy flag: live crawl gate **0 passed / 1 failed**.
3. Remove rank calibration: live corpus-ranking gate **0 passed / 1 failed**.
4. Run the same restart scenario with RAM-only iotaDB: both cache and corpus disappear,
   while the durable scenario survives SIGKILL. Both expected-outcome controls pass.
5. Private caller-provided results rank, but the core's operator writeback remains empty.

Restored real-store service suite: **12 passed**. The robots flag control checks that
this caller enables the existing native gate; it is not a new proof of that gate's parser
or redirect semantics. Core's existing SSRF/robots policies remain the network authority.

## Remaining release gates — not a clean full-gate claim

- Latest unfiltered core library run: **1937 passed, 1 failed, 7 ignored**. The existing
  eight-second CDP recorded-transcript screenshot test failed in isolation on both the
  current tree and pristine `1554658`. An earlier full current run passed 1938/1938;
  the same-test-excluded comparison above is the stable bounded result, not a hidden skip.
- `tools/webfold/check.sh` stops while materializing its pre-existing review bundle:
  `No such file or directory: 'benchmarks'`. Later full-gate stages therefore did not run.
- Core dependency-inclusive clippy has the pre-existing vendored transport
  `inherent_to_string_shadow_display` error. Neither repo's warning-bearing result is a
  strict `-D warnings` pass. Only owned Rust files were formatted; their format gate passes.
- GitHub job `133216489055`, run `43843123022`, has no steps: its annotation says recent
  account payments failed or the spending limit must be increased. Failed CI badges are
  not evidence that compilation ran on those runners.
- `native` alone and the fully no-default library profile still have existing feature-gating
  gaps in CDP/corpus/other modules. The supported standalone feature set is documented.
- Systemd is an installation template, not an applied production deployment. Compose
  configuration validates without SearXNG or its secret; the actual container/Kubernetes
  deployment was not built/applied. Legacy volume and StatefulSet identities are preserved
  to avoid accidentally creating empty storage during renaming.

Implementation is available for review. These outstanding release gates prevent a claim
that the complete repository DoD or production deployment has passed.
