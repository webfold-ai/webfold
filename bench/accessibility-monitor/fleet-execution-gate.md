# Native accessibility release execution gate

Status: awaiting an enrolled runner; this document is a runnable gate, **not a queued job or a deployment receipt**. Use the existing Caretaker/Roadrunner pipeline and the approved operator's queue binding. Never add credentials to this repository. The existing domain readiness/publish activity is preferred for enrolled domains. Use the provided systemd timer only when that activity is not scheduled for the same host.

## Build and compare

Use a clean checkout of the reviewed source (the measured source attempt was `fff4cb2aec4412f6a469d74c0b6c97eb060dd5cd`). The latest PR may have evidence-only commits; record the actual checked-out revision and verify the approved code diff. Do not substitute another release binary. Allocate a runner with sufficient memory and scratch storage; the constrained local host killed rustc even with one job and 32 codegen units for zerocopy. All implementation and driver commands below use Rust executables; Chromium and HTML_CodeSniffer are independent references, not production dependencies.

```sh
set -eu
umask 077
export CARGO_BUILD_JOBS=2
export CARGO_INCREMENTAL=0
export CARGO_PROFILE_DEV_DEBUG=0
revision="$(git rev-parse HEAD)"
receipts="$(mktemp -d)"
printf '%s\n' "$revision" > "$receipts/source-revision.txt"
cargo build --locked -p webfold --bin webfold
cargo build --locked -p webfold-seo --bin webfold-seo --example axe_dump
cargo test --locked --manifest-path tools/webfold-a11y/Cargo.toml
cargo build --locked --manifest-path tools/webfold-a11y/Cargo.toml
cargo build --locked --manifest-path bench/tests/harness/a11y-live/Cargo.toml
runner="$PWD/tools/webfold-a11y/target/debug/webfold-a11y"
seo="$PWD/target/debug/webfold-seo"
browser="$PWD/target/debug/webfold"
axe="$PWD/target/debug/examples/axe_dump"
journey="$PWD/bench/target/debug/a11y-live"
sha256sum "$runner" "$seo" "$browser" "$axe" "$journey" > "$receipts/binary-sha256.txt"
# Obtain the official ACT manifest via the approved public benchmark download path.
# Fail closed on drift: this is the exact manifest used for the inventory.
curl --fail --silent --show-error --location --max-time 60 \
  https://www.w3.org/WAI/content-assets/wcag-act-rules/testcases.json \
  -o "$receipts/act-manifest.json"
pin=1f9310fad58e424486d87e8a256d0405291c6d2757682c9ca800cbe6851b325e
printf '%s  %s\n' "$pin" "$receipts/act-manifest.json" | sha256sum -c -
"$runner" act --manifest "$receipts/act-manifest.json" --sha256 "$pin" \
  --limit 24 --binary "$seo" --output "$receipts/act-smoke.json"
"$runner" act --manifest "$receipts/act-manifest.json" --sha256 "$pin" \
  --limit 500 --binary "$seo" --output "$receipts/act-native.json"
WEBFOLD_BIN="$browser" "$journey" --journey-json "$receipts/journey-native.json"
"$runner" htmlcs --reference bench/accessibility-monitor/htmlcs-reference-expanded-20261231.json \
  --binary "$axe" --output "$receipts/htmlcs-native.json"
```

Use the actual workspace target directory if the release build sets CARGO_TARGET_DIR (resolve each binary before execution). The ACT runner must report 496 selected approved mapped cases, case-by-case decisions, discrepancies, timeouts, and six unmapped rules. Neither availability nor a numeric score proves WCAG conformance. The browser lane must execute all ten observations at both viewports, including Escape dismissal and focus restoration. The HTMLCS lane must execute all seven pinned technique fixtures and report both engines against expected outcomes. Do not compare native process wall-clock times to HTMLCS in-page timings as a speedup. Run equivalent process-level timings separately on the same machine. Any unmeasured/partial result is retained and investigated, not silently promoted.

## First scoped scheduled execution

After review and passing the build gates, the approved release operator installs the native SEO and storage-enabled Rust monitor from the same reviewed release. Use the existing authenticated storage adapters and the enrolled fleet public-target egress policy including DNS and subresources. The first domain is the project's own public website only; do not enroll a corpus automatically. Under the existing durable activity lease, collect to the private attempt directory, then verify the current lease and publish using the same attempt/run ID. Use the host/day deduplication key. Record the release commit, runner ID, lease/run ID, UTC start and end, per-profile duration, raw artifact byte counts/digests, immutable storage acknowledgements, final projection readback and HTTP state. No production measurement is acceptable from a synthetic report or older binary. Do not log credentials, raw customer documents, or private object URLs.

If and only if there is no durable schedule for the selected host, the existing `tools/webfold/a11y-monitor@.service` and `tools/webfold/a11y-monitor@.timer` templates support a single enrolled host on an existing authorized Linux runner. The timer runs daily at 02:15 UTC, with a 15-minute randomized delay. The release operator validates and installs the existing units, runs the service manually once, verifies both actual storage readbacks and the public projection, then enables the timer and records its next firing and active state. Do not enable both scheduling paths. Retry an immutable attempt through the existing `--publish --retry-run` command, not by overwriting receipts. Apply fleet budget and retention before expanding the cohort.

## Acceptance

- [ ] Exact source and executable fingerprints, native ACT case results and HTMLCS H2H output.
- [ ] Native CDP journey observations with failures distinguished from unmeasured.
- [ ] First real monitor receipt with desktop/mobile outcomes and actual storage readbacks.
- [ ] Public API returns the matching receipt, not a generated score or fixture.
- [ ] Enrolled schedule reports active and next run, then a subsequent genuine scheduled receipt is correlated to it.
- [ ] No duplicate active schedule or release claim based on an unexecuted job.

The earlier diagnostic and the exact-revision build failure are recorded in `native-execution-followup-20261231.json`. The browser diagnostic used an older binary and is not the current PR benchmark.


## Joined browser and audit producer gate (2027-01-01)
The integration head also includes native CDP one-shot #336. Require `webfoldExecution.engine=native`, `rendered=true`, live network and a 2xx main document before counting a native accessibility report. The producer now requests accessibility, SEO and agentic-browsing in each *existing* mobile/desktop audit, not an additional crawl for each category. The public accessibility schema remains unchanged. A complete, qualified pair generates a **private** content-addressed ranking candidate in the existing scoped R2/Iota storage. All category refs with positive weight must be present and scored. Treat agentic-browsing as its own measured category, not as a verified equivalent of any previous retrievability ranking methodology. Promotion into the live immutable leaderboard snapshot requires verifying the exact existing rank profile and publishing with the current snapshot writer, including pointer CAS/read-back. Do not mix incompatible profiles or rank these candidates locally. Do not automatically enroll new hosts before the existing fleet gate passes.

After durable publication the monitor prints `rank_candidate_sha256` (or null), recoverable on identical replay. The fleet collects only changed completed references. `webfold-a11y rank-export --host HOST --sha256 DIGEST` cross-checks the exact candidate and original accessibility receipt in both R2 and Iota, reprojects both retained raw LHRs, and emits one Corpusforge NDJSON audit row. The new profile includes the entire native binary SHA-256; the field named retrievability in the pre-existing snapshot schema is explicitly the agentic-browsing score. Average both devices in basis points, round to nearest integer percent, then apply Corpusforge's existing equal three-score ranking. No cross-binary comparisons, no data from previous profiles and no ranking based on inventory membership. Use the Corpusforge audit-delta overlay; the current public rank profile is different and must be explicitly migrated, not silently mixed. The producer and snapshot writer must pass the existing operator gate before enabling live publication.
