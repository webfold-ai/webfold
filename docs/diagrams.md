# webfold — Diagrams

> Mixed status: §1 diagrams a proposed automatically archived ingestion path; §2 is a **proposal**, not a shipped webfold-dag runtime. Webfold has a `WarcWriter`, `ArchiveRef`, and an MCP capture path, but ordinary successful `Webfold::scrape` currently returns extracted Markdown without automatically archiving it. `policy::admit()` is not implemented; current network checks include `net_policy::authorize_with` and `fetch::hop_guard::check_url`.
> Owner: webfold product team.

---

## 1. Webfold ingestion pipeline

```mermaid
flowchart LR
    subgraph Client["Caller"]
        REQ["fetch(url | file | crawl)"]
    end

    subgraph Safe["safe-fetch (SSRF guard)"]
        SF["policy::admit()<br/>(scope, purpose)"]
        SFG["GET / POST with Host allowlist"]
    end

    subgraph Extract["Extraction"]
        E1["HTML → structured blocks"]
        E2["PDF (pdffold)"]
        E3["EPUB sub-pages (law.go.au /etc)"]
    end

    subgraph WARC["WARC capture"]
        W1["WarcWriter::write"]
        W2["CDX index + SURT"]
        W3["WARC + ArchiveRef (byte range + digest)"]
    end

    subgraph Citations["citation-graph"]
        C1["Statement type (content-addressed)"]
        C2["ArchiveRef per cite"]
    end

    subgraph Sink["Lake (iotalake_server)"]
        S1["PUT /chunks/{hash}"]
        S2["PUT /manifests/{name}"]
    end

    REQ --> SF
    SF --> SFG
    SFG --> E1
    SFG --> E2
    SFG --> E3
    E1 --> W1
    E2 --> W1
    E3 --> W1
    W1 --> W2
    W1 --> W3
    W3 --> C1
    W3 --> C2
    C1 --> S1
    C2 --> S2

    classDef ing fill:#fed,stroke:#a40,color:#000
    classDef warc fill:#def,stroke:#37a,color:#000
    classDef cite fill:#dde,stroke:#335,color:#000
    classDef sink fill:#eef,stroke:#274,color:#000
    class REQ,SF,SFG,E1,E2,E3 ing
    class W1,W2,W3 warc
    class C1,C2 cite
    class S1,S2 sink
```

### Reading rules

- Current request-path checks are `net_policy::authorize_with` and `fetch::hop_guard::check_url`; there is no implemented `policy::admit()` authority.
- `WarcWriter`, `ArchiveRef`, and MCP capture exist. Automatic integration of `Webfold::scrape` with that capture path, including fail-closed behavior, is planned but not implemented.
- The `Extractor*` pipeline is pure-string ops (no browser). wasm/Workers support and edge-to-durable-store behavior are not asserted by this diagram without a corresponding implemented path.

---

## 2. DAG query path (Canon-shaped, exa-d + trichotomy-collapse)

```mermaid
flowchart TD
    subgraph Ingest["ingestion (see §1)"]
        WARC2["WARC + ArchiveRef"]
    end

    subgraph Engine["webfold-dag engine (trichotomy-collapse)"]
        M["Canon planner<br/>(classify -> localize -> retrieve -> fuse -> fetch_content -> root)"]
        P["Canon executor<br/>(typed DAG, O(1) cancellation per arm)"]
        X["K=4 combinator executor<br/>(compiled to closed form)"]
    end

    subgraph TierA["Serving tier A (Canon arms)"]
        CLASS["classify<br/>(routing)"]
        LOC["localize<br/>(language / region)"]
        DENSE["retrieve dense<br/>(vector face . quantised + clusters)<br/>see webfold-dag §6"]
        SPARSE["retrieve sparse<br/>(posting face . BM25 freq-grouped)"]
        RRF["fuse (RRF)<br/>(two-channel cell cancellation)"]
        FETCH["fetch_content<br/>(ArchiveRef . WARC byte range)"]
        ROOT["root<br/>(answer + citations)"]
    end

    subgraph TierB["Serving tier B"]
        HELIX["HelixDB graph + entity edges<br/>(port algorithms; never link crates/db)"]
    end

    subgraph Result["Top-k + citations"]
        R1["Statement + ArchiveRef"]
        R2["byte-range proof"]
    end

    WARC2 --> M
    M --> P
    P --> X
    X --> CLASS
    CLASS --> LOC
    LOC --> DENSE
    LOC --> SPARSE
    DENSE --> RRF
    SPARSE --> RRF
    RRF --> FETCH
    FETCH --> ROOT
    DENSE --> R1
    SPARSE --> R1
    HELIX --> R1
    R1 --> R2

    classDef ing fill:#def,stroke:#37a,color:#000
    classDef engine fill:#fed,stroke:#a40,color:#000
    classDef tierA fill:#ef,stroke:#262,color:#000
    classDef tierB fill:#fef,stroke:#609,color:#000
    classDef result fill:#dde,stroke:#335,color:#000
    class WARC2 ing
    class M,P,X engine
    class CLASS,LOC,DENSE,SPARSE,RRF,FETCH,ROOT tierA
    class HELIX tierB
    class R1,R2 result
```

### Reading rules

- The illustrated graph is one proposed webfold pipeline, not the Canon contract. Canon describes a configurable DAG: node types and dependencies vary by use case; classification and localization are optional examples, not mandatory stages.
- Tier A and Tier B are NOT competitors — they are siblings. Tier A handles lex + vector + RRF over the iotaDB faces (per Exa's serving architecture, adapted); Tier B handles the entity graph + ontology edges.
- Tier B MUST be served by a HelixDB-equivalent (port algorithms; never link `helix-metrics` AGPL or `crates/db`).
- Every result MUST carry a Statement + ArchiveRef. A result without a citation is a regression.
- Safe RRF early termination is unresolved. A future cancellation rule must bound each candidate's aggregate remaining RRF contribution across every unfinished arm; comparing one arm's raw next score to the fused top-k threshold is unsound. No O(1) cancellation implementation or Exa-d comparison is claimed.
- The dense arm (per https://exa.ai/blog/exa-d) uses typed columns and the posting arm uses **frequency-grouped** BM25 postings with delta+varint doc IDs (per https://exa.ai/blog/bm25-optimization's 50%-memory-reduction shape). The trichotomy cell carries `(a) doc-id, (b) score` so both arms feed the RRF cancel check in one branch-free load.
- The dense arm architecture (per https://exa.ai/blog/building-web-scale-vector-db) is proposed as Matryoshka-truncated (256-dim prefix of 4096-dim) + binary-quantized (1 bit per dim = 32 bytes per vector) + clustered (100,000 centroids) + subvector lookup-table accelerated (length-4 or length-8, fits in CPU registers). Full dot-product over a cluster, or float storage, or HNSW-style graph filtering, are regressions to the Exa baseline. See webfold-dag/docs/diagrams-engine.md §6 for the vector face diagram.

---

## 3. Embedding plane (shared server)

```mermaid
flowchart LR
    subgraph Callers["Callers"]
        ING["webfold ingest"]
        MEM["memoryfold"]
        INT["intent retrieval"]
        EE["webfold-ee corpus API"]
    end

    subgraph Server["embed-serve (one binary, one wire)"]
        BIN["Rust binary"]
        BATCH["batched forward pass<br/>(max batch, max wait)"]
        MD["(model_id, version_digest, dimension) per call"]
    end

    subgraph Models["Models"]
        M1["bge-small-en-v1.5 (384-d)"]
        M2["Qwen3-Embedding-8B (4,096-d, Matryoshka)"]
    end

    subgraph Store["iotaDB vector face"]
        VEC["resonance<br/>(model_id, version_digest, dimension)"]
    end

    ING --> BIN
    MEM --> BIN
    INT --> BIN
    EE --> BIN
    BIN --> BATCH
    BATCH --> M1
    BATCH --> M2
    BIN --> MD
    BIN --> VEC

    classDef caller fill:#fed,stroke:#a40,color:#000
    classDef srv fill:#def,stroke:#37a,color:#000
    classDef model fill:#fef,stroke:#609,color:#000
    classDef store fill:#eef,stroke:#274,color:#000
    class ING,MEM,INT,EE caller
    class BIN,BATCH,MD srv
    class M1,M2 model
    class VEC store
```

### Reading rules

- One binary, one process, one wire. No caller builds its own encoder.
- A write to the vector face that drops `(model_id, version_digest, dimension)` MUST be refused (SPEC-X R-04).
- CPU is the default. A GPU MUST be admitted only when an Icarus verdict on the face is OPEN (SPEC-X R-06).
- A non-AVX2 host MUST fall back to BM25+tree, not SIGILL (SPEC-X R-07).
- A model version change MUST ship a re-embed job (SPEC-X R-08): deterministic, idempotent on `(model_id, version_digest, row_id)`.

---

## Cross-references

- [`../../.agent-work/scratch/hosting-runtime-ref/hosting-runtime/docs/system-diagrams.md`](../../.agent-work/scratch/hosting-runtime-ref/hosting-runtime/docs/system-diagrams.md) — the format spec
- [`../../.agent-work/scratch/hosting-runtime-ref/hosting-runtime/docs/saga-executor.md`](../../.agent-work/scratch/hosting-runtime-ref/hosting-runtime/docs/saga-executor.md) — the state-machine convention
- PLANNER B Part 1 (`CiQ3R9Yb0CHmzT9t1eUXI4`) — tier A vs tier B split
- ARCHITECTURE doc (`BJERzHCTElqktM2fjIjw9A`) — serving tier design
- SPEC-X (`El0DVeeBS7TBjmqVu7t3VZ`) — embedding plane requirements R-01..R-08
- webfold-dag docs (`../../.agent-work/scratch/webfold-dag-docs/docs/diagrams-engine.md`) — engine details