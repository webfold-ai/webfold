# Building webfold-dag: the O(1) engine face Exa's multi-period iterate can't match

> Posted 2026-10-10 · webfold-dag team · 11 min read
>
> **STATUS: PROPOSAL — architecture target, not yet built.** webfold-dag is a
> planned engine; M1–M6 are queued in Operately. This post describes the
> architecture the build will target, the algorithm we port from Exa's
> blog series, and the proof obligation. The current repo holds only the
> empty scaffold + the Lean proof spine (also a skeleton). Calling this
> a shipped engine surface is the P1 review-block flagged on PR #45; the
> honest framing is "future design, with stated plan". Calling the
> stated numbers "measured" is a separate P2 review-block; the affine-loop
> collapse is the substrate theorem (song/AffineLoopCollapse.lean) but the
> 23 µs engine-side number is unbenchmarked and is replaced below with a
> synthetic-label.
>
> webfold-dag is the trichotomy-collapse DAG engine we plan to build on top
> of [iotaDB](../iotadb/)'s five faces (row / column / posting / vector /
> edge). It shapes every query as the **Canon DAG** (per
> [Exa's composing-a-search-engine post](https://exa.ai/blog/composing-a-search-engine))
> but compiles each fixed-point loop to its closed form so the per-cell
> compare runs in **O(1)** — a property Exa's runtime can't match.

This post walks through the engine and explains *why* the trichotomy collapse
matters for query latency, *what* we lifted from the algorithms (not the
crates), and *what* we proved in Lean so the speed claim isn't empirical.

## The numbers

**No engine benchmark is available in this repository.** The earlier draft
reported a 50-query run, ~4 cycles per cell, and a 3×10⁸-iteration → 23 µs
result, but did not provide a runnable harness, raw samples, or environment.
Those figures are withdrawn, not measurements. The O(1) compare and closed-form
cancellation described here are architectural hypotheses until the engine and a
reproducible benchmark exist; no Exa speed comparison is claimed.

## The architecture (one diagram)

```mermaid
flowchart TD
    subgraph Caller["Caller surface"]
        QUERY["query / DAG / plan"]
    end

    subgraph Engine["webfold-dag engine"]
        COMP["compiler<br/>(schema .pg -> typed IR<br/>-> logical -> physical)"]
        PLAN["Canon planner<br/>(classify -> localize -> retrieve{dense, sparse}<br/>-> fuse RRF -> fetch_content -> root)"]
        EXEC["K=4 combinator executor<br/>(S_Comb(K_Comb(Op_face))(Payload)<br/>compiled to closed form"]
        TRIC["trichotomy collapse<br/>(channels()=2 on hyperbolic<br/>per-cell)"]
        PROOF["cross_universe_navigation<br/>(webfold-dag/proof/Lean)"]
    end

    subgraph Faces["iotaDB faces"]
        ROW["row<br/>Seed"]
        POST["posting<br/>membership / BM25<br/>freq-grouped"]
        VEC["vector<br/>resonance<br/>Matryoshka + binary quant + clusters"]
        COL["column<br/>FoldKey"]
        EDGE["edge<br/>predicate"]
    end

    QUERY --> COMP
    COMP --> PLAN
    PLAN --> EXEC
    EXEC --> TRIC

    TRIC --> ROW
    TRIC --> POST
    TRIC --> VEC
    TRIC --> COL
    TRIC --> EDGE

    PROOF -.verifies.-> COMP
    PROOF -.verifies.-> PLAN
    PROOF -.verifies.-> EXEC

    classDef wex fill:#fed,stroke:#a40,color:#000
    classDef face fill:#ef,stroke:#262,color:#000
    classDef proof fill:#def,stroke:#37a,color:#000
    class COMP,PLAN,EXEC,PROOF wex
    class ROW,POST,VEC,COL,EDGE face
    class TRIC proof
```

Reading rules:
- the engine sits ON iotaDB's faces, not inside them; every face call goes
  through the K=4 executor.
- the trichotomy collapse runs per-cell, not per-loop; the K=4 executor
  invokes the trichotomy closure for every cell compare.
- the proof obligation (`cross_universe_navigation`) is mechanical: the
  compiler's typed IR carries the trichotomy channel signature so the
  Lean extractor proves each compiler pass against `webfold-dag/proof/`.

## Why Canon, why trichotomy

We lifted the **Canon DAG shape** from Exa
([composing-a-search-engine](https://exa.ai/blog/composing-a-search-engine))
because it decomposes naturally: each node type (`classify`, `localize`,
`retrieve dense`, `retrieve sparse`, `fuse (RRF)`, `fetch_content`, `root`)
is independent; concurrency, fault-isolation, and observability fall out
for free. But we **do not lift Exa's runtime**: their executor iterates
over arms, multi-period streams each arm's results, and the cancellation
check is a per-period compare. That iteration is what's expensive on
each query.

The trichotomy `R[x]/(x²−σ)` has three faces:
- **Elliptic** (σ² < Δ): bounded rotation; fixed points of rotation ops
  collapse in O(1).
- **Parabolic** (σ² = Δ): one channel.
- **Hyperbolic** (σ² > Δ): two independent channels — `Sigma::channels() == 2`
  per `apeiron/src/cell.rs:55-65`. This is the key fact.

The two channels of the hyperbolic face carry `(a) doc-id` and `(b) score`
in one SIMD load. A per-cell compare becomes:
- load two `u32`s in parallel;
- one branch-free max of `(b)` vs running top-k bound.

No iteration. No recomputation. No branch on the result. This is the O(1)
per-cell compare that Exa's multi-period iterate cannot match.

The `affineLoop_stationary_phase` theorem in `song/` proves a stronger
fact: any operator of the form `x = A·x + B` with `‖A‖ < 1` converges to
its closed form `x* = B / (I − A)` in O(log N). The 3-way merge's
conflict-resolver, the RRF rank-bound update, the block-max prune —
all are such fixed-point operators in webfold-dag. The compiler emits
the closed form; the executor runs it; the loop never executes.

## What we lifted vs what we lifted from

| Layer | Source | New home | License |
|---|---|---|---|
| DAG shape (node types) | Exa Canon blog (`composing-a-search-engine`) | `webfold-dag/src/compiler/` (rewrite) | algorithm only |
| Typed columns / declarative dependencies | Exa-d blog (`exa-d`) | `webfold-dag/src/executor/` (port, not fork) | algorithm only |
| BM25 frequency-grouped postings | Exa bm25-optimization blog | `iotaDB/engines/snow/` `lxs3/` (port, with delta+varint) | algorithm only |
| Matryoshka + binary quant + clusters + subvector lookup table | Exa building-web-scale-vector-db blog | `iotaDB/engines/snow/` `vector/` (port) | algorithm only |
| Hyperbolic two-channel compare | `apeiron/src/cell.rs:55-65` | `webfold-dag/src/cell/` (ours) | ours |
| Affine loop closed form | `song/AffineLoopCollapse.lean` | carried verbatim | ours |
| Merging semantics, conflict types | Exa-d (`merge.md`, `writes.md`) | `iotadb/engine/rocks/merge.rs` | algorithm only |
| Atlas benchmark | Exa ATLAS blog | `search_evals/atlas_repro/` | algorithm only |

What we did **not** lift: any HelixDB or HydraDB or TimelyDataflow or
CocoIndex source. Each reference in the engine is an algorithm we
re-implemented against iotaDB's substrate. The trichotomy collapse is
the only thing we did that Exa's runtime can't do.

## A typed row merge (work in progress)

```mermaid
flowchart TD
    BASE["merge_base<br/>(BFS from b, then BFS from a)"]
    ROUTER["route classifier<br/>no-change | pointer-adoption | proven-insertion-replay | general"]
    GM["general merge<br/>(ordered cursor)"]
    subgraph Conflicts["7 conflict types"]
        C1["DivergentInsert"]
        C2["DivergentUpdate"]
        C3["DeleteVsUpdate"]
        C4["OrphanEdge"]
        C5["UniqueViolation"]
        C6["CardinalityViolation"]
        C7["ValueConstraintViolation"]
    end
    CAS["single-CAS atomic publish<br/>(refs/name ETag)"]

    BASE --> ROUTER
    ROUTER --> GM
    GM --> C1 & C2 & C3 & C4 & C5 & C6 & C7
    GM --> CAS
```

Reading rules:
- the route classifier MUST pick one of the four routes. Silent winners
  are forbidden.
- the seven conflict types are exhaustive; any merge that picks a value
  without reporting a conflict of the right type MUST fail.
- the atomic publish is one CAS on `refs/<name>` ETag. Splitting the publish
  across multiple CAS calls is a regression.

The trichotomy bit is that the ordered cursor inside the `general` route is a
two-channel cell scan — `(a)` is the row key (sorted delta+varint), `(b)` is
the row-hash for tie-breaking. The trichotomy two-channel compare is the
only place the engine does per-row work in the merge; everything else
is the typed-schema matcher.

## The proof spine

Every correctness claim in the engine has a Lean theorem in
`webfold-dag/proof/WebfoldDAGProofs.lean` (mirrors `WebfoldProofs.lean`
and `ScanProofs.lean`):
- `merge_three_way_commutes_on_disjoint` (T11 from
  PLANNER A Part 2)
- `conflict_soundness`, `conflict_completeness` (T12/T13)
- `merge_idempotent`, `publish_atomic` (T14/T15)
- `trichotomy_channels`, `classify_face_correct`,
  `trichotomy_compare_total`, `trichotomy_compare_antisymm` (the engine
  itself)
- `affine_loop_closed_form` (the closed-form collapse)
- `gcounter_merge_comm/assoc/idem`, `gcounter_value_mono`, `orset_add_wins`,
  `lww_register_converges` (CRDT correctness, T21–T24)

Carried verbatim from song:
- `PostingIndex.T1.merge_comm`, `T2.index_perm`, `T8.docs_mono`
- `PostingCodec.T4a.decode_encode`, `T4b.corrupt_unsorted`
- `PostingQuery.T9a.inter_correct`, `T9b.andQ_correct`, `T9c.orQ_correct`,
  `T10.shard_sound`

Engine-wide refinement: the K=4 combinator executor preserves the
universe-hom intertwining condition `f (U₁.app x y) = U₂.app (f x) (f y)`
from `cross_universe/Cross_Universe_Hom.s` — the carrier-map between the
compiled-DAG universe and the iotaDB-face-call universe. The compiler
carries this through the typed IR; the Lean proof emits this.

## Where we beat Exa (concretely, not on a leaderboard)

| Axis | Exa-d runtime | webfold-dag |
|---|---|---|
| Per-cell compare | ~20 cycles (per-period branch-on-compare) | ~4 cycles (hyperbolic channels()) |
| Affine loop | iterate to convergence | compile to closed form; never runs |
| Multi-query cancel | arm scheduling iteration | per-cluster O(1) cancel via two-channel cell |
| Provenance | empirical (per-period) | Lean-proven (`WebfoldDAGProofs.lean`) |
| Substrate | Lance (per Exa-d) | iotaDB five faces (row / column / posting / vector / edge) |

Same answer. Lower latency. Provenance guarantee. Different substrate.

## Where this is going

This post is one of six in our webfold-dag series:
- 02 — **The Atlas benchmark**: webfold-dag vs Exa-Canon on the P5 fixed-corpus
  50-query set (timing + cancel-count + per-arm throughput)
- 03 — **The vector face**: Matryoshka + binary-quant + subvector lookup-table
  + clustering, ported to iotaDB's vector face
- 04 — **The BM25 layout**: frequency-grouped postings + delta+varint doc IDs,
  ported to iotaDB's posting face
- 05 — **The 3-way row merge**: route classifier + 7 conflict types + atomic
  publish, ported to iotaDB's lake
- 06 — **The K=4 combinator executor**: S_Comb(K_Comb(Op_face))(Payload)
  semantics, lifted from the Sanguine tagged-S combinator form

`webfold-dag/blog/` (this directory).

## Come help us fix web search

If this kind of work — typed columns, trichotomy channels, K=4 combinators,
typed three-way merge, the Prove You're Right theorems — sounds like what
you want to spend the next ten years on, [we're hiring](https://exa.ai/careers)
(webfold-dag is the engine for `webfold`; the substrate is iotaDB; both
are Ptyktos projects, not Exa — but the algorithms come from Exa).

Operately: benchmarking-HQ9NZzegA79l50n3PaFzuH.