# webfold-dag — Engine Diagrams

> **STATUS: PROPOSAL — not yet built.** webfold-dag is a planned engine.
> M1–M6 (K=4 combinator scaffolding, trichotomy cell codec, multi-query
> planner, three-way row merge, CRDT/HLC/git-bridge, Lean proof spine)
> are proposed milestones, not completed build tasks.
> This docstring + diagram set describes the **architecture the build will
> target**; the repository has a scaffold and proof-draft files, but no
> compiler, planner, Canon executor, or production iotaDB integration.
> Calling this a shipped engine surface would be inaccurate.
>
> Visual index for the trichotomy-collapse DAG engine. Five sections, one diagram each.
> Owner: webfold-dag engine team.
> Pairs with [`./diagrams.md`](./diagrams.md) (the convention spec), and the host substrate docs (PLANNER A Parts 1–6).

---

## 1. Engine landscape

The webfold-dag engine sits on top of iotaDB's five faces. The engine is three layers (compiler + planner + K=4 executor) plus the trichotomy-collapse primitives that make per-cell comparison O(1).

```mermaid
flowchart TD
    subgraph Client["Caller surface"]
        QUERY[Query / DAG / plan]
    end

    subgraph WEX["webfold-dag engine"]
        COMP["compiler<br/>(schema → IR → logical → physical)"]
        PLAN["multi-query planner<br/>(typed DAG, O(1) cancellation)"]
        EXEC["K=4 combinator executor<br/>(combinator form, closed-form)"]
        TRIC["trichotomy collapse<br/>(affine_loop_stationary_phase)"]
        PROOF["cross_universe_navigation<br/>(webfold-dag/proof/Lean)"]
    end

    subgraph Faces["iotaDB faces"]
        ROW[("row<br/>key→value")]
        POST[("posting<br/>membership")]
        COL[("column<br/>foldKey")]
        VEC[("vector<br/>resonance")]
        EDGE[("edge<br/>predicate")]
    end

    subgraph Substrate["iotaDB lake + kleis auth"]
        LAKE["iotalake<br/>(content-addressed)"]
        KLEIS["kleis<br/>(identity / seal / kvlog)"]
    end

    subgraph Proofs["song/sanguine/apeiron corpus"]
        PO["PostingIndex T1/T2/T8"]
        PC["PostingCodec T4a/T4b"]
        PQ["PostingQuery T9a/b/c/T10"]
        AL["affineLoop_stationary_phase"]
        CU["cross_universe_navigation"]
    end

    QUERY --> COMP
    COMP --> PLAN
    PLAN --> EXEC
    EXEC --> TRIC
    COMP -.uses.-> PO
    COMP -.uses.-> PC
    EXEC -.uses.-> PQ
    PLAN -.uses.-> AL
    EXEC -.uses.-> CU

    EXEC --> ROW
    EXEC --> POST
    EXEC --> COL
    EXEC --> VEC
    EXEC --> EDGE

    ROW --> LAKE
    POST --> LAKE
    COL --> LAKE
    VEC --> LAKE
    EDGE --> LAKE

    LAKE --> KLEIS

    PROOF -.verifies.-> COMP
    PROOF -.verifies.-> PLAN
    PROOF -.verifies.-> EXEC

    classDef wex fill:#fed,stroke:#a40,color:#000
    classDef face fill:#ef,stroke:#262,color:#000
    classDef sub fill:#eef,stroke:#274,color:#000
    classDef proof fill:#ddd,stroke:#335,color:#000
    class COMP,PLAN,EXEC,TRIC,PROOF wex
    class ROW,POST,COL,VEC,EDGE face
    class LAKE,KLEIS sub
    class PO,PC,PQ,AL,CU proof
```

### Reading rules

- **Proposal only:** the planned webfold-dag engine would route face calls through its K=4 executor (`EXEC`). This is not an implemented or enforceable runtime invariant today.
- **Proposal only:** the executor is intended to use the trichotomy comparison primitive. Its complexity and any comparison with Exa remain unmeasured.
- The K=4 executor and its iotaDB face integration are planned, not implemented; this document does not define a current production path.
- The intended proof boundary is the song/sanguine/apeiron corpus. The current `webfold-dag/proof/` files are not an accepted proof of the engine: they contain admissions and are not wired into the authoritative proof gate.

---

## 2. Compiler pipeline (schema → typed DAG over iotaDB faces)

```mermaid
flowchart LR
    subgraph In["Input"]
        SCH["schema (.pg)<br/>field types + constraints"]
        Q["query (.gq)<br/>arm list"]
    end

    subgraph Compiler["webfold-dag compiler"]
        PARSE["schema_to_ir<br/>(type → cell layout)"]
        IR["typed IR<br/>(trichotomy channel sigs)"]
        LOG["ir_to_logical<br/>(cost estimates)"]
        PHYS["logical_to_physical<br/>(two-channel cell layout)"]
    end

    subgraph Faces["iotaDB face calls"]
        F1["kv::scan<br/>(row face)"]
        F2["posting::inter<br/>(posting face)"]
        F3["column::fold<br/>(column face)"]
        F4["vector::ann<br/>(vector face)"]
        F5["edge::reach<br/>(edge face)"]
    end

    SCH --> PARSE --> IR --> LOG --> PHYS
    Q --> PARSE
    PHYS --> F1
    PHYS --> F2
    PHYS --> F3
    PHYS --> F4
    PHYS --> F5
```

### Reading rules

- The compiler MUST lift the `.pg` schema into the trichotomy cell layout (two channels for the hyperbolic face; one for parabolic; zero for elliptic) before producing the typed IR.
- The compiler MUST NOT lower a query node to an iotaDB face call without first proving the node's correctness against the song corpus theorems (T1 merge, T9a inter, T9c orQ); see `webfold-dag/proof/WebfoldDAGProofs.lean`.
- A typed IR MUST carry, per node: the face it lowers to, the cell layout, the trichotomy channel signature, the cost estimate, and the iotaDB face call it produces.
- A schema with non-trivial constraints (unique, range, enum) MUST include the predicate at the cell layout level so the row face can validate on read.

---

## 3. Trichotomy O(1) collapse

```mermaid
flowchart TD
    subgraph Hyper["Hyperbolic face (σ² > Δ)<br/>channels() = 2<br/>apeiro/src/cell.rs:55-65"]
        H1["(a) channel: doc-id"]
        H2["(b) channel: score"]
        H3["two-channel load → branch-free compare"]
    end

    subgraph Para["Parabolic face (σ² = Δ)<br/>channels() = 1"]
        P1["single channel"]
    end

    subgraph Elli["Elliptic face (σ² &lt; Δ)<br/>channels() = 0<br/>bounded rotation"]
        E1["fixed-point of rotation op → O(1)"]
    end

    subgraph Affine["affineLoop_stationary_phase<br/>(song corpus)"]
        A1["x = A·x + B"]
        A2["closed form: x* = B/(I − A)"]
        A3["3e8 iter collapses to 23 µs"]
    end

    H1 --> H3
    H2 --> H3
    H3 --> A1
    P1 --> A1
    E1 --> A1
    A1 --> A2 --> A3

    classDef hyper fill:#fdf,stroke:#a3a,color:#000
    classDef para fill:#def,stroke:#37a,color:#000
    classDef elli fill:#dde,stroke:#335,color:#000
    classDef affine fill:#fed,stroke:#a40,color:#000
    class H1,H2,H3 hyper
    class P1 para
    class E1 elli
    class A1,A2,A3 affine
```

### Reading rules

- The trichotomy is selected per operator: 3-way merge uses elliptic (bounded rotation), RRF + multi-query planner use hyperbolic (two channels for cancel), single-face scans use parabolic.
- The affine-loop fixed point (`x = A·x + B`) MUST be compiled to its closed form (`B / (I − A)`) before execution. Running the loop is a regression.
- Per-cell compare on the hyperbolic face MUST be one branch-free max; the (a) and (b) channels carry doc-id and score in one load.

---

## 4. Canon-shaped DAG planner with cancellation

Exa's "Canon" orchestrator (per https://exa.ai/blog/composing-a-search-engine) defines a query as a typed DAG of independent nodes — `retrieve (index, numResults)`, `fuse (method, sources, k)`, `fetch_content (source)`, `classify`, `localize`, `root`. Each node runs when its predecessors complete; the executor handles concurrency. webfold-dag adapts Canon with one addition: **trichotomy-collapse cancellation** — when an arm's next-rank score falls below the running top-k bound, that arm cancels in one branch-free compare. Exa-d (per https://exa.ai/blog/exa-d) provides the **typed columns + declarative dependencies** layer (executed by Ray Data); webfold-dag ports the dependency-DAG shape but compiles the loop to closed form.

```mermaid
flowchart TD
    subgraph Planner["Canon-style planner"]
        RANK["rank arms by worst-case upper bound"]
        SCHED["schedule best arm first"]
        CANCEL["cancel arms with next-rank bound &lt; running top-k<br/>(trichotomy O(1))"]
        TOPK["running top-k (per arm)"]
    end

    subgraph Arms["Arms (parallel) - Canon node types"]
        CLASS["classify<br/>(routing)"]
        LOC["localize<br/>(language / region)"]
        DENSE["retrieve dense<br/>(vector face . IVF-Flat / quantised)"]
        SPARSE["retrieve sparse<br/>(posting face . BM25 . freq-grouped)"]
        FUSE["fuse (RRF)<br/>(two-channel cell . per-arm best-rank)"]
        FETCH["fetch_content<br/>(ArchiveRef . WARC byte range)"]
        ROOT["root<br/>(answer + citations)"]
    end

    RANK --> SCHED
    SCHED --> CLASS
    CLASS --> LOC
    LOC --> DENSE
    LOC --> SPARSE
    DENSE --> FUSE
    SPARSE --> FUSE
    FUSE --> TOPK
    FUSE --> FETCH
    FETCH --> ROOT

    DENSE --> TOPK
    SPARSE --> TOPK

    TOPK --> CANCEL
    CANCEL -.cancels.-> DENSE
    CANCEL -.cancels.-> SPARSE
    CANCEL -.cancels.-> FUSE

    classDef plan fill:#fed,stroke:#a40,color:#000
    classDef arms fill:#ef,stroke:#262,color:#000
    class RANK,SCHED,CANCEL,TOPK plan
    class CLASS,LOC,DENSE,SPARSE,FUSE,FETCH,ROOT arms
```

### Reading rules

- The planner MUST shape a query as a Canon-style typed DAG (classify -> localize -> retrieve{dense, sparse} -> fuse -> fetch_content -> root). Hand-rolled per-query imperative paths are a regression.
- The planner MUST schedule the best arm (lowest worst-case upper bound) first; scheduling in arm-id order is a regression to naive multi-arm.
- Cancellation MUST be O(1) per arm per result via the two-channel cell compare on the hyperbolic face (apeiron/src/cell.rs:55-65). An O(N) cancel is a regression to the Exa-d baseline.
- An arm MUST NOT be cancelled before producing at least one result; cancellation is on the next-rank bound, not on the first result.
- The running top-k MUST persist across arms so an early-failing arm does not produce stale entries.
- Each Canon node MUST lower to an iotaDB face call (kv::scan, posting::inter, vector::ann, edge::reach) or a fetch from the lake; no parallel side-channel.
- The BM25 postings (per https://exa.ai/blog/bm25-optimization) MUST be stored **frequency-grouped** (Exa's 50% memory-reduction shape: `[(1, [doc1, doc3, ...]), (3, [doc2, doc4, ...]), ...]`) with delta+varint doc IDs and uncompressed 32-bit doc-ID slots only where the df makes it pay; the trichotomy cell carries `(a) doc-id, (b) score` so the cancellation reads both in one load.

---

## 5. K=4 combinator executor

```mermaid
flowchart TD
    subgraph Compile["K=4 combinator form<br/>(per .s/cross_universe/Cross_Universe_Hom.s)"]
        S["S_Comb<br/>(state update)"]
        K["K_Comb<br/>(constant)"]
        OP["Op_&lt;face&gt;<br/>(iotaDB face call)"]
        PAY["Payload&lt;args&gt;<br/>(row keys, scores)"]
        ST["State_Update(Reg_K)<br/>(register-file state)"]
    end

    subgraph Exec["K=4 evaluator"]
        EVAL["evaluate against register file"]
        IOTA["call iotaDB face"]
        COMB["combine results; trichotomy collapse"]
    end

    S --> EVAL
    K --> EVAL
    OP --> IOTA
    PAY --> EVAL
    ST --> EVAL

    EVAL --> COMB
    IOTA --> COMB
    COMB -.next combinator.-> S
    COMB -.closed form.-> AL["affine_loop collapse"]

    classDef comb fill:#dde,stroke:#335,color:#000
    classDef eval fill:#fed,stroke:#a40,color:#000
    classDef proof fill:#def,stroke:#37a,color:#000
    class S,K,OP,PAY,ST comb
    class EVAL,IOTA,COMB eval
    class AL proof
```

### Reading rules

- The K=4 combinator executor MUST evaluate `S_Comb(K_Comb(Op_<face>))(Payload(<args>))` via `State_Update(Reg_K)(<combinator>)` per the Sanguine `.s/cross_universe/Cross_Universe_Hom.s` shape.
- The executor MUST compile affine loops to their closed form before running. Running the loop is a regression.
- The executor MUST call iotaDB faces via the iotaDB substrate; no parallel side-channel.
- Combinator output MUST carry the trichotomy channel signature so the proof obligation (`cross_universe_navigation`) is mechanical, not runtime-checked.

---

## Cross-references

This doc is referenced by:

- PLANNER A Parts 1–6 (Operately `EURFkZEFMhfAtBFxXCLCG1`, `C85ZgHQFeWgTBvK9DpQB8a`, `E5tLk899hQslVQP71s4l6M`, `E1hNs4shPrSRrEljTwlax5`, `FDOb7Xms1amQ9YbHmN37uR`, `qYKmT3X7T1pBFPK8dXBUG`)
- B.6 staged merge plan (Operately `EjcbsMj590NPLltPREgV9X`)
- [`./diagrams.md`](./diagrams.md) (the convention spec)
- [`../proof/WebfoldDAGProofs.lean`](../proof/WebfoldDAGProofs.lean) (the proof spine)
- [`../../tim/apeiron/src/cell.rs:55-65`](../../tim/apeiron/src/cell.rs) (Sigma channels)
---

## 6. Vector face architecture (Matryoshka + binary quant + lookup + clusters)

The `vector face` of iotaDB is shaped by https://exa.ai/blog/building-web-scale-vector-db — Exa's web-scale vector database. webfold-dag ports the algorithm (not the code) and uses the trichotomy channels to cancel the dense arm in O(1) per cluster.

```mermaid
flowchart TD
    subgraph Ingest["vector ingest (build-time)"]
        M1["4096-dim raw<br/>document embedding"]
        M2["Matryoshka truncate to 256 dim<br/>(nested representations are valid embeddings)"]
        M3["binary quantize<br/>each dim to 1 bit<br/>256 bits = 32 bytes per vector"]
        CL["cluster<br/>(100,000 centroids<br/>sharded by row/column faces)"]
    end

    subgraph Query["vector query (run-time)"]
        Q1["query embedding -> 256 dim (Matryoshka prefix)<br/>float, uncompressed"]
        Q2["subvector lookup table<br/>16 entries for length-4 subvectors<br/>fits in CPU registers"]
        Q3["per cluster: dot-product scan<br/>via lookup table (16 mul + add / subvector)"]
        Q4["trichotomy cancel check<br/>cluster upper bound vs running top-k"]
    end

    subgraph Rerank["rerank (run-time, after batch)"]
        R1["fetch uncompressed (4096-dim) reranker scores<br/>per candidate"]
        R2["filter via iotaDB inverted indexes<br/>(date range, domain, keyword)"]
    end

    M1 --> M2 --> M3 --> CL
    CL --> Q3

    Q1 --> Q2 --> Q3
    Q3 --> Q4
    Q4 -.drops fast -> skip subvectors.. Q3

    Q3 --> R1
    R1 --> R2

    classDef ingest fill:#dde,stroke:#335,color:#000
    classDef query fill:#fed,stroke:#a40,color:#000
    classDef rerank fill:#def,stroke:#37a,color:#000
    classDef trich fill:#fdf,stroke:#a3a,color:#000
    class M1,M2,M3,CL ingest
    class Q1,Q2,Q3 query
    class R1,R2 rerank
    class Q4 trich
```

### Reading rules

- The vector face MUST store Matryoshka-truncated embeddings (first 256 dim of a 4096-dim vector); raw 4096-dim vectors are a regression.
- The vector face MUST binary-quantize each dim (1 bit); float storage is a regression (per Exa: 16x memory reduction, 1000x throughput via clustering).
- Per cluster: the dense arm MUST run the lookup-table dot-product scan with subvectors of length 4 or 8; full dot-product over the cluster is a regression.
- The dense arm MUST be cancellable via the trichotomy two-channel cell: cluster upper bound vs running top-k, one branch-free max.
- The face MUST expose inverted indexes for metadata filters (date, domain, keyword) and run the scan only over documents matching the filter; graph-based filters (HNSW-style) are a regression.
- After the initial ANN scan, the dense arm MUST rerank against uncompressed (4096-dim) embeddings; rerank on quantized vectors is a regression.
- The dense arm, when applied to the Canon DAG (per §4), MUST lower to a face call on the iotaDB vector face (which fronts the binary-quantized + clustered layout); bypassing the face to do float dot-product is a regression.

### Cross-references (extended)

- https://exa.ai/blog/building-web-scale-vector-db (the architecture this section ports)
- https://exa.ai/blog/composing-a-search-engine (the Canon DAG that calls this face)
- https://exa.ai/blog/bm25-optimization (the BM25 frequency-grouped postings that pair with this vector layout for hybrid retrieval)
- apeiron/src/cell.rs:55-65 (the trichotomy channels that make the per-cluster cancel check O(1))

---

## 6. Vector face architecture (Matryoshka + binary quant + lookup + clusters)

The `vector face` of iotaDB is shaped by https://exa.ai/blog/building-web-scale-vector-db — Exa's web-scale vector database. webfold-dag ports the algorithm (not the code) and uses the trichotomy channels to cancel the dense arm in O(1) per cluster.

```mermaid
flowchart TD
    subgraph Ingest["vector ingest (build-time)"]
        M1["4096-dim raw<br/>document embedding"]
        M2["Matryoshka truncate to 256 dim<br/>(nested representations are valid embeddings)"]
        M3["binary quantize<br/>each dim to 1 bit<br/>256 bits = 32 bytes per vector"]
        CL["cluster<br/>(100,000 centroids<br/>sharded by row/column faces)"]
    end

    subgraph Query["vector query (run-time)"]
        Q1["query embedding -> 256 dim (Matryoshka prefix)<br/>float, uncompressed"]
        Q2["subvector lookup table<br/>16 entries for length-4 subvectors<br/>fits in CPU registers"]
        Q3["per cluster: dot-product scan<br/>via lookup table (16 mul + add / subvector)"]
        Q4["trichotomy cancel check<br/>cluster upper bound vs running top-k"]
    end

    subgraph Rerank["rerank (run-time, after batch)"]
        R1["fetch uncompressed (4096-dim) reranker scores<br/>per candidate"]
        R2["filter via iotaDB inverted indexes<br/>(date range, domain, keyword)"]
    end

    M1 --> M2 --> M3 --> CL
    CL --> Q3

    Q1 --> Q2 --> Q3
    Q3 --> Q4
    Q4 -.drops fast -> skip subvectors.. Q3

    Q3 --> R1
    R1 --> R2

    classDef ingest fill:#dde,stroke:#335,color:#000
    classDef query fill:#fed,stroke:#a40,color:#000
    classDef rerank fill:#def,stroke:#37a,color:#000
    classDef trich fill:#fdf,stroke:#a3a,color:#000
    class M1,M2,M3,CL ingest
    class Q1,Q2,Q3 query
    class R1,R2 rerank
    class Q4 trich
```

### Reading rules

- The vector face MUST store Matryoshka-truncated embeddings (first 256 dim of a 4096-dim vector); raw 4096-dim vectors are a regression.
- The vector face MUST binary-quantize each dim (1 bit); float storage is a regression (per Exa: 16x memory reduction, 1000x throughput via clustering).
- Per cluster: the dense arm MUST run the lookup-table dot-product scan with subvectors of length 4 or 8; full dot-product over the cluster is a regression.
- The dense arm MUST be cancellable via the trichotomy two-channel cell: cluster upper bound vs running top-k, one branch-free max.
- The face MUST expose inverted indexes for metadata filters (date, domain, keyword) and run the scan only over documents matching the filter; graph-based filters (HNSW-style) are a regression.
- After the initial ANN scan, the dense arm MUST rerank against uncompressed (4096-dim) embeddings; rerank on quantized vectors is a regression.
- The dense arm, when applied to the Canon DAG (per §4), MUST lower to a face call on the iotaDB vector face (which fronts the binary-quantized + clustered layout); bypassing the face to do float dot-product is a regression.

### Cross-references (extended)

- https://exa.ai/blog/building-web-scale-vector-db (the architecture this section ports)
- https://exa.ai/blog/composing-a-search-engine (the Canon DAG that calls this face)
- https://exa.ai/blog/bm25-optimization (the BM25 frequency-grouped postings that pair with this vector layout for hybrid retrieval)
- apeiron/src/cell.rs:55-65 (the trichotomy channels that make the per-cluster cancel check O(1))
