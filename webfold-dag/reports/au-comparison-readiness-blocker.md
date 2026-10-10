# AU lexical/vector comparison — readiness blocker

**Status: not yet a paired retrieval comparison.** This note records why the AU lexical-vs-vector comparison cannot currently be run without fabricating a baseline. It is not a retrieval-quality or performance result.

## What is available

- A five-record CKAN known-item smoke artifact exists at `~/.cache/au-open-data-search/cc-by-five-record-baseline-20261010/`.
- Its manifest SHA-256 is `d79247202afa755a3647e22bcf0e3be54d77a4f489d61b194081c22e5f91b4a9`.
- The five exact-title CKAN queries each returned the intended target at rank 1. The records' `package_show` metadata carries stable ids, `license_id=cc-by`, and CC BY 3.0 Australia URLs. All five also say `isopen=false`, so rights clearance is unresolved pending review. The artifact is a known-item smoke test, not a judged semantic query set or a local lexical retrieval benchmark; no resource files were downloaded.
- SangDB contains a vector implementation. `src/lsh.rs` documents candidate gathering plus exact reranking and full-scan fallback for empty/undersized sets; its exact rerank is over the candidate shortlist, not a guarantee that candidate generation found the global nearest neighbors. `src/vector.rs` contains `VectorCollection` and approximate/quantized read paths. These are reusable library components, not evidence of a wired AU application path.

## Blocking gaps

1. **Rights-checked benchmark snapshot:** the five-record metadata sample has the `isopen=false` / CC-BY metadata conflict and lacks independent rights review and a normalized frozen retrieval corpus. Do not include unresolved records until reviewed.
2. **Judged queries:** the five exact-title lookups have no independent semantic relevance judgments. No AU judged query version is available.
3. **Lexical baseline:** the prior isolated AU L0 release build was blocked by four compile errors in `src/au_l0/ckan.rs` (StatusCode conversion, Response body access, two `Json::Fourth` mismatches). This note does not claim a successful local lexical run; fix/retest belongs to the active AU L0 worktree owner.
4. **Runnable vector/hybrid integration:** `webfold-dag/docs/diagrams-engine.md` labels the engine a proposal (lines 3–9), says its executor and iotaDB face integration are planned rather than implemented (lines 97–99), and says there is no implemented planner (lines 246–247). `webfold-dag/blog/02-the-vector-face.md` likewise distinguishes the SangDB implementation from the unbuilt webfold-dag path (lines 3, 17–28). The SangDB library should not be conflated with a runnable AU vector query path.

## Required sequence

1. Resolve the rights metadata discrepancy and freeze only approved records, with source URL, capture time, license/terms, stable id, field coverage, and hashes.
2. Create and independently judge a versioned AU query set against that exact snapshot.
3. Repair or identify the AU lexical executable and record a lexical-only baseline on the frozen pair.
4. Wire/identify a runnable vector path, then compare lexical-only, vector-only, and hybrid on the same snapshot, queries, machine, and procedure. Record coverage, candidate counts, fallback behavior, exact-rerank scope, quality, repeated latency, and raw-output hashes.

Until those gates pass, report no nDCG/recall, speedup, scale, or cost comparison. The existing 537-source inventory and five-record known-item smoke do not establish a searchable benchmark corpus.
