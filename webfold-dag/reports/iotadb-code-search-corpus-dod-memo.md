# iotaDB code-search: corpus freeze, query set, and the h2h DoD contract

Status: planning memo; not a benchmark. Follows Operately task `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4` and the prior research + design memos. This memo is the DoD for the four steps in the task description: freeze the corpus, freeze the judged query set, run the four columns on the paired systems, and write the adversarial review.

## 0. The contract, restated from the task

The task description's DoD is a **paired** comparison on the same frozen snapshot, the same judged query set, the same machine, and the same procedure. The four columns are:

1. `nDCG@10` (target ≥ 1.0× of Exa, or state the deficit).
2. `recall@50` (target ≥ 1.0× of Exa).
3. `p50 / p95` latency single-node, warm `.seed` (target ≤ Exa p50).
4. `verifiable-answer rate` (Webfold 100% offline-verifiable; Exa 0% by construction).

This memo's job is to specify what "frozen snapshot" and "judged query set" mean for the swh-shape code-search substrate, and to specify the report shape. The implementation work is in the next three commits; the report goes into `webfold-dag/reports/iotadb-code-search-h2h-report.md`.

## 1. Reuse decisions, restated

The task description settles the substrate choices; they are repeated here so the DoD is self-contained.

- **Storage:** the existing iotaDB substrate. No new store.
- **WARC, CDX, SURT:** the Webfold capture format, content-addressed. Every record on the swh-shape substrate carries an `archive_ref` (path, record id, byte offset) that points back to the WARC/CDX/SURT index.
- **Reuse vs adopt:** no tantivy, quickwit, qdrant, lancedb, or any other external code-search engine. The substrate's `PostingIndex` (token + prefix) and `LshIndex` / `QuantIndex` (vector) are the engines. The substrate's `OntologyStore` is the row/column/edge index. The code-search path is a composition of those.
- **Orchestration:** the existing `intent` / `caretaker` pipeline. No new orchestrator. The h2h harness is a single binary that drives Webfold, Firecrawl, and Exa on the same machine.
- **Re-derivation:** nothing from swh-graph is re-derived. The swh-shape is the target data model; the swh-graph archive is one of the three candidate corpora; the swh-graph on-disk format is read directly (no swh-graph Rust or Python code).

## 2. The candidate corpus

Three corpora are reachable from the design memos. The task description says "freeze a rights-verifiable code-search corpus (commit set with declared license/SPDX and SHA-256s)"; the candidate set is therefore a one-or-more pick from this list, with rights at the top of the freeze criteria.

| Corpus | Rights | Bytes (measured) | Reachable as a snapshot? | Notes |
|---|---|---|---|---|
| **Pinned GitHub repository subset** (full HEAD, all branches) | declared per directory / per file (SPDX, COPYRIGHT) | TBD per repo | yes, via `git clone --bare <url> <repo>.bare` and a pinned ref | SPDX headers + the Webfold capture; the cleanest rights story |
| **Pinned `swh-graph` example dataset** (the bundled `swh/graph/example_dataset/{compressed, parquet}` files) | GPL-3.0 (swh-graph license) | the bundled example is ~1 MB; a larger public SWH dump is much larger and the rights are complicated | yes, via raw GitHub | the right corpus for a row/edge-face micro-benchmark, not the right corpus for a quality claim against Exa |
| **Dated `data.gharchive.org` window** with the matching `events-X.json.gz` | no rights to the code inside the events; rights belong to the source repositories, not to the event log | 73,709,206 bytes for `2024-01-15-0`; 135,661,600 for `2024-01-15-15` (HTTP 200) | yes | useful for the "what happened" query, not the "find this file" query; not a code-search corpus on its own |

The freeze picks the **pinned GitHub repository subset** for the headline h2h, with the **pinned `swh-graph` example dataset** as the row/edge-face micro-benchmark fixture. The dated `data.gharchive.org` window is an out-of-scope mention in the report, not a query set.

The pinned repo set is five repositories: a small core of Ptyktos crates (the substrate under test) and four public repositories of comparable size, each with a permissive SPDX. The set is fixed in this plan; the actual picks land in the freeze commit. Each pick records:

- `repo_url`, `pinned_ref` (a git tag, not a branch), `commit_sha`, `pinned_at_utc`.
- A `licenses.csv` per repo, derived from a recursive SPDX header scan, with the per-file license string and the path.
- The total bytes of the working tree at the pinned ref, the SHA-256 of a tarball of the working tree, and the SHA-256 of the `licenses.csv` (so the report can name the corpus by hash).
- A README in the freeze commit that names the rights per repo, with one line per file that needs a per-file exception (none expected for a permissive-SPDX set).

The freeze also names a **separate rights record** (`webfold-dag/reports/iotadb-code-search-corpus-rights.md`) that lists:

- The five SPDX license strings and their canonical URLs.
- The publisher / maintainer per repo, the year, and the SPDX-License-Identifier URL.
- The exclusion list: every directory or file in the freeze that is NOT under the declared license (e.g. a `vendor/` subdir), and the SHA-256 of that exclusion list.
- The rights-holder's contact (if known) for the reviewer to confirm.

The rights record is the artefact the legal-review task operates on. Its SHA-256 is what the h2h report cites as the corpus-license-binding.

## 3. The freeze commit

The freeze is a single commit on `docs-fixes-pr45-pr46` in the `webfold-dag` worktree. The commit's contents:

- `webfold-dag/eval/iotadb-code-search-corpus/{repos/<n>/HEAD.tar.gz.sha256, repos/<n>/licenses.csv.sha256, repos/<n>/<commit_sha>.json}` for each pinned repo.
- `webfold-dag/eval/iotadb-code-search-corpus/manifest.json` (the freeze manifest, with `corpus_id`, `pinned_at_utc`, `version`, per-repo fields, and the `rights_record` SHA-256).
- `webfold-dag/reports/iotadb-code-search-corpus-rights.md` (the rights record above).
- A README that names the freeze by hash and points at the manifest.

The manifest's `corpus_id` is `iotadb-code-search-corpus-2026-10-10-v1`. The next freeze bumps the version. The freeze is reproducible: given the same `repo_url`, `pinned_ref`, and `pinned_at_utc`, a second run on the same date produces the same SHA-256s.

## 4. The judged query set

The query set is 50 queries against the frozen snapshot. Each query has:

- `query_id`, `query_text` (natural-language), `query_kind` ∈ {`find-function`, `find-file`, `find-import`, `find-license`, `find-recent-change`, `find-blob`}.
- `target_node_id` (a `NodeId` in the swh-shape substrate), `target_swhid` (the SWHID for that node), and `target_path` (the path inside the repo at the pinned ref).
- `judgment` ∈ {`relevant`, `partial`, `not-relevant`, `unsure`}, with a one-line rationale. The judgment is **not** a system output; it is the assessor's verdict.
- `assessor_id` (an anonymous integer), `assessed_at_utc`, `reviewer_id` (another anonymous integer), `reviewed_at_utc`, `adjudicated_at_utc` (a third integer, or the same as the reviewer if no adjudication was needed).
- `gold_node_ids` (the set of `NodeId`s that are fully relevant), `partial_node_ids` (the set that are partially relevant).

The query set is split into a `train` half (25 queries) and a `heldout` half (25 queries). The `train` half is used for the row-face and edge-face micro-benchmarks; the `heldout` half is the one reported against. Both halves ship in the same freeze commit, but the `heldout` half's `gold_node_ids` is held back from the h2h harness until the run is logged; the harness records the union of its top-K and the held-out `gold_node_ids` to compute nDCG and recall.

The query set is independent of any system's output. The assessor opens the frozen repo, picks a function / file / import / change, writes a one-line natural-language query, and records the gold id. The reviewer re-opens the repo, checks the gold, and either confirms or asks for adjudication. The adjudicator reopens again if there is a conflict. The three-pass review is the adversarial-review shape; the assessor's identity is recorded but the rationale is the evidence.

## 5. The h2h harness and the four columns

The h2h harness is a single binary, `webfold-dag/eval/iotadb-code-search-h2h/src/main.rs`, that:

1. Loads the frozen corpus from the SHA-256 named in the freeze manifest.
2. Loads the judged query set (both halves).
3. Builds the Webfold code-search path: a series of face calls (one per query) over the iotaDB substrate, with the matrix-cache and posting index built once and held warm.
4. Calls Firecrawl's code-targeted endpoint on the same set of (URL, query) pairs. Each call is a real hosted call, not a curl-shaped simulation; the harness records the request id and the response.
5. Calls Exa on the same `(URL, query)` pairs. Each call is a real hosted call. The harness records the request id and the response.
6. Computes the four columns:
   - **nDCG@10** from the union of the system top-K and the gold + partial sets, for each system, and the per-query and aggregate. The aggregate is the mean over the 50 queries.
   - **recall@50** from the same union, mean over 50 queries.
   - **p50 / p95** from N=20 repeated warm calls per query, dropping the first 5 (warm-up), per system. The harness reports per-system, per-query, and the aggregate.
   - **verifiable-answer rate** = `1.0` if the answer is computable from the frozen snapshot alone, `0.0` otherwise. Webfold is `1.0` because it serves from the same `.seed`; Firecrawl and Exa are `0.0` by construction (they fetch on demand).

The harness writes one JSON per system per query, with the top-K, the score, the latency, and a SHA-256 of the JSON. The h2h report cites the per-system aggregate and the per-query detail, and the SHA-256 of the union of the per-query JSONs as the report-binding.

The harness's CI test is a **negative control**: a deliberately wrong scoring function (e.g. `score = 0.0` for all candidates) must turn the quality column red, and the same harness with the right scoring function must turn it green. The test runs as `cargo test -p iotadb-code-search-h2h --test negative_control` and must pass before the h2h report is recorded.

## 6. The h2h report

The report is a single Markdown file, `webfold-dag/reports/iotadb-code-search-h2h-report.md`, with the structure:

1. **TL;DR** (one paragraph): corpus id, query set id, machine, the four columns for each system, and a one-line answer to "is Webfold's code-search path competitive with Firecrawl and Exa on this frozen snapshot?".
2. **Inputs**: corpus, query set, machine, harness revision, raw output hashes.
3. **Quality columns**: nDCG@10 and recall@50 for Webfold, Firecrawl, Exa, on the heldout half, with per-query detail.
4. **Speed columns**: p50 / p95 with N=20 repeats, dropping the first 5, with per-query detail and a statement of "warm `.seed`" in the sense the task description used (the `.seed` is the mmap-opened swh-shape substrate, per the G1 seed-boot micro-benchmark pattern).
5. **Verifiability**: which answers are offline-computable and which require a hosted call.
6. **Limitations**: query set size (50), the 5-repo sample, the rights basis, what was not run (e.g. the dense arm if not wired).
7. **Adversarial review**: a one-page response from a separate reviewer who runs the harness with one column changed (e.g. `top_k=20` instead of `10`), and notes the difference.
8. **Negative control evidence**: the output of the negative-control test, with the SHA-256 of the test binary.
9. **DoD check**: the original task description's bullets, each with "pass / partial / not measured".

The report does not include any speed, scale, or cost claim beyond what the harness measured. It does not include any "vs Exa" or "vs Firecrawl" claim that is not backed by the same frozen snapshot, the same queries, the same machine, and the same procedure. It does not extrapolate.

## 7. Out of scope (carried over from the prior memos)

- No WARC, WAT, full GH Archive year, or full Software Heritage graph download. The freeze is a five-repo subset.
- No tantivy, quickwit, qdrant, lancedb, or any other external code-search engine adoption. The substrate is iotaDB.
- No push without owner sign-off. The freeze, query set, harness, and report are PR-able; the push is the owner's call.
- No Webfold-vs-Firecrawl/Exa competitor performance, scale, or cost claim without the measured number on the frozen snapshot. "No number" is not a result.
- No edit to the legal-review or AU-comparison tasks. The freeze is metadata-only; it is a separate rights record that the legal-review task operates on, not a substitute for it.

## 8. DoD for the h2h task

- A rights-verifiable, frozen, versioned corpus (the five-repo subset, with declared SPDX per file, with a manifest and a rights record).
- A versioned, independently judged 50-query set, with the `train` / `heldout` split, the per-query judgment, and the three-pass review.
- A runnable Webfold code-search path on the swh-shape substrate, with the row-face and edge-face call ladder from the table-schema memo, no swh-graph code vendored.
- A single-binary h2h harness that runs the four systems on the same frozen snapshot, the same queries, the same machine, the same procedure.
- A report at `webfold-dag/reports/iotadb-code-search-h2h-report.md` with the four columns, the negative control, the adversarial review, and the DoD check.
- No fifth system, no sixth face, no new orchestrator, no competitor performance or scale claim without a measured number.

The next three commits are the freeze, the query set, and the harness. The report lands in the commit that follows the harness.

## 9. Evidence pointers

- Task description: Operately `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`.
- Prior memos in this series: `webfold-dag/reports/github-scale-code-search-research-memo.md`, `webfold-dag/reports/iotadb-github-code-search-architecture-memo.md`, `webfold-dag/reports/iotadb-code-search-table-schema-memo.md`, `webfold-dag/reports/iotadb-code-search-ontology-generation-memo.md`.
- Substrate ontology store: `projects/.agent-work/factory/sangdb/src/ontology/store/mod.rs:451-478` (`put_row`), `:566-578` (`put_relationship`), `:687-720` (`load_ontology`), `:906-947` (`build_features`).
- Substrate `Relationships` (Zanzibar-style): `projects/.agent-work/factory/sangdb/src/ontology/relationships.rs:32-280`.
- Substrate `Db` API: `projects/.agent-work/factory/sangdb/src/lib.rs:8198-8250` (`posting_index`, `vector_index`, `search`, `search_prefix`, `nearest`, `k_nearest`).
- swh-graph types and edges: `SoftwareHeritage/swh-graph` at `master`, `rust/src/swhtype.rs:8-50`, `proto/swhgraph.proto:1-200`.
- swh-graph example dataset: `swh/graph/example_dataset/{compressed, parquet}` and `meta/e2e-check.json`.
- GH Archive: `data.gharchive.org/2024-01-15-{0,15}.json.gz` (HTTP 200; 73.7 MB and 135.7 MB respectively).
- Ptyktos engine priors: `webfold-dag/docs/diagrams-engine.md:122-125` (the five face call names), `:150-160` (the trichotomy two-channel cancel), `:246-247` (the unimplemented-planner caveat).
- The h2h task description's reuse decisions (rkyv, zstd, WACZ, no tantivy/quickwit/qdrant, no separate orchestrator, evaluate lance only on a scale limit Exa does not) are recorded verbatim in `p5-the-benchmark-that-it-GGtFXHltIOp0ovhjIdAEoI` and not relitigated here.
