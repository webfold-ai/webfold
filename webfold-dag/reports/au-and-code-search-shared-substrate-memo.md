# iotaDB code-search & AU metadata search: shared substrate, shared DoD discipline

Status: planning memo; not a benchmark. Follows Operately tasks `au-comparison-paired-and-DxWftaijhNJ9OSPoiw7xEv`, `au-comparison-freeze-a-CvEFIW3H66Iaxgn6ffXCN7`, `au-comparison-create-and-DNq0JvKhGh61bbIIgIlVgL`, `au-comparison-run-lexical-DJQurpZC06c3PD0mT8TKxp`, `legal-review-data-sa-cc-4-CIiuQWqSZL0bGSjaCRiQXT`, and `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`. The two task families (AU metadata search, code search) look like different problems on the surface; this memo argues they share the iotaDB substrate and the same DoD discipline, and lists the cross-cutting items that need to be aligned before either can produce a measured number.

## 0. Why this memo

The prior memos in this worktree treat the AU metadata comparison and the GitHub-scale code-search comparison as separate problems with separate tasks. They are, but they are not orthogonal: both are retrieval comparisons that must hold corpus, queries, machine, and procedure fixed; both need a rights record the legal-review task can act on; both need a paired runnable path; and both must avoid competitor performance, scale, or cost claims without a measured number. The substrate, the harness, and the rights record are the parts that should be shared. This memo names the shared surface so neither task is redone under the other.

## 1. The shared surface

The iotaDB substrate (webfold-ai/iotadb) is the same store for both task families. The same five faces (row, column, posting, vector, edge) carry:

- The AU metadata records (`origin` rows for CKAN datasets, `posting` face for title/abstract tokenization, `column` face for license/language/jurisdiction).
- The swh-shape code-search records (`origin` rows for source repositories, `directory` and `content` rows for tree and blob nodes, `edge` face for the SWHID DAG, `posting` face for identifier and license tokenization).

The same `OntologyStore` (per `projects/.agent-work/factory/iotadb/src/ontology/store/mod.rs:451-720`) carries the `ObjectType` / `LinkType` / `ActionType` / `ValueType` catalogue. The AU metadata's v1 catalogue (with `ot:ckan_dataset`, `ot:ckan_resource`, `ot:ckan_organisation`, link types for `dataset → resource`, `dataset → organisation`, etc.) and the swh-shape code-search's v1 catalogue (with `ot:origin`, `ot:snapshot`, `ot:release`, `ot:revision`, `ot:directory`, `ot:content`, eight `lt:*` link types per the ontology-generation memo) are independent in their own spaces, but they live on the same `OntologyStore`, and a single `OntologyStore::load_ontology` call writes them all.

The same `PostingIndex` (per `projects/.agent-work/factory/iotadb/src/lib.rs:8198-8250`) carries the BM25 face for both families. AU queries are "metadata text search"; code-search queries are "identifier / token / license text search"; both go through `Db::search` / `Db::search_prefix` and get the same inverted-index-and-trie structure. The `cone_fraction` (or its iotaDB equivalent on the substrate) decides which posting entries to keep at query time; the same machinery decides the AU metadata's posting list depth and the code-search's per-language identifier posting list depth.

The same `LshIndex` and `QuantIndex` (per `projects/.agent-work/factory/iotadb/src/vector.rs:1529-2161`) carry the vector face. The dense arm is optional for both families; the architecture memo §0 said the vector arm is "not a primary lift" for the AU metadata search, and the table-schema memo §2.5 said the vector arm is "an optional" for the swh-shape content search. Adding the dense arm is the same decision for both.

The same `Lorelake` and `merge_from` sandbox (per `projects/.agent-work/factory/iotadb/src/lib.rs:3623-3690`) carry the ingest path. The DoD contract for the freeze + ingest is the same in both task families: fork the lake, ingest into the fork, run the integrity check, then `merge_from` if the check passes.

## 2. The shared DoD discipline

The DoD for both task families, distilled from the prior memos:

1. **Freeze a rights-verifiable corpus.** A single, named, SHA-256-pinned snapshot. Per-record provenance and license. A separate rights record the legal-review task operates on, with one of two verdicts: admit, or admit-with-conditions. The DoD says reviewer confirms every included record.
2. **Freeze a versioned, independently judged query set.** Per-query judgment with a rubric. Assessor / reviewer / adjudicator three-pass review. The DoD says "no system-derived labels." The query set is split into a `train` and a `heldout` half; the `heldout` gold ids are held back from the harness until the run is logged.
3. **Identify a runnable path on the iotaDB substrate for the system under test.** The Webfold code-search path is the swh-shape substrate; the Webfold AU path is the metadata substrate. Both are compositions of the same five faces; neither requires a sixth face, a new orchestrator, or an external engine.
4. **Run the four columns on the same frozen snapshot, queries, machine, and procedure.** nDCG@10, recall@50, p50/p95 latency, verifiable-answer rate. The columns are task-agnostic; the harness is per-task. The harness records one JSON per system per query, with a SHA-256 binding.
5. **Adversarial review.** A separate reviewer runs the harness with one column changed and notes the difference. The review goes into the report, not into a separate document.
6. **Negative control.** A deliberately wrong scoring function (e.g. `score = 0.0` for all candidates) must turn the quality column red, and the right scoring function must turn it green. The control is per-harness.
7. **No competitor performance, scale, or cost claim without the measured number.** "No number" is not a result. The Exa blog and Firecrawl docs do not transfer; cite them as design, never as a like-for-like number.

The discipline is the same; the corpora, query sets, and harness outputs differ. The shared discipline is what keeps the two task families from drifting.

## 3. The cross-cutting items that need to be aligned

The two task families are at different points on the DoD path. The AU metadata search is in the freeze-and-query-set phase, with a candidate Data.SA slice of 50 records (`~/.cache/au-open-data-search/data-sa-cc-by-50-20261010/`) and 50 unjudged query candidates (a draft, not a judged set). The code search is in the design phase, with the substrate, ontology, and DoD memos but no freeze, query set, or harness yet. The cross-cutting items that need to be aligned before either can produce a measured number are:

- **The legal-review task `legal-review-data-sa-cc-4-CIiuQWqSZL0bGSjaCRiQXT`.** It operates on the rights record, not the corpus, and it operates once per task family. The AU metadata rights record is in `data-sa-cc-by-50-20261010/legal-review-brief.md`; the code-search rights record is in `webfold-dag/reports/iotadb-code-search-corpus-rights.md` (to be produced by the freeze commit per the DoD memo §2). Both need a sign-off before their respective freeze is approved.
- **The query-set authoring rubric.** The AU metadata's `query_id` is `au-sa-NNN`; the code-search's `query_id` is `au-sa-NNN` in the corpus DoD memo §4. The rubric is the same: `query_id`, `query_text`, `query_kind`, `target_*`, `judgment`, `assessor_id`, `reviewer_id`, `gold_*`, `partial_*`, three-pass review. The two task families should share a single rubric document (e.g. `webfold-dag/eval/iotadb-query-rubric.md`) so the assessor / reviewer / adjudicator procedure is identical.
- **The negative-control test.** Both harness binaries run the same negative-control test shape (deliberately wrong scoring → red; right scoring → green). A shared test helper (e.g. `webfold-dag/eval/iotadb-negative-control-test/`) keeps the test from being reinvented per task.
- **The h2h harness skeleton.** The harness's structure (load freeze, load queries, run system, compute columns, write JSON, SHA-256 the union) is the same for both task families. A shared skeleton (e.g. `webfold-dag/eval/iotadb-h2h/`) with a system trait (one implementer per task family) is the right way to share it. The per-system implementations (AU metadata: `WebfoldAu` / `FirecrawlAu` / `ExaAu`; code search: `WebfoldCode` / `FirecrawlCode` / `ExaCode`) are then a small drop-in.
- **The report layout.** Both reports have the same nine-section structure (TL;DR, inputs, quality columns, speed columns, verifiability, limitations, adversarial review, negative control, DoD check). A shared `webfold-dag/eval/iotadb-h2h-report-template.md` keeps the section headings identical.
- **The `cone_fraction` diagnostic.** Both task families need to run the cone-fraction diagnostic on the posting face before the lexical run, per the substrate's `cone_fraction` and the rule "run the cone fraction diagnostic first (REG-3, `modelfold::spectral::cone_fraction`, real at `modelfold/src/spectral.rs:198`). A flat spectrum means the dataset has no learnable structure; say so and stop." The diagnostic is the same for both; running it once per family and recording the result is enough.

## 4. The order of operations

The two task families are not on a single critical path. The legal-review task is the only hard external dependency. The next commits, in order, are:

1. The AU metadata's **judged query set** (`au-comparison-create-and-DNq0JvKhGh61bbIIgIlVgL`). A assessor / reviewer / adjudicator three-pass review of the 50 candidate queries, with the held-out half's gold ids held back.
2. The code-search's **corpus freeze commit** (`webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`). The five-repo subset, with declared SPDX, the rights record, and the freeze manifest. The legal-review task signs off on the rights record before the freeze is approved.
3. The code-search's **query set commit** (same task). 50 queries against the five-repo subset, three-pass review, `train` / `heldout` split.
4. The **h2h harness skeleton** (one binary, two system traits, the negative-control test). The skeleton is the shared surface; the two task families each contribute one trait implementation.
5. The **AU metadata lexical run** (`au-comparison-run-lexical-DJQurpZC06c3PD0mT8TKxp`). The lexical baseline on the AU metadata freeze + judged query set. The run uses the same harness skeleton.
6. The **code-search run** (`webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`). The four columns on the code-search freeze + judged query set, with the Webfold / Firecrawl / Exa systems, on the same machine and procedure.
7. The **paired AU and code-search h2h reports** (one report per task family, in the same template).

The order is the one that produces the smallest amount of parallel work. Steps 1 and 2 are independent; both must finish before the runs can be authorised. Steps 5 and 6 share the harness skeleton (step 4) but are otherwise independent. The two reports are independent; the same reviewer can be on both, but the report contents are not the same.

## 5. The cross-task DoD

The two task families share a single DoD check at the report level:

| DoD bullet | AU metadata | code search |
|---|---|---|
| Rights-verifiable freeze, with manifest, hashes, and rights record | `au-comparison-freeze-a-CvEFIW3H66Iaxgn6ffXCN7` | this task |
| Judged query set, three-pass review, train / heldout split | `au-comparison-create-and-DNq0JvKhGh61bbIIgIlVgL` | this task |
| Runnable path on the iotaDB substrate | `au-comparison-run-lexical-DJQurpZC06c3PD0mT8TKxp` | this task |
| Four columns on the same freeze, queries, machine, and procedure | `au-comparison-paired-and-DxWftaijhNJ9OSPoiw7xEv` | this task |
| Adversarial review and negative control | both reports | both reports |
| No competitor performance, scale, or cost claim without the measured number | both reports | both reports |

The bullets are the same; the implementer is different. The shared harness skeleton and the shared report template are how the two task families stay on the same DoD without each re-implementing the discipline.

## 6. What is not in this memo

- No change to either task's status (`in_progress` for both, in their own ways).
- No change to the prior memos in the webfold-dag `reports/` directory.
- No change to the worktree's other unrelated files (`webfold-dag/blog/02-SWOT.md`, `webfold-dag/blog/02-h2h_dataset.json`, `webfold-dag/proof/.lake/`, `webfold-dag/tools/`, `webfold-dag/reports/h2h-webfold-dag-vs-tantivy.md` — the prior worker's uncommitted work).
- No new code, no new tree, no new branch. The memo is the design.

## 7. Evidence pointers

- AU metadata tasks: `au-comparison-freeze-a-CvEFIW3H66Iaxgn6ffXCN7` (snapshot), `au-comparison-create-and-DNq0JvKhGh61bbIIgIlVgL` (queries), `au-comparison-run-lexical-DJQurpZC06c3PD0mT8TKxp` (lexical baseline), `au-comparison-paired-and-DxWftaijhNJ9OSPoiw7xEv` (paired run or blocker).
- Code-search task: `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`.
- Legal-review task: `legal-review-data-sa-cc-4-CIiuQWqSZL0bGSjaCRiQXT`.
- AU metadata candidate snapshot: `~/.cache/au-open-data-search/data-sa-cc-by-50-20261010/`. Manifest SHA-256 `bd03f4e6ead97bd419a8a53ae06cdae69aeb0a8cb66f04d2957887176230697a`. Legal-review brief SHA-256 `e183e49294c22172b09270e43c7b6f1425ade7e64743d29e7f88247c6e03e84a`.
- AU comparison blocker report: `webfold-dag/reports/au-comparison-readiness-blocker.md` (commit `b2db109`).
- Code-search design memos: `webfold-dag/reports/github-scale-code-search-research-memo.md` (commit `aea9d34`), `webfold-dag/reports/iotadb-github-code-search-architecture-memo.md` (commit `7839a23`), `webfold-dag/reports/iotadb-code-search-table-schema-memo.md` (commit `9924dab`), `webfold-dag/reports/iotadb-code-search-ontology-generation-memo.md` (commit `f900298`), `webfold-dag/reports/iotadb-code-search-corpus-dod-memo.md` (commit `3a9f93d`).
- Substrate ontology store: `projects/.agent-work/factory/iotadb/src/ontology/store/mod.rs:451-720`.
- Substrate `Db` API: `projects/.agent-work/factory/iotadb/src/lib.rs:8198-8250`.
- Substrate vector face: `projects/.agent-work/factory/iotadb/src/vector.rs:1529-2161`.
- Substrate `Lorelake::merge_from`: `projects/.agent-work/factory/iotadb/src/lib.rs:3623-3690`.

## 8. DoD for this memo

- A shared surface (substrate, ontology, posting, vector, lake) named and the cross-task differences recorded.
- A shared DoD discipline (seven bullets) recorded once and re-used by both task families.
- A list of cross-cutting items that need to be aligned (legal-review task, query-rubric, negative-control test, harness skeleton, report template, cone-fraction diagnostic) and the order in which they should land.
- A cross-task DoD check table that maps each bullet to the two task families' Operately tasks.
- No change to the worktree, no push, no new code, no new claim. The memo is the design.
