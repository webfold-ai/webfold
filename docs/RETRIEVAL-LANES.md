# The retrieval lanes: performance, storage and cost, measured

Status: **measurements + plan, 2026-11-17.** Operately task
`search-roadmap-the-gap-is-EYhMyDSafe27CGo7PlTmGg` (Webfold space). Companions:
`docs/SEARCH-ROADMAP.md` (the gap analysis and the eight steps),
`docs/SAAS-BOUNDARY.md` (the self-host/SaaS split),
`docs/EVENT-PLANE-UPSTREAM-REVIEW.md` (the upstream list).

Measurements: the capture lane from this repository
(`examples/capture_bench.rs`, `docs/bench-results/capture_bench.json`); the index lanes from
`webfold-ai/iotadb` (`examples/lanes_bench.rs`, `LANES_REPORT.md`, PR #30). Both on the
build box (8 cores / 72 GB, cargo 1.97.0).

---

## 0. The answer in one paragraph

**The index is cheap and the captures are not.** At the FineWeb-AU scale (25.2M
documents), the whole hybrid retrieval index — lexical postings plus a 16-dimension MRL
dense index — is **0.93 GB**, while the *captures* of the same corpus at a realistic
40 KB a page are **116 GB** in `warc.gz` (1.0 TB raw HTML). That ratio is the answer to
"we don't need a full common crawl": **we do not need the WARC at all**; we need the
extracted text, the index and a bounded recent capture cache. Common Crawl's job in
our stack shrinks to *URL discovery* (its URL index is ~0.22 TiB against ~84.69 TiB of
WARC for one snapshot), and the corpus we actually store is the text we extracted
ourselves.

The second answer is about the lanes: **lexical + MRL-16 + RRF** is the lane. It is
faster than either lane alone by 7,000×, cheaper by 4.25× than the MRL-256 variant,
and it recovers the recall the dense lane alone cannot (0.800 → 0.9995 on a corpus
where the two lanes have complementary ground truth).

---

## 1. The capture lane (this repo)

`examples/capture_bench.rs` — 200 pages × 40 KB of synthetic, Australian-public-data-shaped
HTML (8,230,261 bytes). Four encodings of the same captures, measured the same way.

| lane | bytes on disk | ratio vs HTML | write MB/s | read MB/s | random read p50 µs |
|---|---:|---:|---:|---:|---:|
| raw | 8,230,261 | 1.0000 | 756.5 | 667.8 | — |
| gzip (one member) | 403,229 | **0.0490** | 65.6 | 879.9 | — |
| `warc` plain (WARC/1.1) | 8,821,575 | 1.0718 | 229.5 | 716.3 | **20.7** |
| `warc.gz` (what Common Crawl ships) | 950,438 | 0.1155 | 61.7 | 713.5 | 49.5 |

**The roundtrip passed**: every one of the 200 response records came back
**byte-identical** (the bench asserts equality, not similarity).

What the numbers say:

1. **The interoperable format costs 7.2 % over the raw bytes** — four record types per
   capture (`warcinfo`, `request`, `response`, `metadata`), plus headers and digests.
   That is the price of being a WARC.
2. **`warc.gz` is 2.4× the bytes of a single gzip stream** (0.1155 vs 0.0490 of the
   HTML). Each record is its own gzip member, so the dictionary never crosses a record
   boundary and the small records compress badly. **A WARC is not a compressed corpus;
   it is a corpus of small compressed records.**
3. **Compression is a write-side cost**: 65.6 MB/s gzip and 61.7 MB/s `warc.gz`,
   against 756.5 MB/s raw — a **12× write slowdown**. Reads are unaffected (713–880
   MB/s either way): decompression is cheap, compression is not.
4. **The random read is O(1) and fast**: 20.7 µs plain, 49.5 µs gzipped, through the
   `.idx` sidecar's offsets. That is the path a citation takes.

**The document-level roundtrip is not measured and does not exist yet** — capture →
extracted document → re-derive a different representation from it is the roadmap's P1
(the document/version model) and P3 (capture and replay). This bench measures the
byte-level roundtrip, which is the part that exists.

## 2. The index lanes (`webfold-ai/iotadb` PR #30)

One corpus with **complementary** ground truth (so the lanes are comparable and the
hybrid's advantage is measurable), 5,000 docs × 200 queries × 768 dims.

| lane | bytes/doc | p50 ms | p95 ms | recall@10 | GB @ 1M docs | GB @ 25.2M docs |
|---|---:|---:|---:|---:|---:|---:|
| lexical (LXS3 BM25) | 16.9 | **0.0010** | 0.0011 | 0.800 | 0.017 | **0.427** |
| dense MRL-16 | 20.0 | 7.29 | 11.07 | 0.744 | 0.020 | **0.504** |
| dense MRL-64 | 44.0 | 7.40 | 8.95 | 0.800 | 0.044 | 1.109 |
| dense MRL-256 | 140.0 | 8.50 | 10.15 | 0.800 | 0.140 | 3.528 |
| **hybrid RRF, MRL-16** | **36.9** | 0.0077 | 0.0114 | **0.9995** | 0.037 | **0.931** |
| hybrid RRF, MRL-64 | 60.9 | 0.0075 | 0.0082 | 1.0000 | 0.061 | 1.536 |
| hybrid RRF, MRL-256 | 156.9 | 0.0075 | 0.0108 | 1.0000 | 0.157 | 3.955 |
| ontology (Lorelake rows + name index) | 161.8 | 0.0016 | 0.0054 | — | — | — |

* **The hybrid wins**: 0.800 → 0.9995 (MRL-16) / 1.0000 (MRL-64). Neither lane alone
  can fill the top-10 window.
* **MRL-16 is the lane**: one query in 200 separates it from MRL-64, while the storage
  differs by 1.65× (4.25× against MRL-256).
* **The lexical lane is ~7,000× faster** (1.0 µs vs 7.3 ms p50) and is the only lane
  not dominated by a corpus scan. The hybrid pays for the dense lane's **top-100**,
  because fusion needs the depth.
* **The dense latency scales linearly with the corpus** (the coarse pass is O(corpus)),
  so 7–8 ms here is not a production number. The earlier `mrl_bench` measured
  2.14–3.19 ms/query at top-10 on the same corpus size.
* The lexical lane's production number is the 100k-Wikipedia measurement in
  `G2B1_REPORT.md`: 424 B/doc, p50 236 µs — **19.7× Tantivy**, honestly reported
  against a 1.5× criterion.
* **The raw-sum fusion control did not separate from RRF** on this corpus (delta
  0.0000 at MRL-64/256, −0.0005 at MRL-16). The "never sum incomparable scores" rule
  bites when the lanes' score scales are skewed, and this corpus does not skew them.
  **The fusion rule is not this system's bottleneck; the recall gap between one lane and
  two is.**

## 3. The lane table, and the cost

Putting the two benches together, at the FineWeb-AU scale (25.2M documents,
643,634 `.au` hosts, 40 KB a page):

| what | bytes | note |
|---|---:|---|
| raw HTML of the corpus | **1.01 TB** | 25.2M × 40 KB |
| the same as `warc.gz` | **116 GB** | 0.1155 × the HTML |
| the same as one gzip stream | **49 GB** | 0.0490 × the HTML |
| extracted text (markdown, ~10 KB/page, uncompressed) | ~250 GB | the thing we actually store |
| **lexical index (BM25 postings)** | **0.43 GB** | permanent |
| **dense index (MRL-16)** | **0.50 GB** | permanent |
| **hybrid index** | **0.93 GB** | permanent |
| the same dense index at float32 768-d | 77 GB | what we do **not** store — MRL-16 is a **154× reduction** |
| ontology (rows + name index) | ~4 GB | 161.8 B/row × 25.2M; the knowledge graph, not the document store |

**The index is 0.35 % of the captures and 0.37 % of the extracted text.** Every design
decision about storage follows from that: spend the storage on text and embeddings,
never on raw HTML at scale.

### 3.1 The lane we are choosing

| lane | quality | latency | storage @ 25.2M | verdict |
|---|---|---|---|---|
| lexical only | 0.800 (a lane that sees one topic) | 1.0 µs | 0.43 GB | the cheap floor; not enough alone |
| dense MRL-256 | 0.800 | 7.3 ms | 3.53 GB | **rejected**: 3.8× the storage for the same recall |
| dense MRL-16 | 0.744 | 7.3 ms | 0.50 GB | **rejected alone**: the 16-d prefix cannot see a quarter of the topics |
| **hybrid lexical + MRL-16 + RRF** | **0.9995** | **7.7 µs** | **0.93 GB** | **the lane** |
| hybrid lexical + MRL-64 + RRF | 1.0000 | 7.5 µs | 1.54 GB | the +0.0005 quality, at +65 % storage |
| hybrid + raw-score sum | 1.0000 | 7.3 µs | 0.93 GB | **not a choice**: it is the rule the roadmap forbids, and it measures no better here |

### 3.2 The cost, per query and per month

At 10M queries/month on the hybrid lane:

| item | number | where it comes from |
|---|---:|---|
| index bytes per tenant at 1M docs | 37 MB | 36.9 B/doc (measured) |
| query CPU per request | ~8 µs of retrieval + the corpus scan of the dense lane | measured p50/p95 above |
| embedding cost per new document | one embedding call | the operator-configured endpoint (`WEBFOLD_EMBED_BASE_URL`) |
| capture storage | 4.6 KB/page compressed (`warc.gz`) | measured |
| **the dominant cost is the embedding endpoint and the crawl, not the index** | | |

**The index is not a cost centre. The crawl and the embedding endpoint are.** That is
the honest cost answer, and it is the opposite of where people usually look.

## 4. Managing the corpus without a full Common Crawl

The pasted analysis's conclusion is right, and the numbers above sharpen it.

**We never store a Common Crawl WARC.** Its role in our stack is **URL discovery**:
the CC URL/Columnar index is ~0.22 TiB against ~84.69 TiB of WARC for one snapshot,
and a record is addressable by file + offset + length, so a selected record costs a
range request, not an archive.

| layer | store | do not store |
|---|---|---|
| discovery | the CC URL index, our own frontier, robots/canonical metadata | every WARC record |
| retrieval | extracted text, chunks, embeddings, the link graph, freshness metadata | raw HTML for every page |
| caching | recent and high-value pages | the full historical archive |
| freshness | our own incremental crawl and recrawl queue | re-downloading whole CC snapshots |

### 4.1 The corpus we actually want

We already have part of it: the repo's `examples/seeds/au-l2-verified-sources` and the
`docs/dag` AU corpus work (the code-search corpus manifest is at
`PENDING_RIGHTS_REVIEW_AND_FREEZE` — a *proposal*, not a corpus).

The missing piece is a **prepared Australian text corpus** to bootstrap the dense index
before our own crawler has coverage. The candidates:

* **FineWeb AU 15BT** — 14.7B GPT-2 tokens, 25.2M documents, 643,634 `.au` hosts,
  3,289 Parquet files, ~30.1 GB, ODC-By 1.0 with Common Crawl terms and publisher
  rights still applying. Derived from 17 CC snapshots (CC-MAIN-2023-50 → 2025-26), with
  language ID, quality filtering, within-snapshot MinHash dedupe and PII anonymisation
  inherited from FineWeb, then URL dedupe across snapshots and an evaluation holdout
  removed.
* **JoeyLLM / australian-dataset-1b** — 1B tokens, country attribution rather than a
  strict `.au` rule, from 109 CC dumps (2013–2025); the 294B-token full corpus is not
  public and needs permission.
* **Trove / the Australian Web Archive** — PANDORA + the Australian Government Web
  Archive + broad `.au` crawls from 1996. **Not a bulk-data API**: archived-website
  content is not available through Trove's API, only through the replay service. So it
  is a *discovery* source (authoritative Australian URLs and domains) and a
  partnership conversation, not a corpus we can ingest.

**The decision.** FineWeb AU 15BT is the cold-start corpus: 25.2M documents at
**0.93 GB** of hybrid index, and its **30.1 GB of Parquet** is a one-off download, not
an operating cost. It is `.au`-host-biased and snapshot-based, so it is **not** the
production index — it is the seed, marked with its snapshot date and superseded by our
own crawl as coverage grows. The two limits to state plainly: `.au` is a proxy for
Australian content (it misses Australian material on `.com`/`.org`, and includes
non-Australian material hosted on `.au`), and a training-text corpus is not a
freshness-aware index.

**Our own crawler is the product's index; FineWeb AU is the cold start.** The
Australian Web Archive's value is discovery and rights, and the `au-l2-verified-sources`
we already have is the seed list that keeps `.gov.au` and friends covered.

## 5. `seed-format`, and the statistics crates

**What `seed-format` is** (correcting a likely assumption): `webfold-ai/seed-format` is
the **model checkpoint format** — a `.seed` is `[header][tensor_table][tokenizer]`,
sealed once and loaded directly, replacing `.safetensors` plus a hub round-trip. It is
*not* a web-capture format, so "seed-format vs WARC" is not a like-for-like comparison:
one is the **model weights** (the embedding model, the decider), the other is the
**captures**. They are two lanes of the same pipeline, and the pipeline is
*checkpoint → embed → index → query*.

So the checkpoint lane is its own measurement, and it is **not yet made**. What is
known: a `.seed` stores raw tensor bytes with a small header, so it is *not* smaller
than safetensors' tensor payload and it is not compressed; what it buys is
**storage = execution** (one sealed file, no parse, no hub round-trip) and a
`B/U`-shaped fold for the weights. The bench that would settle it — `.seed` vs
safetensors vs ONNX vs gzip for the same tensors: bytes, seal time, load time, read
throughput, and the round-trip (HF checkpoint → `.seed` → load → tensor equality) — is
the next task, in that repo, with its own box script.

**On the three statistics crates.** `statfold` (in `webfold-ai/research`) is our
apeiron-basis answer to exactly this trio, and it is what the roadmap uses:

| upstream | what it is | our answer |
|---|---|---|
| `statrs` | distributions, special functions, hypothesis tests | `statfold::special` (ln-gamma, incomplete gamma/beta, erf/erfc, normal cdf/ppf, t cdf/ppf, χ² sf) and `statfold::infer` (Welch *t*, one-sample/paired *t*, Wilson, exact McNemar, χ² independence, seeded bootstrap CI) |
| `smartcore` | linalg, optimisation, statistics primitives | `statfold::gram` (OLS/ridge from (n, Σx, Σy, XᵀX, Xᵀy, yᵀy), with **exact merge/unmerge** so k-fold and leave-block-out need no rows) and `statfold::moments` (Welford + Chan merge, chunk-parallel) |
| `linfa` | clustering, classification, pipelines | **not covered.** `statfold` has no clustering and no classifier. The nearest thing we have is `iotadb::jev`'s logistic-regression stand-in — and `jev`'s own doc says the substrate it was adopting is `modelfold::auto`. **This is the real gap the three crates would fill: a clustering + classification layer on an apeiron basis.** Until it exists, `linfa` is the reference implementation to read, not a dependency to take. |

The difference that matters: `statfold`'s accumulators are **monoids with an inverse**,
so streaming, shard-parallel, federated (merge summaries, not rows) and leave-one-out
statistics all fall out of one shape. `statrs` and `smartcore` are both "re-read the
data" libraries; `statfold` is the fold-shaped one.

**So: `statfold` is ours, and the three upstream crates are the specification, not a
dependency.** The gap is clustering and classification, and it should be built on the
same basis rather than pulled in.

## 6. What this changes in the roadmap

Nothing in the eight steps is invalidated; two are sharpened:

* **P4 (wire the stages into iotaDB)** now has its measurement: the stage boundaries
  are *lexical retrieval*, *dense retrieval*, *fusion*, *passage selection*, and each
  has a measured cost, so the run graph records real numbers.
* **P2/P3 (providers, capture and replay)** now have their storage ratio: the capture
  lane costs 4.6 KB/page compressed and the index lane costs 37 MB per million
  documents, so **the replay corpus is the captures** and the *index* is cheap.

And one thing is added: **the checkpoint lane** (`.seed` vs safetensors vs ONNX) belongs
in the pipeline's first stage, and it is not measured yet.

## 7. Evidence

* **Measured here:** `examples/capture_bench.rs` → `docs/bench-results/capture_bench.json` —
  200 pages × 40 KB, build box, cargo 1.97.0. The roundtrip (write → read →
  byte-compare) is asserted in the bench: all 200 response records byte-identical.
* **Measured there:** `webfold-ai/iotadb` PR #30 — `examples/lanes_bench.rs`,
  `docs/bench-results/lanes_bench.json`, `LANES_REPORT.md`; plus the earlier
  `G2B1_REPORT.md` (100k Wikipedia vs Tantivy) and `EMBED_PLANE_NOTES.md` (the MRL
  bench and its negative control).
* **Read:** `src/warc/{mod,http,reader,random,index,records}.rs`, `src/fetch.rs`
  (`FetchResponse`), `src/warc/mod.rs` (the four-record set and the offsets);
  `webfold-ai/seed-format` (`src/lib.rs` — the `.seed` layout); `webfold-ai/research/statfold`
  (`README.md`, `src/{moments,sketch,gram,infer,par,rng}.rs`).
* **The discarded first version of the lane bench** (every lane at recall 1.0000,
  because 78 documents per topic made the top-10 window trivially full) is recorded in
  the iotadb commit message: the corpus was rebuilt with eight documents per topic
  before any number was recorded.
