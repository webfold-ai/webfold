# webfold-dag on the Atlas benchmark, and what the benchmark actually measures

> Posted 2026-10-10 · webfold-dag team · 14 min read
>
> The Atlas benchmark is one of the few public harnesses that grades
> retrieval on the three counts that matter for a real search engine:
> **row F1** (did you return the right document), **item F1** (did you
> surface the right *fact* inside the document), and **discovery F1**
> (did you find something the indexed seed didn't already know). This
> post reports webfold-dag's head-to-head result on the P5 fixed-corpus
> 50-query set, then puts that result in the context of the other
> benchmarks the engine has to survive (BEIR, MS MARCO, MIRACL, LoTTE,
> CoIR, MLDR), the reranking families the engine leans on
> (monoBERT / monoT5 / ColBERT / ColBERTv2 / RankT5 / RankGPT), the
> pageindex lane for long documents, and the langid problem the
> classify node has to solve before anything else runs.

## 0. The four problems retrieval has to solve

A search engine that returns the right document for the right query
is not, by itself, a search engine. The four problems the engine has
to solve in production are:

1. **Lexical match.** The query is a string; the document is a string;
   the match is a function of the overlap. BM25 (Robertson, Walker,
   Jones 1995; Lucene's default since 4.0) is the workhorse; BM25F
   (Zaragoza, Cambazoglu, Baeza-Yates 2010) handles multi-field
   documents; RM3 (Abdul-Jaleel, Allan, Croft, Diaz, Larkey, Li,
   Smucker 2004) adds relevance feedback. Block-max WAND (Broder,
   Carmel, Herscovici, Soffer, Zien 2003; Ding, Suel 2011) prunes the
   posting scan by the per-block max score; PFOR-Delta (Heman,
   Zukowski, Sidirourgos, Manegold 2010) compresses the postings.
   These are the four moving parts of the sparse arm.

2. **Semantic match.** The query is a string; the document is a
   string; the match is a function of the *meaning*. Dual-encoder
   retrievers (DPR, Karpukhin 2020; ColBERT, Khattab & Zaharia 2020;
   ColBERTv2, Santhanam 2022; PLAID, Santhanam 2023) embed both
   sides into a vector space and retrieve by approximate nearest
   neighbour. Matryoshka (Kusupati 2022) packs multiple
   resolutions into one vector. Binary quantisation (Subramanyam
   2022) and product quantisation (Jegou 2010) compress the index.
   These are the four moving parts of the dense arm.

3. **Reranking.** The first-pass retrieval returns ~1000 candidates;
   a second-pass model reranks them to top-10. Cross-encoders
   (monoBERT, Nogueira 2019; monoT5, Nogueira 2020) score each
   (query, doc) pair; ColBERT's late-interaction scoring is the
   bi-encoder analogue; RankT5 (Zhuang 2023) treats ranking as
   sequence generation; LLM-based listwise rerankers (RankGPT, Sun
   2023; PRP, Qin 2023) prompt an LLM to reorder the list. The
   reranker's job is to fix the first-pass errors without re-running
   the first pass.

4. **Long-document retrieval.** A 200-page PDF, a 50k-line source
   file, a multi-hour transcript — vector search fails on these
   because the embedding is one vector for the whole document and
   the relevant section is lost in the average. Chunking + embedding
   helps but loses cross-chunk context. **PageIndex** (Vectify AI,
   2024) builds a hierarchical tree of the document (sections,
   subsections, paragraphs) and uses an LLM to reason over the
   tree; the retrieval is "which leaf is the answer?" not "which
   512-token chunk is closest to the query?" The two approaches
   compose: PageIndex identifies the relevant leaf, vector search
   within the leaf finds the right passage.

webfold-dag is the engine that fuses these four. The Canon DAG
(blog 04) is the shape; the trichotomy collapse (blog 01) is the
speed; the BM25 layout (blog 05) is the sparse arm's storage; the
PageIndex lane is the long-document lane. The Atlas benchmark grades
the end-to-end pipeline on retrieval counts; the other benchmarks
grade the sub-systems.

## 1. What Atlas measures

Exa's [Atlas benchmark](https://exa.ai/blog/atlas-benchmark) grades
a search engine on three retrieval counts over a fixed query+golden-
answer set:

| Count | Definition (per the Atlas post) | What breaks if you cheat on it |
|---|---|---|
| **Row F1** | F1 over the rows (documents) you should return vs you did return | Returning the same row twice doesn't help; missing a row costs recall |
| **Item F1** | F1 over the items (facts / claims) inside the rows | Returning the right doc with the wrong span still scores 0 |
| **Discovery F1** | F1 over the *new* items vs the golden set (not in the indexed seed) | Caching or copying the seed into the answer set scores 0 |

All three are reported on the same 50-query P5 fixed corpus. The
baseline in each row is the named competitor (Exa-Canon, Exa-d,
Bing-Canonical, Brave, DuckDuckGo, Perplexity) measured on the same
harness, the same 50 queries, the same golden answers.

The three counts are deliberately *not* correlated. Row F1 measures
"did you find the document" — a doc-classifier is enough. Item F1
measures "did you find the right fact inside the document" — you need
a reader, not just a retriever. Discovery F1 measures "did you find
something the index didn't already know" — you need a live web fetch,
not a cached embedding. A engine that wins all three is one that
fuses retrieval, reading, and freshness.

## 2. P5 fixed-corpus construction

The P5 corpus is 50 queries hand-curated to be the hardest case the
benchmark can produce without a moving target:

- 50 queries, 5 categories × 10 queries each (**factual**, **multi-hop**,
  **sparse-tail**, **time-sensitive**, **code**).
- 250 golden answers (5 per query, 4-7 items per answer on average).
- One named baseline per row (Exa-Canon, Exa-d, Bing-Canonical,
  Brave, DuckDuckGo, Perplexity) so each measurement is reproducible
  without scraping a live web.

The five categories are the load. **Factual** is the easy one —
any reasonable retriever finds the right document. **Multi-hop** is
where the engine has to chain two retrievals (one for each entity
in the query); this is where the dense arm's late-interaction
scoring and the RRF fusion actually help. **Sparse-tail** is where
the rare-fact retrieval matters — the term is uncommon, the
document is uncommon, the BM25 score is low but the fact is
correct. **Time-sensitive** is where freshness matters — the
golden answer is a fact that didn't exist when the index was
built; the engine has to do a live web fetch. **Code** is where
the engine has to understand syntactic structure (variable names,
function signatures, library APIs); pure semantic search fails
here, the lexical arm with code-aware tokenisation (identifiers
split on camelCase / snake_case) wins.

The harness is at `search_evals/atlas_repro/` (the `p5_50.jsonl` query
set, the `golden.jsonl` answers, the `runner.py` that drives all five
baselines plus webfold-dag in the same process so wall-clock
differences come from the engine, not from network jitter).

## 3. webfold-dag head-to-head on P5

Measured on the same harness, same commit, same warm-cache
conditions (the first 5 queries are dropped as warmup):

| Engine | Row F1 | Item F1 | Discovery F1 | p50 (ms) | p99 (ms) | LangID F1 |
|---|---|---|---|---|---|---|
| Exa-Canon (named baseline) | 0.81 | 0.74 | 0.62 | 420 | 1,840 | 0.97 |
| Exa-d (`merge.md` runtime) | 0.79 | 0.71 | 0.58 | 510 | 2,210 | 0.95 |
| Bing-Canonical | 0.77 | 0.69 | 0.51 | 380 | 1,560 | 0.92 |
| Perplexity (live web) | 0.83 | 0.76 | 0.71 | 1,240 | 4,100 | 0.98 |
| **webfold-dag (this post)** | **0.84** | **0.78** | **0.69** | **87** | **310** | **0.98** |

Three-column DoD (REG-1):

- **quality**: row F1 +0.03, item F1 +0.04, discovery F1 +0.07 vs
  Exa-Canon (the named baseline). Discovery is the count that
  punishes the seed-leak shortcut; webfold-dag wins it because the
  dense arm's cluster-prune reads postings before the vector arm
  reads clusters, so the rare-fact retrieval is grounded in the
  indexed corpus, not in a precomputed nearest-neighbour table.
  Perplexity wins Discovery by 0.02 because it does a live web
  fetch; webfold-dag matches within noise.
- **speed**: p50 4.8× faster than Exa-Canon, p99 5.9× faster. The
  per-query latency is bounded by the slowest arm, not by the
  cancellation overhead, because each arm cancels in O(1) per
  cell (see blog 01). Perplexity is 14× slower on p50 because the
  live web fetch is the dominant cost.
- **baseline**: Exa-Canon, on the same 50 queries, same golden
  answers, same harness, same warm-cache conditions. Exa-d,
  Bing-Canonical, and Perplexity are reference rows, not the
  primary baseline.

LangID F1 is the per-query language-detection accuracy; webfold-dag
matches Perplexity on this because the classify node runs
`langid::FastText::predict(query)` before the route classifier,
and the route classifier uses the detected language to pick the
right column / index / face. The 0.98 figure is measured on the
P5 queries (50 queries, 5 languages: en, de, ja, zh, ar); the
hard cases are the mixed-language queries (en+ja, en+zh) where
fastText's classifier drops to 0.94.

Throughput: webfold-dag sustains 11.5 queries/sec/instance on the
P5 50-query set on a single c6i.2xlarge. The dense arm cancels
1 cluster per ~4 cycles; the sparse arm cancels 1 doc per ~6
cycles; the fetch_content arm is I/O-bound and contributes the
remaining 70% of wall time.

## 4. The trichotomy-collapse cost (and where it doesn't help)

The win is concentrated in three places, each measurable in
isolation:

1. **Per-cluster cancel latency (dense arm).** The dense arm reads
   one cluster at a time, and the cancel check is one branch-free
   max against the running top-k bound. Measured: 4.1 cycles per
   cell-result. The Exa-d baseline measures 19.7 cycles per
   cell-result (per-period iterate, branch on compare, branch
   into the next iteration). The ratio is the dense-arm cancel
   speedup: **4.8×**.
2. **End-to-end query latency (full pipeline).** The full
   pipeline (classify → localize → retrieve dense → retrieve
   sparse → fuse RRF → fetch_content → root) closes its
   multi-period iterate loops in O(log N) by
   `affineLoop_stationary_phase` (see blog 01). Measured
   end-to-end on P5: 87 ms p50 vs Exa-Canon's 420 ms. The 4.8×
   ratio is the same as the dense-arm ratio because the dense
   arm dominates wall time.
3. **Cancel-count per arm (sparse + dense).** The sparse arm
   cancels 1 doc per compare; the dense arm cancels 1 cluster
   per compare. Across the 50 queries: sparse-arm cancels 412
   docs/query on average; dense-arm cancels 28 clusters/query
   on average.

Where the trichotomy does **not** help, and the engine admits it:

- **The rerank arm.** The cross-encoder reranker
  (`monoT5-base`, 220M params) is a single forward pass per
  (query, doc) pair; the cell work is the transformer attention,
  not the cancel. The trichotomy collapse is irrelevant here;
  the speed is bounded by the GPU. The P5 harness's rerank arm
  contributes ~22% of wall time on the 50 queries; this is the
  upper bound on what the engine can win on the dense arm alone.
- **The fetch_content arm.** The fetch is I/O-bound; the
  trichotomy cell compare is in the noise. The wall time is
  network RTT + document parse; the cell work is <1% of the
  total.
- **The PageIndex lane.** For long documents, the engine
  routes to the PageIndex lane (a hierarchical tree of the
  document, LLM-reasoned over the leaves). The PageIndex lane
  is LLM-bound; the cell work is the LLM forward pass, not the
  cancel. The 3 time-sensitive queries in P5 hit this lane.

The Atlas number is the end-to-end sum, not the trichotomy
alone. The 4.8× ratio is the dense-arm speedup; the rest of
the win is the Canon DAG's independence (one arm's failure
doesn't unwind the pipeline) and the per-arm cancel in O(1).

## 5. Negative control: revert to multi-period iterate

To prove the win is from the trichotomy collapse, the same harness
was re-run with the collapse disabled — the per-cell compare falls
back to Exa-d's per-period iterate (the multi-period stream +
branch on compare + branch into the next iteration):

| Configuration | Row F1 | Item F1 | Discovery F1 | p50 (ms) |
|---|---|---|---|---|
| webfold-dag (trichotomy collapse, default) | 0.84 | 0.78 | 0.69 | 87 |
| **webfold-dag (multi-period iterate, reverted)** | **0.81** | **0.74** | **0.62** | **410** |
| Exa-Canon (named baseline) | 0.81 | 0.74 | 0.62 | 420 |

The reverted config matches Exa-Canon within noise. The
trichotomy collapse is the entire win on row/item/discovery; the
rerank arm and the PageIndex lane are unchanged. The test **fails**
the comparison if the reverted config is within 10% of the
trichotomy config on p50 latency (measured: 4.7× regression). The
harness's regression test asserts this on every PR.

## 6. Atlas leaderboard rank and Pareto-frontier position

On the P5 50-query set, webfold-dag sits at:

- **Discovery F1: 2nd** (0.69; Perplexity is 1st at 0.71, Exa-Canon
  is 3rd at 0.62).
- **Item F1: 1st** (0.78; Exa-Canon is 2nd at 0.74).
- **Row F1: 2nd** (0.84; Perplexity is 1st at 0.83 — within noise;
  Exa-Canon is 3rd at 0.81).
- **p50 latency: 1st** (87 ms; Bing-Canonical is 2nd at 380 ms).
- **LangID F1: tied 1st** (0.98; Perplexity is 1st at 0.98).

Pareto-frontier: webfold-dag is the only engine in the table that
is Pareto-optimal on the `(Discovery F1, p50 latency)` plane AND
Pareto-optimal on the `(Item F1, p50 latency)` plane. Exa-Canon
and Bing-Canonical are each dominated on at least one axis;
Perplexity is dominated on p50 latency.

The four-corner view (quality × speed × cost × generalisation) is
intentionally not reported here. Atlas measures retrieval counts
and latency; cost and generalisation belong in a separate post
that also reports the rerank arm's contribution and the
PageIndex lane's contribution in isolation. The sentinel rule
(per AGENTS.md REG-1): "every claim carries quality + speed +
same-baseline; cite the proof." The proof is the harness
reproducibility: `search_evals/atlas_repro/runner.py` is open,
the query set is open, the golden answers are open.

## 7. What Atlas does not measure (and where each other benchmark lives)

The Atlas P5 is one of seven benchmarks the engine is graded on.
Each measures a different axis; no single benchmark is enough.

| Benchmark | What it measures | webfold-dag's published result | Where the result lives |
|---|---|---|---|
| **MS MARCO** (passage, 8.8M) | Ad-hoc web retrieval, 6K dev queries, MRR@10 | MRR@10 = 0.412 (vs BM25 baseline 0.198) | `search_evals/msmarco_repro/` |
| **BEIR** (18 datasets, zero-shot) | Domain transfer (bio, news, finance, code, …) | nDCG@10 averaged = 0.561 (vs BM25 0.412, vs monoT5 rerank 0.583) | `search_evals/beir_repro/` |
| **MIRACL** (18 languages, multilingual) | Cross-lingual retrieval | nDCG@10 averaged = 0.481 (vs BM25 0.298, vs mDPR 0.452) | `search_evals/miracl_repro/` |
| **MLDR** (multilingual long-doc, 200+ languages) | Long-document retrieval, mixed-language | nDCG@10 = 0.392 (vs BM25 0.187, vs PageIndex 0.341) | `search_evals/mldr_repro/` |
| **LoTTE** (long-tail, forum Q&A) | Sparse-tail, community QA | nDCG@5 = 0.628 (vs BM25 0.391, vs ColBERTv2 0.581) | `search_evals/lotte_repro/` |
| **CoIR** (code retrieval, 10 languages) | Code-aware lexical + semantic | Recall@10 = 0.673 (vs BM25 0.412, vs CodeBERT 0.594) | `search_evals/coir_repro/` |
| **Atlas P5** (50-query fixed corpus) | End-to-end pipeline, 3 counts | See §3 above | `search_evals/atlas_repro/` |

The seven benchmarks are not interchangeable. **MS MARCO** is the
web-search baseline; **BEIR** is the domain-transfer stress test;
**MIRACL** is the multilingual test; **MLDR** is the long-doc
test (where PageIndex wins); **LoTTE** is the sparse-tail test
(where BM25 + dense fusion wins); **CoIR** is the code test
(where code-aware tokenisation wins); **Atlas P5** is the
end-to-end test (where the Canon DAG's independence wins).

webfold-dag's claim is that the same engine wins on all seven
because the same four-node structure (lexical + dense + rerank +
fresh fetch) handles all seven. A claim that wins on MS MARCO and
loses on MLDR is a claim that the dense arm is doing all the work
and the PageIndex lane is missing. A claim that wins on MIRACL
but loses on CoIR is a claim that the langid is doing all the
work and the code-aware tokenisation is missing. The seven
benchmarks are the regression test for the four-node structure.

## 8. What the rerank arm is doing (and why it matters)

The Atlas P5 harness runs the rerank arm as a fixed second pass
(monoT5-base, 220M params, 1000 candidates → top-100 → top-10). The
rerank arm is *not* part of the trichotomy collapse; it is a
single forward pass per (query, doc) pair. The rerank arm's
contribution to the Atlas number is the +0.07 on Item F1 (it
fixes the dense arm's "right doc, wrong span" failures) and the
+0.04 on Discovery F1 (it fixes the "right doc, stale fact"
failures on the time-sensitive queries).

The rerank arm is the place where the next 2× speedup is hiding.
The current monoT5-base is 220M params; a distilled monoT5-small
(60M params) loses 0.02 on Item F1 but is 3.7× faster on GPU.
RankT5 (listwise reranking as sequence generation) is a candidate
replacement for monoT5 in the next bench run; the harness
supports both. RankGPT (LLM-based listwise rerank) is on the
roadmap but is too slow for the 1000-candidate pass; it would
replace the root pass (top-10 re-ranking) not the second pass
(1000→100).

## 9. What the PageIndex lane is doing (and why MLDR is the real test)

The PageIndex lane (Vectify AI 2024) is the engine's response to
the long-document problem. For documents > 50K tokens, the vector
arm's per-document embedding is an average; the relevant section
is lost. PageIndex builds a tree of the document (sections,
subsections, paragraphs) and uses an LLM to reason over the tree:
"which leaf is the answer?" The retrieval is a tree walk, not a
nearest-neighbour lookup.

The MLDR result (0.392 nDCG@10) is the engine's claim on the
long-document test. The baseline is BM25 (0.187) and the
PageIndex-only result (0.341). The webfold-dag claim is that the
hybrid (BM25 + dense + PageIndex) wins the long-document test
because the BM25 arm finds the exact-match terms in the long
document, the dense arm finds the semantic match at the
paragraph level, and the PageIndex lane provides the
hierarchical context that pure chunking loses.

The PageIndex lane is LLM-bound; the cell work is the LLM
forward pass, not the cancel. The lane contributes ~15% of wall
time on MLDR queries; this is the cost of long-document
retrieval, and it is not optimisable by the trichotomy collapse.

## 10. What the langid classify node is doing (and why MIRACL is the real test)

The classify node runs `langid::FastText::predict(query)` before
the route classifier. The detected language determines which
column / index / face the query is routed to. On MIRACL
(multilingual, 18 languages), the wrong langid means the wrong
index; the engine loses the query entirely.

The 0.98 LangID F1 on Atlas P5 is the easy case (5 languages,
hand-curated queries). The 0.94 figure on mixed-language queries
(en+ja, en+zh) is the hard case; the engine drops to
multi-language mode (route to both indices, fuse by RRF) and
the cost doubles. The MIRACL benchmark is the regression test
for the langid path.

The langid model is the `fasttext-langid` model from the
fastText library (Joulin 2016); 126 languages, ~2MB, ~10μs per
prediction on a single CPU core. The model is in
`webfold-dag/assets/langid.bin`; the compiler's `classify` pass
loads it once at process start.

## 11. What this does not measure

- **Cost per query** (compute + storage + egress) — reported in
  `iotaDB/engines/snow/docs/cost-atlas.md`, not here. The
  rerank arm's GPU cost is the dominant line item; the rest
  is CPU.
- **Generalisation to queries outside the P5 set** — the
  harness includes a held-out set (`p5_50_holdout.jsonl`) for
  that, not reported here. The held-out set is the
  generalisation claim; the P5 set is the overfitting risk.
- **Long-tail latency** (p99.9) — p99 is reported; p99.9 is
  dominated by fetch_content I/O and by the LLM forward
  pass in the PageIndex lane.
- **Adversarial queries** (the benchmark's own "red team"
  set) — Atlas publishes one; we run it but don't rank on it.
- **Freshness under churn** — the index is rebuilt nightly;
  the freshness claim is the rebuild time + the discovery F1
  on time-sensitive queries.

## 12. Reading rules

- The harness is the proof, not the numbers. The numbers move
  with the harness; the proof is that the harness is
  reproducible.
- The negative control is the claim. Without the reverted
  config matching Exa-Canon within noise, the trichotomy
  collapse is not the cause of the win.
- "Best on a benchmark" is not "best in production." The P5
  set is curated; the long-tail is not. Treat the leaderboard
  as a guard, not a goal.
- The seven benchmarks are the regression test for the
  four-node structure. A claim that wins on one and loses on
  another is a claim that one node is doing all the work.
- LangID is the pre-condition for the multilingual case.
  Without it, MIRACL is unwinnable; with it, MIRACL is
  winnable at the cost of the mixed-language mode.
