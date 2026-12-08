# PR 6 merge readiness

Intent: reconcile the pushed PR with main and the original workspace, then commit and push a verifiable source cut. A merge conflict, failed gate, lost pending edit, or stale evidence falsifies completion.

Contract: preserve a byte-pinned backup of all 81 original dirty/untracked paths at `/tmp/webfold-pr6-wip-20261003`; retain newer upstream edits when a local file exactly matches an earlier PR commit. Apply novel edits with a three-way ancestor. Do not widen security policy or performance claims merely to pass a gate. Browser/network effects retain their independent tests.

Single writer: this chat. Every task below owns at most three files and runs sequentially. Integration commits combine already-reviewed ancestry, not parallel file ownership.

```text
SCOPE: reconcile main, preserve pending work, repair verification and commit/push the final PR; per-task ownership below.
REGISTER: parser / security / crawl / verification / CLI; no new performance or whole-engine proof claim.
REFERENCE: /home/socol/.codex/worktrees/pr6-merge-review/webfold/ARCHITECTURE.md; MAINTAINERS.md; tools/webfold/check.sh.
GATE: timeout 2100 ./tools/webfold/check.sh; timeout 2100 ./tools/webfold/controls.sh; cwd repository root. Baseline RED: existing bundle destination differs; merge-tree exits 1 on src/warc/mod.rs.
GRADE: tested baseline failures; final receipts must record executed commands, exit codes and source hashes.
```

| Task | Owned files | Gate | Negative control |
|---|---|---|---|
| M1 | src/warc/mod.rs, Cargo.toml | cargo test --locked --lib warc | restore incorrect numeric-header output and require round-trip assertion failure |
| V1 | tools/webfold/review_bundle.py, tools/webfold/controls.sh, benchmarks/review/live-pages/README.md | review_bundle.py --self-test; both harness entry points | corrupted archive and changed destination must refuse |
| P1 | proof/regen.sh, proof/lakefile.lean, proof/lake-manifest.json | proof/regen.sh --check; proof/audit.py | proof/controls.py |
| W1 | benchmarks/competitive/FAILURE-LEDGER.json, benchmarks/competitive/capabilities/probe.py, benchmarks/competitive/capabilities/summary.json | relevant focused gate; full check.sh | existing subsystem controls; evidence integrity controls for receipts |
| W2 | benchmarks/competitive/contract_checks/run_workflow_contracts.py, benchmarks/competitive/crawl4ai/scripts/run_content_adapter.py, benchmarks/competitive/crawl4ai/scripts/run_crawl4ai_job.py | relevant focused gate; full check.sh | existing subsystem controls; evidence integrity controls for receipts |
| W3 | benchmarks/competitive/firecrawl_maxun/raw/maxun-t3.json, benchmarks/competitive/firecrawl_maxun/raw/webfold-t3-headless.txt, benchmarks/competitive/firecrawl_maxun/raw/webfold-t3-workflow.json | relevant focused gate; full check.sh | existing subsystem controls; evidence integrity controls for receipts |
| W4 | benchmarks/competitive/firecrawl_maxun/summary.json, benchmarks/competitive/openserp/raw/openserp-oracle.jsonl, benchmarks/competitive/openserp/raw/webfold-serp-normalized.jsonl | relevant focused gate; full check.sh | existing subsystem controls; evidence integrity controls for receipts |
| W5 | benchmarks/competitive/openserp/scripts/bench-openserp/main.go, benchmarks/competitive/openserp/scripts/run_webfold_probe.py, benchmarks/competitive/robustness/load/webfold_cdp.js | relevant focused gate; full check.sh | existing subsystem controls; evidence integrity controls for receipts |
| W6 | benchmarks/competitive/steel/scripts/run_t3.mjs, benchmarks/review/repairs/merge-main-20261001/provenance.json, bench/docs/VERIFIED-RECOVERY-ENGINE.md | relevant focused gate; full check.sh | existing subsystem controls; evidence integrity controls for receipts |
| W7 | bench/docs/cli-examples.md, bench/docs/runtime-capability-manifest.json, integrations/Cargo.toml | relevant focused gate; full check.sh | existing subsystem controls; evidence integrity controls for receipts |
| W8 | integrations/src/fetch_tor.rs, integrations/src/lib.rs, proof/SCAN-PROOF-STATUS.md | relevant focused gate; full check.sh | existing subsystem controls; evidence integrity controls for receipts |
| W9 | proof/ScanMath.lean, proof/ScanProofs.lean, src/fetch.rs | relevant focused gate; full check.sh | existing subsystem controls; evidence integrity controls for receipts |
| W10 | src/html_extract.rs, src/html_extract/extraction_state.rs, src/sandbox/mod.rs | relevant focused gate; full check.sh | existing subsystem controls; evidence integrity controls for receipts |
| W11 | src/scan/mod.rs, bench/tests/cli_ergonomics.rs, bench/tests/extraction_review.rs | relevant focused gate; full check.sh | existing subsystem controls; evidence integrity controls for receipts |
| W12 | bench/tests/fetch_transport_review.rs, tools/corpus_review/Cargo.lock, tools/webfold/check.sh | relevant focused gate; full check.sh | existing subsystem controls; evidence integrity controls for receipts |
| W13 | tools/webfold/repaired_controls.py | relevant focused gate; full check.sh | existing subsystem controls; evidence integrity controls for receipts |

Final acceptance: full check.sh and controls.sh, applicable supply-chain checks, clean diff, PR mergeability and hosted check status. GitHub billing is an external blocker if jobs do not start.

Reconciliation dispositions are retained with the original byte hashes in the backup; final receipt records carried and superseded paths.

## Perimeter repairs

Each S task owns the original source and one new child file, with unchanged call/test names. S1 engine tests; S2 lift tests and separator comments; S3 Wasm tests; S4 MCP binary tests; S5 MCP SEO serialization; S6 brand module; S7 tells module; S8 metrics module. Gate: workspace tests and strict all-feature Clippy. Existing subsystem mutation controls remain required; no new exemption.

## Final serial ownership

Each task runs sequentially and owns at most three paths. Both complete harnesses are required. Real depth refusal and all current mutation targets have focused negative controls. Historical benchmark files are retained without fresh live claims.

1. fix(build): pin transport and isolate the unused root Tor feature: `Cargo.toml`, `Cargo.lock`, `src/fetch_tor.rs`
2. refactor(integrations): retain Tor in its separate opt-in package: `integrations/Cargo.toml`, `integrations/src/lib.rs`, `integrations/src/fetch_tor.rs`
3. fix(policy): validate audit config and retain genuine licence blockers: `.cargo/audit.toml`, `deny.toml`, `.github/workflows/supply-chain.yml`
4. fix(build): refresh worktree revision facts and use the authenticated Git CLI: `build.rs`, `.cargo/config.toml`, `src/fetch.rs`
5. refactor(engine): preserve tests in a bounded child module: `src/engine.rs`, `src/engine/tests.rs`
6. refactor(lift): preserve tests in a bounded child module: `src/lift.rs`, `src/lift/tests.rs`
7. refactor(wasm): preserve tests in a bounded child module: `src/wasm.rs`, `src/wasm/tests.rs`
8. refactor(mcp): split SEO serialization without changing dispatch: `src/mcp.rs`, `src/mcp/seo_output.rs`
9. refactor(cli): move MCP binary tests under the existing module: `src/bin/webfold_mcp.rs`, `src/bin/webfold_mcp/tests.rs`
10. refactor(brand): reduce source directory fanout: `src/brand.rs`, `src/brand/mod.rs`
11. refactor(tells): reduce source directory fanout: `src/tells.rs`, `src/tells/mod.rs`
12. refactor(metrics): reduce source directory fanout: `src/metrics.rs`, `src/metrics/mod.rs`
13. refactor(sandbox): reduce source directory fanout: `src/sandbox.rs`, `src/sandbox/mod.rs`
14. refactor(scan): reduce source directory fanout: `src/scan.rs`, `src/scan/mod.rs`
15. fix(parser): refuse partial document output on nesting overflow: `src/html_extract.rs`, `src/html_extract/extraction_state.rs`, `bench/tests/real_world_stress.rs`
16. fix(features): gate native engine tests and restore canonical formatting: `src/syscall.rs`, `src/lib.rs`, `examples/surt_debug.rs`
17. style(cli): format current CLI and news crawl paths: `src/main.rs`, `src/news_crawl.rs`
18. fix(tests): authorize TLS fixtures without weakening the shipped CLI: `bench/tests/cli_acquisition_review.rs`, `bench/tests/native_response_review.rs`, `tools/webfold/acquisition_controls.py`
19. test(cli): verify HTML and PDF examples and retain capability boundaries: `bench/tests/cli_ergonomics.rs`, `bench/docs/cli-examples.md`, `bench/docs/runtime-capability-manifest.json`
20. fix(proof): restore portable pinned regeneration and scanner model: `proof/regen.sh`, `proof/lakefile.lean`, `proof/ScanMath.lean`
21. fix(proof): bound scanner inverses and state the audited scope: `proof/ScanProofs.lean`, `proof/SCAN-PROOF-STATUS.md`, `proof/README.md`
22. chore(proof): remove unrelated constant-zero HMAC model and proof: `proof/CaretakersHMAC.lean`, `proof/CaretakerProofs.lean`
23. fix(review): lock the comparator adapter to the current dependency graph: `tools/corpus_review/Cargo.toml`, `tools/corpus_review/Cargo.lock`, `tools/corpus_review/capture.py`
24. fix(review): verify replay commands across checkout locations: `tools/corpus_review/replay_repairs.py`, `benchmarks/review/verification-scripts/88cf2cc4651ce9a7567e17a5f9daea040a6d17d6d88429c53eb6b89cdce29a63.py`
25. fix(gates): bind aggregate verification to the fresh source cut: `tools/webfold/check.sh`, `tools/webfold/controls.sh`
26. fix(controls): copy the real build script into disposable test workspaces: `tools/webfold/parser_controls.py`, `tools/webfold/runtime_parser_controls.py`, `tools/webfold/cli_controls.py`
27. test(controls): falsify depth refusal and carried CLI conversion repairs: `tools/webfold/bench_controls.py`, `tools/webfold/repaired_controls.py`, `tools/webfold/fetch_transport_controls.py`
28. fix(ci): lint all features and preserve the tracked scanner model: `.github/workflows/ci.yml`
29. fix(evidence): preserve newer replay notes alongside the frozen README: `benchmarks/review/live-pages/README.md`, `benchmarks/review/live-pages/REPLAY.md`
30. chore(bench): preserve pending scripts and historical probe records 1: `benchmarks/competitive/FAILURE-LEDGER.json`, `benchmarks/competitive/capabilities/probe.py`, `benchmarks/competitive/capabilities/summary.json`
31. chore(bench): preserve pending scripts and historical probe records 2: `benchmarks/competitive/contract_checks/run_workflow_contracts.py`, `benchmarks/competitive/crawl4ai/scripts/run_content_adapter.py`, `benchmarks/competitive/crawl4ai/scripts/run_crawl4ai_job.py`
32. chore(bench): preserve pending scripts and historical probe records 3: `benchmarks/competitive/firecrawl_maxun/raw/maxun-t3.json`, `benchmarks/competitive/firecrawl_maxun/raw/webfold-t3-headless.txt`, `benchmarks/competitive/firecrawl_maxun/raw/webfold-t3-workflow.json`
33. chore(bench): preserve pending scripts and historical probe records 4: `benchmarks/competitive/firecrawl_maxun/summary.json`, `benchmarks/competitive/openserp/raw/openserp-oracle.jsonl`, `benchmarks/competitive/openserp/raw/webfold-serp-normalized.jsonl`
34. chore(bench): preserve pending scripts and historical probe records 5: `benchmarks/competitive/openserp/scripts/bench-openserp/main.go`, `benchmarks/competitive/openserp/scripts/run_webfold_probe.py`, `benchmarks/competitive/robustness/load/webfold_cdp.js`
35. chore(bench): preserve pending scripts and historical probe records 6: `benchmarks/competitive/steel/scripts/run_t3.mjs`
36. docs(review): refresh source identities without blanket finding closure: `bench/docs/REPAIR-LEDGER.json`, `bench/docs/REPAIR-LEDGER.md`, `bench/docs/VERIFIED-RECOVERY-ENGINE.md`
37. test(evidence): retain the immutable merge-review source and replay bundle: `benchmarks/review-bundle-pr6-merge-ready/index.json`, `benchmarks/review-bundle-pr6-merge-ready/manifest.json`, `benchmarks/review-bundle-pr6-merge-ready/part-0001.zip`
38. docs(evidence): preserve the pending historical provenance, which is unchecked: `benchmarks/review/repairs/merge-main-20261001/README.md`, `benchmarks/review/repairs/merge-main-20261001/provenance.json`
39. docs(review): record bounded verification and workspace reconciliation: `benchmarks/review/repairs/pr6-merge-ready/provenance.json`, `benchmarks/review/repairs/pr6-merge-ready/PLAN.md`
40. docs(proof): state the fresh-build dependency boundary: `proof/controls.py`
41. fix(controls): require named runtime failures in sink and search mutants: `tools/webfold/w1_sink_controls.sh`, `tools/webfold/dev_search_bench_mutants.sh`
42. docs(review): retain executed aggregate verification receipts: `benchmarks/review/repairs/pr6-merge-ready/verification.json`, `benchmarks/review/repairs/pr6-merge-ready/check.log`, `benchmarks/review/repairs/pr6-merge-ready/controls.log`
43. docs(review): retain dependency audit and default lint results: `benchmarks/review/repairs/pr6-merge-ready/audit.log`, `benchmarks/review/repairs/pr6-merge-ready/deny.log`, `benchmarks/review/repairs/pr6-merge-ready/clippy.log`
44. docs(review): record the merge handoff and preservation of pending work: `benchmarks/review/repairs/pr6-merge-ready/README.md`, `benchmarks/review/repairs/pr6-merge-ready/workspace-reconciliation.json`

External blockers: Actions billing/spending limit; cargo-deny rejects the pinned GPL Apeiron source and the unlicensed transcode source. No policy allowance or licence grant is invented. The optional integrations build could not be verified offline because its private ai-gateway dependency is not cached. It is excluded from root capabilities and acceptance.

Source cut: 125 members, SHA-256 `8e61e02481e62b350b62d619b008eed96a86f6b767ddd3d92aaa84566fed4748`. The saved-page replay explicitly refuses over-depth static case 45; no claim of unchanged complete-output parity is made. The original 58 cohort is retained separately.

The existing correctness, security, resource-bound, independent-evaluation and formal backlog remains separately recorded in bench/docs/REPAIR-LEDGER.json. A green aggregate gate is a finite regression result, not blanket closure of those findings or release acceptance.

45. test(review): preserve detailed negative control receipts: `benchmarks/review/repairs/pr6-merge-ready/controls-details.zip`

Final executed evidence: check.sh exit 0 and controls.sh exit 0, with exact source restoration; see verification.json and retained logs. Dependency licences and hosted CI remain unresolved prerequisites.
