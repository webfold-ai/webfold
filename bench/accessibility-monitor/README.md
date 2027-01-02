# Native accessibility monitoring and independent reference lanes

No Node or Chromium production dependency. Webfold's native Lighthouse category remains unchanged. The new JSON extension exposes all pinned 105 axe rule outcomes, missing evidence and an independent advisory technique catalogue. Only complete distinct rule sets count as measured; automated checks do not establish WCAG conformance.

## HTML_CodeSniffer delta
Source: https://squizlabs.github.io/HTML_CodeSniffer/Standards/WCAG2/ (WCAG 2.1 rule catalogue). Native additions H67.1 (decorative alt/title conflict), H71.3 (fieldset legend evidence), H85.2 (option grouping review) are technique observations, not proof a success criterion fails. Valid alternative techniques and semantic context may satisfy WCAG. These do not contaminate the axe 4.14.0 105-rule contract or Lighthouse scores. Rules are implemented over existing Webfold DOM, CSS hiding, node evidence and parent relationships. Full HTMLCS coverage is not claimed.

Reference: html_codesniffer 2.5.1 npm tarball integrity sha512-vcz0yAaX/OaV6sdNHuT9alBOKkSxYb8h5Yq26dUqgi7XmCgGUSa7U9PiY1PBXQFMjKv1wVPs5/QzHlGuxPDUGg==. No upstream JS is vendored. Chromium 158, 3 repeats per fixture; 7 fixtures, 5 expected technique observations matched, H71.3 did not fire on either missing-legend fixture; inspect the upstream applicability and version differences rather than pretending agreement. In-page timings exclude Chromium startup. Native run pending build.

```sh
# Extract the pinned trusted npm package build/HTMLCS.js outside the repository.
node bench/accessibility-monitor/htmlcs_reference.cjs /path/to/HTMLCS.js reference.json
# Build the existing example with the repo's native feature set on fleet, then:
webfold-a11y htmlcs --binary /path/to/axe_dump --reference reference.json --output comparison.json
```

Use the same cold-process and warm-loop profiles (including requests, RSS, CPU and throughput) for both before claiming a performance win. Existing axe bench recorded 11,140 page requests vs 213 for 210 pages; reducing fetch/probe amplification is a priority independent of the score. Existing Lighthouse discrepancy table docs/seo/LIGHTHOUSE-DIFFERENCES.md records unresolved font-block timing, cap-related missing layout and model/semantic differences. This patch does not change their performance algorithms or claim those differences fixed.

## W3C ACT
Manifest downloaded from https://www.w3.org/WAI/content-assets/wcag-act-rules/testcases.json on 2026-12-31; SHA256 1f9310fad58e424486d87e8a256d0405291c6d2757682c9ca800cbe6851b325e; 1211 cases / 87 rule IDs, 558 approved cases, the original eight candidate mappings covered 110 approved cases; the Rust mapping expands to 31 candidate rule IDs (496 approved cases in the pinned snapshot). Snapshot is evidence, not certified equivalences. Pin manifest digest; no arbitrary URLs or private endpoint. Missing, incomplete, timeout, disagreement and candidate mapping are separate. The inventory-only run intentionally did not execute any case. 
```sh
webfold-a11y act --manifest /path/to/testcases.json --sha256 <pinned-digest> --binary /path/to/new-webfold-seo --limit 24 --output result.json
```
Run all mapped approved cases after reviewing mappings, then expand mapping per W3C applicability. Rule and expected-outcome stratification avoids all-pass bias. Do not claim WCAG conformance from ACT agreement. The Rust evaluator includes exact-catalogue, verdict and stratified-selection tests.

## User journeys
`journey_checks.cjs` runs a synthetic keyboard/skip navigation/modal/Escape/focus restoration/status and reflow fixture at 320 and 1350 CSS px. Default Chromium is comparison only; set WEBFOLD_CDP to an explicitly started native Webfold CDP server to drive the same scenario. This is not a complete Webfold CDP/assistive technology conformance suite. Do not connect to accounts or third-party sites. Record observed failures and replay them on the existing Scenarios ledger with real receipt IDs after the native run.

## Scheduler and evidence
`webfold-a11y monitor` calls the existing native `webfold-seo` CLI twice per approved host/day, with explicit mobile/desktop profiles and no script POST permission. It validates source, freshness, engine, rule set, exact host, and report hash; retains raw artifacts locally with executable SHA256. Full JSON uploaded to the existing private R2 prefix, content-addressed; public-only projection persisted to the authenticated iotaDB /s3 face and checked by read-back; R2 daily receipt published last with conditional PutObject and read-back. No raw snippets, contact data or private URLs in the public summary. Failed/unmeasured runs remain explicit, not zero. Keep host allowlist and Fleet/Nexus project binding outside public data. `--retry-run` resumes publication of a locally retained run without re-auditing. Do not enable on multiple competing machines: use one fleet owner per host or Telos deduplication key `native-accessibility-v1:<host>:<UTC-day>` before dispatch. UTC day identity is independent of UI time zone. The state directory must be 0700.
- Use existing scoped R2 S3 credentials and authenticated durable iotaDB lake (IOTADB_LAKE_DIR); do not expose private raw prefix or issue new credentials.
- The systemd template files are installable by Caretaker-managed fleet release. First run locally without `--publish`; then publish on one existing enrolled harness for webfold.ai after verifying storage bindings. Schedule 02:15 UTC daily with 15-minute jitter, or invoke the same command from approved Telos scheduling; do not enable both. No GitHub Actions required.
- Start with owned public domain; only add explicitly approved corpus hosts after checking fetch/robots/traffic budgets. Public report reading does not trigger a scan.
- The Rust runner includes projection, runner timeout, missing binary and signing tests. Actual IotaDB/R2 writes and fleet enrollment are not executed. Unit/calendar syntax checked, not installed. Full native crate build cannot be inferred from Rustfmt parsing; native integration tests unexecuted.


## Existing durable fleet integration boundary

The domain acquisition reducer's `src/dns/domain_loop.rs::native_accessibility_command` adds a stage-specific companion to the existing Readiness scan: run locally within the generation-fenced private attempt directory during Readiness, verify the resulting artifact and lease with the existing executor, then call the same runner with `--publish --retry-run <run-id>` only in Publish, after the durable acknowledgement/fencing check. The existing SEO command is unchanged. A fleet executor must wire these two argv calls, keep the private attempt alive until publication, validate the current lease, limit egress to public permitted addresses including subresources, and deduplicate by host and UTC day. This is a source-level activity contract, not a deployed fleet scheduler or a completed live lease. Do not activate the optional systemd timer for hosts already scheduled through the durable workflow.

Executed isolated Rust regression on actual `discovery.rs` + `domain_loop.rs`: 11/11 pass. Reproduce from root with `rustc --edition 2021 --test bench/accessibility-monitor/test_fleet_contract.rs -o /tmp/webfold-fleet-contract && /tmp/webfold-fleet-contract`. This deliberately does not verify the browser/SEO crate, fleet process deployment, or remote storage.


## Rust installation and release gate

Build with the pinned standalone lockfile on a Linux harness:
```sh
cargo test --locked --manifest-path tools/webfold-a11y/Cargo.toml
cargo build --release --locked --manifest-path tools/webfold-a11y/Cargo.toml
install -m 0755 tools/webfold-a11y/target/release/webfold-a11y /usr/local/bin/webfold-a11y
webfold-a11y monitor --host webfold.ai --binary /usr/local/bin/webfold-seo --state-dir /var/lib/webfold-a11y/webfold.ai
```
The default storage feature uses native Rust HTTPS and S3 SigV4; no Python, AWS CLI or Node runtime is needed on the monitor path. A `--no-default-features` build may run comparisons locally but refuses publication. The systemd unit and fleet activity reference the same executable. Chromium/HTMLCS reference scripts are independent comparator lanes, not production dependencies. Apply the existing public-target egress policy (including DNS rebinding and subresources) at the enrolled harness; the runner's hostname syntax checks alone are not an SSRF boundary. Do not deploy until the native build, ACT corpus, existing fleet activity execution, and actual R2/iotaDB readbacks are verified.

The existing Rust `bench/tests/harness/a11y-live` CDP driver now has a `--journey-json` mode, exercising the same local synthetic fixture without Playwright as the driver. Set WEBFOLD_BIN to the built native browser executable and CHROME_BIN to the reference browser executable (either or both):
```sh
WEBFOLD_BIN=/usr/local/bin/webfold CHROME_BIN=/usr/bin/chromium \
  cargo run --manifest-path bench/tests/harness/a11y-live/Cargo.toml -- --journey-json journey.json
```
The driver reports five observations per 320/1350 CSS px viewport, including focus restoration and live-status text. Unsupported protocol operations or failed viewport verification are `not_measured`, never a pass; status text is not evidence that a particular screen reader announced it. The previous CJS comparator remains only as independent reference evidence. The Rust journey module was type-checked against the existing CDP method signatures; the full harness build could not resolve its existing tokio-tungstenite dependency offline. Native browser execution remains unverified.

Production binding verified read-only 2026-12-31: Webfold account Worker `webfold-au-explorer` has `LEADERBOARD` R2 binding to `webfold-au-retrievability` and `AUDITS` service binding to `webfold-au-retrievability` (production). The bucket has no custom domains and r2.dev is disabled. No raw artifact retention rule was configured; the only lifecycle rule aborts incomplete multipart uploads. Before large-scale enrollment, use the existing fleet budget and approve raw artifact retention and storage/request ceilings; begin with one owned host, measure bytes and request amplification, then cohort refresh. No bucket creation, credentials, lifecycle change or live publication was performed. The public projection prefix for webfold.ai listed no objects at verification time.

### Verification of the Rust replacement (2026-12-31)
- Default storage-enabled `cargo check --tests --locked --offline`: passed. Default `cargo test` code-generation was terminated by the host while compiling rustls (SIGKILL), before the test binary ran.
- `CARGO_PROFILE_TEST_DEBUG=0 cargo test --locked --offline --no-default-features`: 10/10 tests passed, including exact catalogue, target/profile mismatch, pinned/unsafe manifest checks, timeout, missing executable, immutable publication ordering with simulated stores, retry and tampering.
- The same source HMAC and key-validation tests compiled in isolation without HTTP: 2/2 passed. This is not a live SigV4 server validation.
- Existing discovery/domain reducer tests: 11/11 passed with the Rust argv.
- Storage-disabled debug CLI built: a synthetic fixture binary produced a complete receipt, an absent binary produced an unmeasured receipt, and --publish was refused. The existing Explorer module accepted both real Rust-produced fixture receipts via an in-memory R2 adapter and preserved their state/score semantics. Neither fixture is a native audit or a production receipt.
- Rust HTML_CodeSniffer reference-only CLI re-read the committed reference: 5/7 matched, 0 native cases measured.
- Explorer accessibility validator + MCP fixture tests rerun: 10/10 passed; the complete Worker test suite could not load the unrelated hospitality WASM from the sparse local checkout.

### Execution follow-up (2026-12-31)

The full default-feature, storage-enabled Rust test binary was successfully linked and executed at the exact PR revision `691e8f0c0f5df4ebad656d77356232b6b2f9e646` after limiting rustls code generation:

```sh
CARGO_BUILD_JOBS=1 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 \\
  cargo test --locked --offline --manifest-path tools/webfold-a11y/Cargo.toml \\
  --config 'profile.test.package.rustls.codegen-units=16'
```

**12 passed, 0 failed, 0 ignored**; the test suite included the existing native HMAC and storage key tests as well as simulated publication ordering, retry and tampering. This does not demonstrate a real S3 or iotaDB network request. The execution host later restarted, so the binary and raw build log are no longer retained. The results are an observed local test run at the named commit, not a signed Caretaker receipt.

The exact PR source was fetched and checked out successfully via the configured Git CA. Its Cargo package version was 0.3.0, not the separate 0.4.0 release reconciliation branch. The existing Rust CDP harness dependency cache contained tokio-tungstenite 0.24.0; the linked harness build progressed past it, then the host killed rustc during tokio code generation. No new browser journey result or native ACT/HTMLCS timing was obtained. Do not substitute a release binary from another branch or compare cold-process timings with the reference in-page timings.

### Live reference and ACT coverage follow-up

The linked Rust `a11y-live` harness was built using the existing pinned
`bench/Cargo.lock`. Chromium for Testing 159.0.8154.112 initially produced
six passes, two false dialog-activation failures and two unmeasured dependent
checks. Correct Enter character dispatch and a bounded state wait yielded
10/10 on two executions at both viewports. A deliberately absent Webfold
binary produced ten `engine_spawn_failed` unmeasured rows while the Chromium
lane still passed. See `local-journey-verification-20261231.json` for both
runs, exact artifact hashes and the limitations. The native Webfold engine was
not executed; these numbers are not performance H2H or WCAG certification.

The Rust ACT inventory now emits null agreement when no decision exists and
explicit approved-rule and unmapped-case counts. The pinned W3C manifest has
558 approved cases over 37 approved rule IDs; 496 cases over 31 candidate
mapped rules are selected (160 expected failures, 167 inapplicable, 169
passes). The six unmapped rules and 62 examples are kept visible, rather than
silently mapping presence checks to descriptive/semantic tests. See
`local-act-inventory-20261231.json`. All 496 selected cases are unmeasured;
11/11 storage-disabled tests passed with the new coverage regression.

Native engine build was attempted from the exact PR base and locked
dependencies, including the pinned iotaDB checkout. The execution host
terminated rustc during dependency compilation (SIGKILL); no native
`webfold-seo` or `axe_dump` result was produced. Explorer's pinned Rust
hospitality WASM build likewise reached Apeiron but was killed during
compilation; the reduced-optimization diagnostic retry was also killed. The
10 accessibility-projection / MCP fixture tests passed on verified website
PR #101 source. Full Worker tests and live native storage remain gated.

The locked iotaDB gateway at `c6813d716f24557fb320775e2380622d335ab74d`,
`src/s3.rs`, already implements atomic `If-None-Match: *` create and durable
ACKs. The Rust publisher now uses that contract rather than a read-then-write
race. A 412 is accepted only with byte-identical readback. **14/14 full
storage-enabled Rust tests passed**, including the actual loopback HTTP
conditional create/identical retry/conflicting retry regression and the ACT
coverage regression. See `local-storage-verification-20261231.json` for the
exact test binary, source and lock digests. Production IotaDB and R2 have not
been written or tested; the HTTP test uses a local fixture server.
