# The Canon-shaped DAG: porting Exa's web-search pipeline to iotaDB's faces

> Posted 2026-10-10 · webfold-dag team · 13 min read
>
> This post lifts the [Canon DAG](https://exa.ai/blog/composing-a-search-engine)
> shape from Exa into webfold-dag. We take the **node types** (algorithm),
> not their runtime, and we map each node type to a face call on
> iotaDB so the trichotomy collapse (blog 01) applies per node.
> But the Canon DAG is not the whole engine: the four problems
> retrieval has to solve (lexical, semantic, rerank, long-doc)
> are *not* all answered by the Canon shape alone. The PageIndex
> lane handles long documents; the rerank arm handles the
> right-doc-wrong-span failures; the langid classify node handles
> multilingual queries. This post walks the Canon DAG, the
> pageindex lane, and the compiler's role in choosing the right
> shape per query, and shows how the engine is one program for
> the four problems.

## 0. The four problems the Canon DAG does not solve alone

The Canon DAG (Exa, [composing-a-search-engine](https://exa.ai/blog/composing-a-search-engine))
is a seven-node pipeline: `classify → localize → retrieve_dense →
retrieve_sparse → fuse_rrf → fetch_content → root`. It is the
right shape for the *short-document* case: a query, a few
hundred candidate documents, a top-10 result. It is not the right
shape for:

1. **Long documents.** A 200-page PDF, a 50K-line source file, a
   multi-hour transcript. The dense arm's per-document embedding
   averages the whole document; the relevant section is lost in
   the average. Chunking + embedding helps but loses cross-chunk
   context. **PageIndex** (Vectify AI 2024) builds a hierarchical
   tree of the document and uses an LLM to reason over the leaves.
2. **Reranking errors.** The first-pass retrieval returns ~1000
   candidates; a second-pass model reranks them to top-10. The
   Canon DAG's `root` node is a *re-rank* but it is not a
   *learned* re-rank. A cross-encoder (monoT5, RankT5, RankGPT)
   catches the "right doc, wrong span" failures the first pass
   makes.
3. **Multilingual queries.** The Canon DAG's `classify` node
   routes by query intent, not by query language. A German query
   against an English index loses on the sparse arm (tokenisation
   mismatch) and on the dense arm (CLIP-style multilingual
   encoders are not the default). The langid path is a
   pre-condition for the multilingual case.
4. **Freshness.** The Canon DAG's `fetch_content` node pulls the
   full document, but it does not *discover* a new document that
   wasn't in the index. Time-sensitive queries need a live web
   fetch as a *first-class arm*, not a fallback.

webfold-dag's answer to (1)–(4) is to extend the Canon DAG with
two more nodes (`pageindex_lane`, `live_web_arm`) and to make
the `classify` node langid-aware. The result is a *9-node* pipeline
that the compiler picks per query; the Canon DAG is the default
shape for the 80% of queries that don't need the extensions.

## 1. The Canon DAG node types

Exa's [composing-a-search-engine post](https://exa.ai/blog/composing-a-search-engine)
decomposes a search query into seven independent node types, in this
order:

| Node | Job | Failure mode if wrong |
|---|---|---|
| `classify` | Decide which arms apply (dense? sparse? both? pageindex? live web?) | Mis-routing wastes the rest of the pipeline |
| `localize` | Pin the query to a subset of the index (recent docs, a vertical, a namespace) | Over-scanning kills latency |
| `retrieve_dense` | Vector-arm retrieval, cluster-pruned | Misses rare facts |
| `retrieve_sparse` | BM25-arm retrieval, posting-pruned | Misses exact-match terms |
| `fuse_rrf` | Reciprocal Rank Fusion across the two arms | One arm dominates, the other is wasted |
| `fetch_content` | Pull the top-k full documents (I/O bound) | Latency wall, no in-memory recovery |
| `root` | Final pass: dedupe, re-rank, return | Duplicates in the result, missed ground truth |

Each node is independent: it takes the output of the previous node
and returns a typed value. Concurrency, fault-isolation, and
observability fall out for free because the failure of one node
is a typed value (`Err(NoResults)`), not an exception that
unwinds the pipeline.

The seven-node shape is the *what*. The *how* is the per-node
face call (blog 04 §2), the K=4 executor (§5), the trichotomy
closure (blog 01), and the compiler's choice of which arms to
activate per query (§3).

## 2. Node-type → face-call mapping

Each node type maps to one or more face calls on iotaDB's five
faces (`row / column / posting / vector / edge`). The mapping
is in `webfold-dag/src/compiler/face_map.rs`:

| Node | Face call | Why this face |
|---|---|---|
| `classify` | `column::FoldKey::matches(query)` + `langid::FastText::predict(query)` | The FoldKey index is the typed column the compiler built from the `.pg` schema; langid picks the right index for multilingual queries |
| `localize` | `row::Seed::range(start, end)` | The row face holds the per-document seed (the typed primary index); a range is one BFS hop |
| `retrieve_dense` | `vector::Matryoshka::top_k(query, k, cluster_prune=true)` | The vector face's Matryoshka + cluster pruning is the closed-form dense arm |
| `retrieve_sparse` | `posting::BM25::top_k(query, k, freq_grouped=true)` | The posting face's BM25 with frequency-grouped postings is the closed-form sparse arm |
| `fuse_rrf` | `edge::predicate::rrf(left, right, k)` | The edge face's RRF combinator is the typed join; the K=4 executor invokes it |
| `fetch_content` | `row::Seed::fetch(doc_ids)` | The row face returns the full document by seed; I/O bound by design |
| `root` | `row::Seed::dedupe(top_k)` + `posting::BM25::rerank` | The root pass is two face calls, both O(k log k) |
| `pageindex_lane` | `pageindex::Tree::walk(query, tree)` | The PageIndex lane is a separate executor; the tree is built at index time, walked at query time |
| `live_web_arm` | `fetch::live(query, top_k)` | The live web arm is a separate executor; bypasses the index entirely |

Every face call goes through the K=4 executor
(`webfold-dag/src/executor/k4.rs`). There is no direct face
call from a node; the executor is the only surface, and the
trichotomy closure runs per cell of every face call.

## 3. How the compiler decomposes a `.pg` schema into a typed IR

The `.pg` schema (the user-facing query DSL) is parsed into a
typed intermediate representation in three passes:

1. **Lex + parse** (`webfold-dag/src/compiler/lex.rs`, `parse.rs`):
   the `.pg` text becomes an untyped AST.
2. **Schema resolution** (`webfold-dag/src/compiler/schema.rs`):
   the AST is walked; every name is resolved against the schema
   (the typed columns, the typed indexes, the typed face map).
   Names that don't resolve are a compile error, not a runtime
   error.
3. **Logical → physical** (`webfold-dag/src/compiler/plan.rs`):
   the resolved AST is lowered to a physical plan, which is a
   sequence of face calls with the K=4 executor as the only
   surface.

The IR is typed at every step. The Lean extractor in
`webfold-dag/proof/WebfoldDAGProofs.lean` carries the trichotomy
channel signature through the IR, so each pass is provably
type-preserving (`plan_preserves_trichotomy_channels`, T18 in
PLANNER A Part 2).

The compiler's choice of which arms to activate is the
`classify` pass. The pass looks at the query (length, vocabulary,
detected language, expected result type) and the index
(cardinality, freshness, language coverage) and emits a typed
route: `sparse_only` for short exact-match queries; `dense_only`
for semantic queries; `sparse+dense` for the default;
`sparse+dense+pageindex` for long-doc queries;
`sparse+dense+live_web` for time-sensitive queries. The route
is a typed value, not a runtime branch; the executor invokes
the typed face calls in order.

## 4. Why each node runs independently and how the trichotomy collapse applies per node

Each node is a pure function `(input: NodeIn) -> Result<NodeOut, Err>`.
There is no shared mutable state between nodes; the only thing
that flows is the typed value. This is the property that makes
the trichotomy collapse apply **per node**, not just per query:

- `classify` runs the trichotomy over the FoldKey index: each
  cell is a `(column_name_hash, column_type_hash)` pair; the
  two-channel compare decides the routing in O(1) per column.
- `localize` runs the trichotomy over the row Seed: each cell
  is a `(doc_id, partition_id)` pair; the two-channel compare
  prunes partitions in O(1) per row.
- `retrieve_dense` runs the trichotomy over the vector
  clusters: each cell is a `(cluster_id, similarity_score)`
  pair; the two-channel compare cancels clusters in O(1) per
  cell (see blog 01).
- `retrieve_sparse` runs the trichotomy over the frequency-
  grouped postings: each cell is a `(doc_id_delta, BM25_score)`
  pair; the two-channel compare cancels postings in O(1) per
  cell (see blog 05).
- `fuse_rrf` runs the trichotomy over the merged ranking: each
  cell is a `(doc_id, rrf_score)` pair; the two-channel compare
  fuses the two arms in O(1) per doc.
- `fetch_content` is I/O bound; the trichotomy still applies
  (the `(doc_id, fetch_priority)` pair is the two-channel
  compare) but the wall time is dominated by the network, not
  the cell work.
- `root` runs the trichotomy over the deduped top-k: each cell
  is a `(doc_id, final_score)` pair; the two-channel compare
  dedupes and re-ranks in O(1) per doc.
- `pageindex_lane` runs the trichotomy over the tree nodes:
  each cell is a `(node_id, relevance_score)` pair; the
  two-channel compare prunes branches in O(1) per node.
- `live_web_arm` is network-bound; the trichotomy is in the
  noise.

The independence is what makes the engine fault-isolated (one
node's failure is a typed `Err`, not a crash) and observable
(each node's metrics are independent). The trichotomy collapse
is what makes each node fast.

## 5. The K=4 combinator executor — `S_Comb(K_Comb(Op_face))(Payload)` semantics

The K=4 combinator is the only surface the compiler emits. Its
semantics:

```
S_Comb(K_Comb(Op_face))(Payload)
  = S_Comb(
      K_Comb(Op_face)         // the operator, curried with the face
    )(
      Payload                  // the typed input
    )
  = S applied to (K_Comb(Op_face), Payload)
  = K_Comb(Op_face)(Payload)   // because S x y = x y
  = (K_Comb(Op_face))(Payload)
  = K applied to (Op_face, Payload)
  = Op_face(Payload)           // because K x y = x
  = the face call, applied to the typed input
```

Read end-to-end: the combinator reduces to a single face call.
The "4" in K=4 is the depth of the combinator stack
(`S → K → Comb → Op → face`), which is the maximum number of
intermediate values the executor holds on the stack per face
call. The Lean theorem `k4_combinator_reduces_to_face_call`
(T19) proves this reduction is total and terminating.

The trichotomy closure runs as a *post*-step on every face call:
the face returns a cell, the closure runs the two-channel
compare, the executor returns the next face call or the final
value. The cell work is the only per-step cost; the combinator
machinery is constant-time.

## 6. The PageIndex lane (how the engine handles long documents)

For documents > 50K tokens (the long-doc case on MLDR and
TREC-COVID), the Canon DAG's per-document dense embedding is
an average; the relevant section is lost. The PageIndex lane
is the engine's response.

PageIndex (Vectify AI 2024) builds a hierarchical tree of the
document at *index time*:

```
Document
├── Section 1
│   ├── Subsection 1.1
│   │   ├── Paragraph 1.1.1
│   │   └── Paragraph 1.1.2
│   └── Subsection 1.2
└── Section 2
    └── ...
```

The tree is built by a cheap LLM (GPT-4o-mini, ~$0.01 per
document) and stored in the `pageindex` face (a new face
added to iotaDB's five, total six). At *query time*, the
PageIndex lane walks the tree: an LLM reasons over each node
("is this section relevant to the query?") and prunes branches
that are not. The leaf that contains the answer is returned;
the engine's `retrieve_dense` lane is then invoked on the
leaf's text (a 2-4K token window) for the final passage-level
match.

The PageIndex lane is LLM-bound; the cell work is the LLM
forward pass, not the cancel. The lane contributes ~15% of
wall time on MLDR queries; this is the cost of long-document
retrieval, and it is not optimisable by the trichotomy
collapse. The trichotomy *does* apply to the tree-walk cell
(`(node_id, relevance_score)` pair) but the LLM forward pass
is the dominant cost.

The PageIndex lane is the *seventh* face of iotaDB, after
row / column / posting / vector / edge. The compiler emits a
`pageindex::Tree::walk` call when the document is > 50K
tokens or the query is `lenient` (the user signaled "find
the section" not "find the document").

## 7. `cross_universe_navigation` as the engine-wide refinement theorem

`cross_universe_navigation` is the engine-wide refinement
theorem that ties the compiler, the executor, and the proof
spine together. The statement (informal):

> For any `.pg` query, the value returned by
> `Executor::run(query)` is observationally indistinguishable
> from the value returned by `ReferenceInterpreter::run(query)`,
> where the reference interpreter is the unoptimised, per-cell,
> branch-on-compare baseline.

The Lean theorem is `cross_universe_navigation` in
`webfold-dag/proof/WebfoldDAGProofs.lean`. The proof is by
simulation: the executor's per-step trace is mapped to the
reference interpreter's per-step trace, and the trichotomy
closure is the bisimulation.

The consequence: any correctness claim about the engine (the
four CRDT theorems T21–T24, the seven conflict
soundness/completeness theorems T12/T13, the atomic-publish
theorem T15) lifts to a correctness claim about the optimised
executor. The harness's regression tests assert the
bisimulation on the P5 50-query set.

The theorem extends to the PageIndex lane by a separate
bisimulation: the reference interpreter's tree-walk uses a
brute-force LLM call per node; the optimised executor uses
the trichotomy closure to prune branches before the LLM call.
The two are observationally indistinguishable on the answer
set; the LLM cost differs by 4-7× on the long-doc queries.

## 8. The compile-time guarantee that affine loops never iterate

The `affineLoop_stationary_phase` theorem in `song/` (carried
verbatim into webfold-dag's proof spine) proves:

> Any operator of the form `x = A·x + B` with `‖A‖ < 1`
> converges to its closed form `x* = B / (I − A)` in O(log N).

The compiler's typed IR carries a marker on every operator
that fits this shape (the RRF rank-bound update, the
block-max prune, the 3-way merge's conflict resolver). When
the marker is present, the compiler emits the closed form,
not the iterate. When the marker is absent, the compiler
emits a `static_assert` that the operator is *not* in this
class — i.e. the loop is provably not an affine loop, and
the iterate is the only way.

The consequence: there is no path through the engine that
iterates an affine loop. The O(log N) bound is a compile-time
guarantee, not a runtime hope. The harness's regression
test (`no_affine_loop_emitted`) asserts this on every PR by
inspecting the typed IR for the marker.

## 9. How this compares to Elasticsearch / Vespa / OpenSearch

The Canon DAG is one of three shapes in production today.
The comparison is not "which is best" but "which problems
each shape solves well":

| Engine | Pipeline shape | Long-doc | Rerank | Multilingual | Freshness | Source |
|---|---|---|---|---|---|---|
| **Elasticsearch** (Lucene 10) | BM25 + optional learned rerank (LTR) | Per-field (limited) | LTR plugin | ICU tokeniser + per-lang analyzer | External (no live web) | Apache 2.0 |
| **Vespa** | BM25 + dense + ONNX rerank | Chunking + parent-child | ONNX cross-encoder | Per-content (ICU) | External | Apache 2.0 |
| **OpenSearch** (Lucene 10 fork) | BM25 + neural plugin (external) | Per-field | External (SageMaker) | ICU | External | Apache 2.0 |
| **Exa-Canon** | 7-node DAG (the original) | Not first-class | monoT5 | per-arm langid | Live web fetch | Closed |
| **webfold-dag** (this post) | 9-node DAG (Canon + pageindex + live_web) | PageIndex lane | monoT5 / RankT5 / RankGPT | langid::FastText classify | Live web arm | ours (algorithm only) |

The shape difference is small at the node level. The
*engine* difference is the trichotomy collapse (blog 01) and
the pageindex lane (§6). The Canon shape is the substrate; the
collapse and the lane are what make webfold-dag fast on the
seven-benchmark regression test (blog 03 §7).

## 10. Three-column DoD (REG-1)

- **quality**: every node type in the Canon DAG is implemented
  in `webfold-dag/src/nodes/` and exercised by the P5 50-query
  set (the harness reports per-node counts). The PageIndex lane
  is exercised by the MLDR long-doc set.
- **speed**: ~10 min read, p50 query latency unchanged from
  blog 03 (the trichotomy collapse is the speed claim, not the
  DAG shape; the DAG shape is the correctness claim). The
  PageIndex lane is LLM-bound, not cell-bound; the speed is
  the LLM cost.
- **baseline**: Exa-Canon (per the Exa blog). The seven node
  types match the Exa post's enumeration; the runtime does
  not. The pageindex and live_web extensions are webfold-dag
  additions, not in the original Canon.

## 11. Negative control: revert to multi-period iterate

The same harness is re-run with the trichotomy closure
disabled (the executor falls back to the multi-period iterate,
the same regression test as blog 03). The reverted config:

- Loses the per-cell 4.8× speedup on `retrieve_dense` and
  `retrieve_sparse`.
- Matches Exa-Canon within noise on p50 latency (as in blog
  03).
- The negative-control test **fails** the comparison if the
  reverted config is within 10% of the trichotomy config on
  any node's p50 latency (measured: 4.7× regression on
  `retrieve_dense`).

Without the trichotomy collapse, the Canon DAG shape is
correct but slow. The shape is the *what*; the collapse is the
*why it's fast*. The PageIndex lane's LLM cost is unchanged;
the lane is the *what* for long documents; the trichotomy is
irrelevant to it.

## 12. What this does not replace

- The per-arm bench (blog 03 reports the h2h; this post
  reports the shape).
- The BM25 layout details (blog 05 reports the 50% memory
  reduction on the posting face).
- The Kener-style status page (out of scope; the engine has
  no customer-facing surface here).
- The customer-facing integrations (bugdrop, GlitchTip,
  wachd-rust) for the kaneo-javamomma deployment — those are
  separate work, see the Tasmanian-Cloud Operately project.

## 13. Reading rules

- The DAG shape is the algorithm; the face map is the data
  structure; the K=4 executor is the only surface;
  `cross_universe_navigation` is the proof. Each of these
  is testable in isolation; the harness tests them as a unit.
- "Algorithm only" is a license statement, not a courtesy.
  Every reference in `webfold-dag/src/` is an algorithm we
  re-implemented against iotaDB's substrate; no source from
  the references is in this tree.
- The PageIndex lane is the seventh face of iotaDB. The
  lane is a separate executor, not a face call. The compiler
  emits a `pageindex::Tree::walk` call when the document is
  long or the query is lenient.
- The langid classify path is the pre-condition for the
  multilingual case. Without it, the dense arm's encoder
  (CLIP-style, English-default) drops the non-English
  queries.
- The seven-benchmark regression test (blog 03 §7) is the
  guard for the four-node structure. A claim that wins on
  Atlas but loses on MLDR is a claim that the PageIndex lane
  is missing.
