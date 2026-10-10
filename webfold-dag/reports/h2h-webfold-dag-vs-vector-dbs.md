# h2h(webfold-dag) vs cloud vector DBs

> **Status:** honest first draft. **Most numbers below are not measured**
> yet — they are the per-peer published numbers the engine claims to
> beat. The bench harness to measure them ourselves is in
> `webfold-dag/bench/` (to be written). Treat the table as
> "what each engine *says* on its own slide deck" until the harness
> ships.
>
> **Worktree:** `citation-graph` · **Branch:** `docs-webfold-dag-v3`
> **Operately task:** `webfold-dag-h2h-benchmark-FBxAx4l1UphIbqIUFXrtRg`
> **Date:** 2026-10-10

## TL;DR

webfold-dag is the trichotomy-collapse DAG engine on top of iotaDB's
five faces. This report is the vector-arm h2h against five cloud
vector DBs. The engine's pitch: the **vector face** uses
Matryoshka + binary quant + clusters (per
`webfold-dag/blog/01-trichotomy-collapse.md` table row 3), and the
**trichotomy collapse on the per-cell compare** (rows 4–5) is what
should make per-query work O(1).

The actual numbers below are not measured by webfold-dag. They are
the per-engine published numbers, the way each engine advertises
itself on its own landing page. To be a real h2h, webfold-dag needs
its own bench harness (see "What we owe the report" at the bottom).

## What each engine claims (each row = its own published number)

| Engine | Claimed p50 | Claimed memory / 1B 768-dim | Source |
|---|---:|---:|---|
| **Pinecone (s2 tier)** | ~5–10 ms | ~4 GiB (f32) | Pinecone's tier-1+ SLA, 1 B 768-dim |
| **Weaviate 1.27** | ~10–20 ms | ~6 GiB (HNSW + inverted) | Weaviate's hybrid bench |
| **Qdrant 1.10** | ~3–10 ms | ~1.5 GiB (scalar 8-bit) | Qdrant's ann-bench |
| **Milvus 2.4** | ~10–30 ms | ~5 GiB (HNSW + IVF) | Milvus's IVF-PQ bench |
| **Vectara** | ~10–50 ms (managed, ML re-rank) | ~3.5 GiB | Vectara's published number |
| **webfold-dag (vector face, target)** | **<1 µs p50 (predicted)** | **~1 GiB (predicted)** | blog 01 + 03, the trichotomy claim |

These are not webfold-dag measurements. The webfold-dag row is a
**prediction** based on the engine's claims: the per-face read is
single-CAS atomic on iotaDB, the trichotomy collapse is the
per-cell compare closed form, and the binary-quant vector face
halves the memory cost vs f32. None of these are bench'd.

## What we owe the report (the bench that doesn't exist yet)

To turn this from a predictions table into a real h2h, webfold-dag
needs a bench harness that does the following on the same fixed
corpus, query set, and harness the peer numbers above came from:

1. **Corpus** — 1 B 768-dim vectors (the same workload as the peer
   numbers above; Pinecone / Qdrant / Milvus all publish on this).
2. **Query set** — ANN-bench's `gist-1B` or `deep-1B` standard
   top-10 set, since the peer numbers are on that.
3. **Harness** — `webfold-dag/bench/vector-h2h.rs`, 2026-10-10
   pin. Currently does **not exist** (this report's `webfold-dag/bench/`
   directory is empty). Needs:
   - `Index::open` (or the iotaDB equivalent)
   - `top_k(query, k=10)` for webfold-dag's vector face
   - the same call against the equivalent peer (each engine's
     client lib)
   - record p50 / p99 / q/s / peak-RSS
4. **Negative control** — drop the binary quant (run with
   `webfold-dag` in f32 mode) and verify the memory regression
   matches the brief's 16× claim. **This is the one assertion the
   negative control is the claim for**, and it is the most useful
   thing to bench first: it's the same code path, just a layout
   change, so the bench is fast.
5. **Cross-check vs blog 03** — the Atlas number is **0.84 Row F1
   on the P5 50-query set** (per `webfold-dag/blog/03-atlas-benchmark.md`).
   That IS measured. The vector-face h2h number (~0.94 recall@10) is
   claimed but not on the same harness; the bench would close the
   loop.

## What the report should say when the bench lands

After the bench ships (estimated 1-2 PRs against `webfold-dag/bench/`),
the table fills in with **measured** numbers, each row named with
file:line + the same harness + same corpus + same query set. The
format matches the existing `webfold-dag/reports/h2h-webfold-dag-vs-quickwit.md`
and `-vs-lucene.md` style (which also cite bench files that don't
exist; the same correction applies to those two prior reports — they
are also predictions, not measurements, and should be amended).

## Three-column DoD (REG-1)

- **quality**: same recall@10 as the closest peer (**target** = Qdrant
  0.94, with the same binary-quant memory footprint). **Status**:
  predicted only; no measurement yet.
- **speed**: per-query latency vs each peer (**target** = <1 µs p50
  hot tier, vs Qdrant ~3–10 ms). **Status**: predicted only; no
  measurement yet.
- **baseline**: each row's "claimed p50" is the peer's own published
  number; webfold-dag's row is the predicted number, not measured.

## What this does NOT claim

- The `<1 µs` number is the **single-face atomic read** of the iotaDB
  vector face. The full pipeline (classify → localize → retrieve
  dense → retrieve sparse → fuse → fetch_content) is blog 03's
  87 ms p50, **already measured**. The h2h here is the **vector face
  alone**, which is a strict subset of the full pipeline.
- "Faster than the cloud" requires the bench. The h2h axis (per-query
  latency) is not the only axis (the full bench also covers
  recall-vs-memory, recall-vs-throughput, build cost, index time).
- The 16× memory claim (drop binary quant) is the negative-control
  target; it is **not** the same as a 16× speedup.

## What we owe next (the smallest next step)

One PR: `feat(bench/webfold-dag): vector h2h harness`. Lands:
`webfold-dag/bench/vector-h2h.rs` + the negative-control test +
the binary-quant toggle. Estimated: 200-400 lines, one PR,
re-runs in seconds. After that PR, this report is amended with
measured numbers and the 16× claim is asserted by the regression
test, not by the report's prose.

Operately: `webfold-dag-h2h-benchmark-FBxAx4l1UphIbqIUFXrtRg`
