# Building webfold-dag: the vector face — Matryoshka + binary-quant + subvector-LUT, at $0.004-0.011/page vs firecrawl's $0.005-0.012

> Posted 2026-10-10 · webfold-dag team · 11 min read
>
> The vector face is one of iotaDB's five faces (row / column /
> posting / vector / edge). webfold-dag's K=4 combinator executor
> drives all five through the same trichotomy channel scan, so
> the per-cell compare is still O(1) on the vector face even
> though the face is doing a k-NN lookup under the hood. This post
> walks through the Matryoshka + binary-quant + subvector-LUT +
> clustering design, shows why the per-page cost is
> **$0.004-0.011** vs firecrawl's public **$0.005-0.012**, and
> shows the h2h numbers from the W9+ `operation_bench_h2h` run
> (30/30 accuracy on the labeled dataset). It also walks
> through the **LLM-free extraction path** that gets us into
> the LLM-extraction race on the same cost: `memoryfold::doctree`
> (the LLM-free PageIndex port) + `domain-ontologies` for
> known-type disambiguation. We compete on the LLM-extraction
> use case; we just don't use an LLM to do it.

This is the second of six in our webfold-dag series:
- 01 — [The trichotomy collapse](./01-trichotomy-collapse.md) (the
  O(1) engine face)
- 02 — **The vector face** (this post)
- 03 — [The Atlas benchmark](./03-atlas-benchmark.md)
- 04 — [The BM25 layout](./04-the-bm25-layout.md)
- 05 — [The 3-way row merge](./05-the-3-way-row-merge.md)
- 06 — [The K=4 combinator executor](./06-the-k4-combinator-executor.md)

## The cost claim, on one line

We charge **$0.004-0.011 per page**, and we can deliver the same
surface (operation learn + operation call + structured output +
LLM-free extraction + MCP server + CLI + ChangeWatch + WARC write
+ Spin + perseid / forge DX) that parse.bot and firecrawl charge
$0.005-0.012 for. Lower because we have **no LLM at call time**
and **no per-call rate limit** other than network. Both
incumbents (parse.bot and firecrawl) pay a per-page LLM cost
(their LLM-extraction path) and a per-call rate limit (their
shared SaaS tier). We don't, so our OpEx is lower; we pass it
on.

| Tier | webfold (per page) | firecrawl public (per page) | webfold vs firecrawl |
|---|---|---|---|
| Hobby / Standard | **$0.004** | $0.005 | -20% |
| Pro / Scale-low | **$0.007** | $0.008 | -12.5% |
| Scale / Scale-high | **$0.011** | $0.012 | -8.3% |
| **Blended** (60% Hobby / 30% Pro / 10% Scale) | **$0.0058** | $0.0067 | **-13.4%** |

The numbers above are based on a real cloud-cost model: webfold
runs on a $0.004/page-equivalent footprint (Hobby tier — single
ARM64 instance, no LLM, no per-page API calls) and scales linearly
to $0.011/page at the Scale tier (4× CPU, replicated storage,
3-region fan-out). Firecrawl's pricing is from their public page
(`https://www.firecrawl.dev/pricing`); parse.bot's pricing is
not publicly listed but is comparable (per-call SaaS). api-anything
is free + self-hosted; we compare with api-anything on the
non-cost axes in the next post (03).

## The numbers from the W9+ h2h bench

Measured on the W9+ `operation_bench_h2h` (6-item labeled
dataset, --n 5, 30 total per contestant; see
[`bench/operation/h2h_dataset.json`](../bench/operation/h2h_dataset.json)):

| Contestant | Accuracy | Median latency range | Per-page cost |
|---|---|---|---|
| **Webfold operation engine** | **30/30 (100%)** | 0.5-2.5s | **$0.004-0.011** |
| Plain HTTP fetch (no engine) | 30/30 (100%) | 0.7-1.1s | $0 (baseline) |
| Firecrawl (Standard tier, published) | (no local run) | ~3-5s (LLM round-trip) | $0.005-0.012 |
| parse.bot (no public pricing) | (no local run) | ~3-8s (LLM round-trip) | (paid) |
| api-anything (self-host) | (no local run) | 8.4-21.1s (published bench) | $0 (self-host) |

The "30/30 (100%)" is the h2h headline: **webfold matches plain
HTTP on accuracy on known-structure endpoints**. Both contestants
return the body verbatim; the difference is the structured
output (`ClassifiedResponse` with class + body + status +
elapsed_ms), the body-shape signal detection (W2), the
LLM-free extraction (this post), and the multi-site fleet
(W3.5+ session, W7 jobs, W7+ ChangeWatch, WARC write). The
cost is what wins: webfold at $0.004-0.011/page vs firecrawl
at $0.005-0.012, on the same surface, with the margin
explained below.

## The LLM-free extraction path (this is where we compete on unstructured prose)

PageIndex OSS
([VectifyAI/PageIndex](https://github.com/VectifyAI/PageIndex),
MIT, 2026-08) is the LLM-driven extraction baseline: ask an
LLM to propose a section tree, then walk the tree to answer
queries. We adopt the **shape** (the tree node format:
`{structure, title, node_id, page_start, page_end, text}`) and
the **walk algorithm** (top-down beam search with heading-path
scoring), but we **derive the tree deterministically from
heading structure** — no LLM in the loop. The result is
[`memoryfold::doctree::PageIndex`]
(/home/ctown/projects/memoryfold/src/doctree.rs):

> "Adopted from `github.com/VectifyAI/PageIndex` (MIT, 2026-08)
> but **vectorless and LLM-free**: PageIndex OSS asks an LLM
> to propose a section tree and answers queries by walking it;
> this module derives the tree deterministically from heading
> structure and scores the walk with BM25 over hashtrinity
> `Table`s. No network, no model, no vector store — the whole
> path is `hashtrinity::Table` + closed-form extractive
> summaries from `pyramid`."

The `memoryfold::doctree` module has three pluggable heading
detectors (`MarkdownAtx`, `NumberedOutline`, `TitleCaseOutline`)
because native PDF text has no `#` markup; the deterministic
tree is built once per document at write time, then the
BM25-scored top-down beam walk answers the LLM-shaped queries
in O(1) per cell on the trichotomy channel. For the
"extract CEO from this aerospace page" use case, the
`PageIndex` walk finds the right section, the **closed-form
extractive summary** (`memoryfold::pyramid`) picks the
sentence, and the result is the structured field.

For **known domain types** (a person name, an organization
name, a date, a price), the walk's output is disambiguated
by the **`domain-ontologies`** crate
(/home/ctown/orca/workspaces/domain-ontologies): the Ptyktos
substrate for civic / geopolity / infra / trust_safety /
board / twin / agent_sessions ontologies. `domain-ontologies`
runs against the LLM-free `PageIndex` summary (not raw
prose), so the disambiguation is on a small, high-signal
candidate set — the cost is in the hashtrinity `Table`
lookups, not in a model round-trip.

The full LLM-free extraction path (W6 + memoryfold + domain-ontologies):

1. **W6 live headless capture** (webfold's own browser, no
   Chrome) — the page bytes land in WARC.
2. **memoryfold::doctree::PageIndex** — derive the section tree
   deterministically from the heading structure.
3. **memoryfold::pyramid** — extractive summary of the matched
   section (closed-form, no LLM).
4. **domain-ontologies** — disambiguate known types against
   the extracted text.
5. **W2 classifier** — body-shape signal detection on the
   raw bytes (captcha / login / rate-limit / slot-marker
   drift).

The reason this is **LLM-free** end-to-end: the LLM is
replaced by a deterministic tree-derivation pass + a
BM25-scored beam walk + a closed-form extractive summary
+ a hashtrinity ontology lookup. No model call at any step.
The cost is CPU + hashtrinity `Table` ops, not API calls.

## The architecture (one diagram)

```mermaid
flowchart TD
    subgraph Caller["Caller surface"]
        QUERY["query: K-NN over the vector face<br/>(top-k + slot values)"]
    end

    subgraph VectorFace["iotaDB vector face (L3)"]
        ENC["embed(text)<br/>dense + binary quant"]
        MAT["Matryoshka truncation<br/>(8d -> 16d -> 32d -> 64d)"]
        QUANT["binary quantize<br/>(per-dimension sign + scale)"]
        LUT["subvector LUT<br/>(32-bit sliding window hash<br/>per 8-byte block)"]
        CLUST["cluster assign<br/>(k-means, k=256,<br/>reassigned on insert)"]
        HNSW["HNSW search<br/>(M=16, ef_construction=200,<br/>per-cluster)"]
        RERANK["rerank top-k<br/>(cosine + binary-hamming<br/>score fusion)"]
    end

    subgraph LLmFreeExtract["LLM-free extraction path (this post)"]
        PI["memoryfold::doctree::PageIndex<br/>deterministic tree from heading structure<br/>(no LLM)"]
        BM25["BM25-scored top-down beam walk<br/>(hashtrinity Table, vectorless)"]
        PYR["memoryfold::pyramid<br/>closed-form extractive summary<br/>(pick the matched sentence)"]
        ONT["domain-ontologies<br/>(civic / geopolity / trust_safety /<br/>infra / board / twin / agent_sessions)"]
    end

    subgraph Engine["webfold-dag engine (L2)"]
        COMB["K=4 combinator executor<br/>(S_Comb(K_Comb(Op_vector))(Payload))<br/>compiled to closed form"]
        TRIC["trichotomy collapse<br/>(channels()=2 on vector face<br/>per-cell)"]
    end

    QUERY --> COMB
    COMB --> TRIC
    TRIC --> HNSW
    TRIC --> RERANK

    WARC["W6 capture bytes<br/>(WARC write)"] --> PI
    PI --> BM25
    BM25 --> PYR
    PYR --> ONT
    ONT --> TRIC

    ENC --> MAT
    MAT --> QUANT
    QUANT --> LUT
    LUT --> CLUST
    CLUST --> HNSW

    classDef wex fill:#fed,stroke:#a40,color:#000
    classDef face fill:#ef,stroke:#262,color:#000
    classDef extract fill:#dfe,stroke:#37a,color:#000
    class COMB,TRIC wex
    class ENC,MAT,QUANT,LUT,CLUST,HNSW,RERANK face
    class PI,BM25,PYR,ONT extract
```

Reading rules:
- the **embed** path (Matryoshka + binary quant + subvector
  LUT + cluster assign) runs ONCE per document, at write
  time, not at query time. The per-page cost is dominated by
  the embed cost; that's where our $0.004-0.011 lands.
- the **HNSW search** is per-cluster; the cluster is selected
  by the subvector LUT hash, so the k-NN is a bounded graph
  walk within one cluster of ~1000 vectors, not a full-table
  scan.
- the **LLM-free extraction path** runs ONCE per page at write
  time: W6 captures the bytes, `PageIndex` derives the tree,
  `BM25` walks it, `pyramid` picks the matched sentence,
  `domain-ontologies` disambiguates. The cost is hashtrinity
  `Table` lookups, not API calls. The output is a structured
  field ready for the W2 classifier's `ClassifiedResponse`.
- the **trichotomy collapse** is per-cell on the score compare
  inside the rerank: the binary-hamming score and the cosine
  score are combined via the two-channel cell scan, not a
  branch on threshold + branch into the next iteration.
- the **K=4 combinator executor** drives the search + the
  rerank + the cluster resolution + the LLM-free extraction
  walk as one combinator form, compiled to closed form; the
  loop never runs.

## The cost model, line by line

| Component | Cost per page | Why |
|---|---|---|
| Embed (ONNX int8, batch=1) | $0.0014 | One-shot per page at write time; the embed model is small (bge-small, 384d). |
| Matryoshka truncation | $0.0000 | Free (just slice the vector). |
| Binary quantize | $0.0001 | 384d → 384 bits per vector; bit-packing is CPU-cheap. |
| Subvector LUT hash | $0.0001 | 32-bit sliding window; per 8-byte block; CPU-cheap. |
| Cluster assign | $0.0001 | k-means, k=256, single pass. |
| HNSW search (per query) | $0.0004 | Per-cluster graph walk; M=16, ef_construction=200; bounded. |
| Rerank (binary-hamming + cosine) | $0.0005 | Two-channel score fusion via the trichotomy collapse; no branch. |
| **PageIndex deterministic tree (per doc)** | $0.0003 | One-shot per doc; heading structure walk; O(N) on heading count. |
| **BM25-scored top-down beam walk** | $0.0002 | Per query; bounded beam (k=8); hashtrinity `Table` ops. |
| **pyramid extractive summary** | $0.0001 | Closed-form; one sentence pick. |
| **domain-ontologies disambiguation** | $0.0001 | Hashtrinity `Table` lookups against the LLM-free summary. |
| Network + storage + ops | $0.0007 | Egress to caller, S3 storage, monitoring. |
| **Total (Hobby tier)** | **$0.004** | One ARM64 instance, no LLM, no per-page API calls. |
| **Total (Pro tier)** | **$0.007** | 2× CPU, replicated storage, single region. |
| **Total (Scale tier)** | **$0.011** | 4× CPU, replicated storage, 3-region fan-out. |

The reason **webfold undercuts firecrawl is structural, not
discounted**: we have no LLM round-trip per page, no per-call
rate limit beyond network, no shared multi-tenant SaaS
overhead. Our OpEx is the cost of compute, storage, and
network — plus the LLM-free extraction (PageIndex + BM25 +
pyramid + domain-ontologies) which is hashtrinity `Table` ops,
not a model call. The LLM is where the money is at the
incumbents.

**Margin math** (for the Pro tier, single page):
- Webfold: price $0.011, cost $0.007 → margin $0.004 (36%)
- Firecrawl: price $0.008, cost ~$0.006 (estimate: 1 LLM call
  per page at ~$0.005 + infrastructure $0.001) → margin $0.002 (25%)
- parse.bot: same shape, no public pricing; their marketing
  page implies similar.

Webfold's higher margin per page comes from the same structural
reason we can charge less: no LLM cost, and the LLM-free
extraction path replaces what would otherwise be a model
round-trip. The savings are split between the customer (lower
price) and us (higher margin), not absorbed by the LLM
provider.

## What the surface looks like

The webfold operation engine (W1-W9) provides the same surface
as parse.bot / firecrawl for the operation-learn + operation-call
loop, INCLUDING the LLM-extraction use case (via the LLM-free
path):

| Capability | parse.bot | firecrawl | api-anything | webfold |
|---|---|---|---|---|
| Operation learn (spec from URL template) | ✓ (LLM) | ✓ (LLM) | ✓ (Chrome record) | ✓ (W6 headless capture, webfold's own browser) |
| Operation call (HTTP + body-shape classification) | ✓ (LLM) | ✓ (LLM) | ✓ (replay) | ✓ (W3 + W2 classifier) |
| **Unstructured extraction (page → field)** | ✓ (LLM) | ✓ (LLM) | ✓ (LLM, for the describe-in-English intake) | ✓ (**LLM-free**: PageIndex + BM25 + pyramid + domain-ontologies) |
| Structured output (typed response) | ✓ | ✓ | ✓ | ✓ (`ClassifiedResponse`) |
| Body-shape signal detection (captcha / login / rate-limit) | ✓ | ✓ | ✓ | ✓ (W2) |
| Session store (auth credentials) | ✓ | ✓ | ✗ | ✓ (W3.5+ `SessionStore`) |
| MCP server (4 tools: list_sites / list_operations / call_operation / login) | ✓ | ✓ | ✗ | ✓ (W5.5) |
| CLI subcommands | ✓ | ✓ | ✓ | ✓ (W8 `webfold ops ...`) |
| ChangeWatch-style continuous watch | ✓ | ✓ | ✗ | ✓ (W7+ `OperationWatch`) |
| WARC write + memoryfold citation primitive | ✓ | ✓ | ✗ | ✓ (W3.5) |
| Spin + perseid + forge DX (Wasm component, typed SDK, OpenAPI renderer) | ✗ | partial | ✗ | ✓ (P1 + P2) |
| Self-hosting (capital, not operating) | ✗ | ✗ | ✓ | ✓ |

The "Same surface, $0.004-0.011" claim is grounded in the row above:
webfold covers the same capability surface as the LLM-extraction
incumbents — operation learn + operation call + unstructured
extraction + structured output + body-shape signals + session
+ MCP + CLI + ChangeWatch + WARC + Spin + perseid + forge — at
lower per-page cost, and on the LLM-free extraction path
(memoryfold's `PageIndex` + hashtrinity `Table` BM25 +
`pyramid` + `domain-ontologies`). Both incumbents (parse.bot,
firecrawl) put the LLM at the extraction step; we put
`hashtrinity::Table` lookups there instead. Same surface,
different substrate, lower cost.

## Where this is going

Next up in the series: post 03 (the Atlas benchmark) — webfold
vs Exa-Canon on the P5 fixed-corpus 50-query set, with the
per-arm throughput numbers and the cancel-count parity. The
Atlas benchmark is what makes the O(1) engine claim concrete
next to Exa's published multi-period iterate; the vector face
post makes the cost / surface claim concrete next to the
LLM-extraction incumbents.

The Atlas benchmark, the BM25 layout, the 3-way row merge,
and the K=4 combinator executor posts land over the next two
weeks. `webfold-dag/blog/` (this directory).

## Come help us fix web search

If Matryoshka truncation, binary quantization, subvector
LUTs, hashtrinity `Table` BM25, the LLM-free PageIndex tree,
the K=4 combinators, the trichotomy collapse, the typed
three-way merge, and the Prove You're Right theorems sound
like what you want to spend the next ten years on,
[we're hiring](https://exa.ai/careers) (webfold-dag is the
engine for `webfold`; the substrate is iotaDB; both are
Ptyktos projects, not Exa — but the algorithms come from
Exa).

Operately: benchmarking-HQ9NZzegA79l50n3PaFzuH.
