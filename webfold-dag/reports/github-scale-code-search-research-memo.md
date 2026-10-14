# GitHub-scale code search: corpus options, comparators, and measurement contract

Status: research memo; not a benchmark result. Captures the source surface, a comparator reading, and the rules a paired Webfold code-search comparison must obey before any number is reported. Reviewed for the new Operately task `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`.

## 1. Source surface observed this session

| Source | Reachable | Notes (evidence) |
|---|---|---|
| Software Heritage — swh-graph | yes (web + raw GitHub) | repo `SoftwareHeritage/swh-graph` at `master` (pushed 2026-10-09, language Rust, GPL-3.0; size 9.1 MB; example dataset at `swh/graph/example_dataset/{compressed,edges,orc,parquet}` plus the `_sensitive` variant with person tables). `tools/subgrapher/src/main.rs` (subgraph tool) and `rust/src/lib.rs` (swh-graph library, plus `compress`, `views`, `mph`, `person`) both readable. `https://raw.githubusercontent.com/SoftwareHeritage/swh-graph/master/pyproject.toml` is the published Python entry point; it links to the upstream `gitlab.softwareheritage.org/swh/devel/swh-graph` repository and `https://docs.softwareheritage.org/devel/swh-graph/`. |
| Software Heritage — archive | partial | The archive root page renders and the developer overview HTML is reachable. Several specific public endpoints (`/api/1/origin`, `/api/1/known`, `/api/1/save/...`) responded 401/404/timeout in this session, so a cold run may need an authenticated client or the documented GraphQL surface. Vault and per-directory fetch URLs are not directly callable from this environment. |
| GH Archive | yes | `https://data.gharchive.org/2024-01-15-0.json.gz` and `…-15.json.gz` returned HTTP 200 with sizes 73,709,206 and 135,661,600 bytes respectively (3.3 s and 6.3 s, single attempt). The index page at `https://www.gharchive.org/` enumerates the schema, the BigQuery mirror, and the Snowflake marketplace listing. Schema: `developer.github.com/v3/activity/events` and `docs.github.com/en/webhooks-and-events/events/github-event-types`. |
| `archive.softwareheritage.org` public counters | not directly captured | The home page response did not contain a numeric counter in the HTML that was scraped; do not quote an "X projects preserved" headline. |

**Do not** extrapolate from these source sizes or from the swh-graph example dataset alone to a number for Webfold vs Firecrawl vs Exa. The next gate is a rights-checked, versioned, frozen subset of the corpus, not a download.

## 2. Why the comparison has to be paired

- A GitHub-scale code search needs three things at once: rights, scale, and a query set whose relevance can be judged without using a system output. The swh-graph example dataset and a one-day GH Archive slice are too small to anchor a quality claim; full WARC scale is unreachable from this host.
- The four published columns for the h2h (nDCG@10, recall@50, p50/p95 latency, verifiable-answer rate) only make sense on a paired comparison: same frozen snapshot, same judged query set, same hardware, same procedure. Anything else is a quality and a speed claim, not a benchmark.
- The retrieval surface differs by system. Webfold's code-search path runs on the SangDB posting/vector faces and the webfold-dag planner; Firecrawl's code-targeting is a thin wrapper over its crawl/extract path; Exa exposes a hosted neural search with a per-query latency budget. They do not index the same files, so the comparison must hold the corpus fixed on disk and the queries fixed in versioned JSON, with every output (top-K, score, latency) recorded raw.

## 3. Comparator reading

- `firecrawl` (code-targeted path). `firecrawl.dev` is a hosted extract/scrape service. Its code path is `crawl → extract → llm/structured`; there is no published BM25 or vector index in the public product spec. Therefore "code search" on Firecrawl is really a retrieval-augmented extraction call. A paired comparison is only fair if every Firecrawl run is a real hosted query, not a curl-shaped simulation, and the same documents are reachable by the other systems.
- `exa.ai` (code path). Exa's own `building-web-scale-vector-db` post is the canonical reference for the algorithm (Matryoshka + binary quant + clustered subvector lookup + metadata filter + uncompressed rerank). Ptyktos has already cited it. We do not get the runtime; we get the API. The "vs Exa" claim must therefore be an API query on the same `q, top_k, filter` shape we use for the other systems, and the only fair latency is end-to-end, not the model forward pass.
- Webfold (this workspace). The current state is documented in `webfold-dag/docs/diagrams-engine.md` (proposal) and `webfold-dag/blog/02-the-vector-face.md` (status, design survey, no quality claim). A "Webfold" number requires a runnable path. Until that path is wired, the right move is to publish the comparator readings and the corpus plan, not a Webfold number.

## 4. Required sequence (DoD for the h2h)

1. **Freeze the corpus.** Either a pinned GitHub repo subset (full HEAD, all branches, all files) with declared license/SPDX per directory and SHA-256 of the working tree; or a versioned `swh-graph` example dataset; or a dated `data.gharchive.org` window with the matching `events-X.json.gz`. Either way: source URL, retrieval time, license basis, bytes, records, and SHA-256 of the index file. DoD: snapshot + manifest + inclusion rule.
2. **Build a judged query set.** 50–200 queries, each tied to a named file/function/commit. Labels must be authored or hand-judged, not from any system output. Freezing includes the rubric, assessor identity, and adjudication notes.
3. **Wire or identify a runnable Webfold path.** Without it, no Webfold number is allowed. The same machine and procedure must serve all three systems.
4. **Run all three on the same snapshot, queries, machine, and procedure.** Record per-query top-K, raw scores, p50/p95 with N repeats, and verifiable-answer rate (offline-computable vs. non-verifiable). Store raw JSON per system.
5. **Adversarial review.** One reviewer runs the comparison again with one column changed (e.g., a different `top_k`); a separate reviewer reads the report and the raw JSONs. Both pass before the task is closed.
6. **Report with three columns and a baseline.** No competitor performance, scale, or cost claim without the measured number. The Exa blog and Firecrawl docs do not transfer; cite them as design, never as a like-for-like number.

## 5. Out of scope for this task

- Editing any Ptyktos tree other than the blog/reports/planning paths inside `webfold-dag/`.
- Adopting tantivy, quickwit, qdrant, lancedb, or any other external code-search engine. The decision is settled in `p5-the-benchmark-that-it-GGtFXHltIOp0ovhjIdAEoI` and not relitigated here.
- Bulk downloading WARC, WAT, the full GH Archive year, or the full Software Heritage graph. Each is a separate capacity decision, not part of this comparison.
- Pushing any branch or merging a PR. The Operately task record is the system of record; commits and PR URLs appear in the completion report only with the owner sign-off.

## 6. Evidence pointers

- swh-graph repo metadata (`https://api.github.com/repos/SoftwareHeritage/swh-graph`) — license GPL-3.0, default branch `master`, 9.1 MB, last push 2026-10-09T16:14:12Z, language Rust.
- `pyproject.toml` (`https://raw.githubusercontent.com/SoftwareHeritage/swh-graph/master/pyproject.toml`) — Python entry point, license classifier, source URL points to the upstream `gitlab.softwareheritage.org/swh/devel/swh-graph` repo.
- swh-graph CLI / library files (`https://raw.githubusercontent.com/SoftwareHeritage/swh-graph/master/rust/src/lib.rs`, `…/tools/subgrapher/src/main.rs`) — Rust library exposes the graph + properties + views; `subgrapher` is the published CLI for origin-listing and protocol fallback.
- GH Archive sample (HTTP 200, 73,709,206 bytes; HTTP 200, 135,661,600 bytes) at `https://data.gharchive.org/2024-01-15-0.json.gz` and `…-15.json.gz`. Schema reference: `https://docs.github.com/en/webhooks-and-events/events/github-event-types`.
- Ptyktos-side priors: `webfold-dag/docs/diagrams-engine.md` (lines 3–9, 97–99, 246–247) — engine labelled a proposal, K=4 executor and planner not implemented; `webfold-dag/blog/02-the-vector-face.md` (lines 3, 17–28) — distinguishes the SangDB implementation from the unbuilt webfold-dag path.
