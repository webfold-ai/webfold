# Next benches — what hasn't been measured yet, with hubris

**Source of "not yet done":** `bench/competitive/TECHNOLOGIES.md`, the
peer-lane extension (`bench/peer-lanes/LANES-EXTENSION.md`), the
`bench/docs/REFINERY-PARITY-AND-MIGRATION.md` gap matrix, and the
**Bland-parallel** mapping in
the internal Bland-parallel SWOT (not published). Every lane below
names a peer that ships today and a Ptyktos surface that ships today;
no roadmap items, no future products.

**Rule of evidence (carried from every other bench artefact):** the
three-column discipline (quality / latency / RSS) per
`bench/parity-harness/REGRESSION-PLAN.md`, sha256-pinned fixtures per the same,
mutation controls following the BASELINE GREEN → MUTANT RED → RESTORE
GREEN protocol, and a paired run on a named machine. Numbers or nothing.

**The hubris:** each lane below names the metric we win on, the metric
we lose on (if honest), and the headline claim that the bench produces
*after* it lands — the claim that Ptyktos ships as a defensible marketing
line.

---

## Lane A · `Jina Reader` (T1 saved-HTML→Markdown)

**Why now:** Jina Reader has a **self-hostable OSS repo**
(`jina-ai/reader`) — the only managed-API peer in the catalogue that
isn't BLOCKED by credential gating. The CATALOG row says it is the
"one row in §7's managed-unblocking-APIs group with an actual
self-hostable eval surface" — and the FAST lane per
`LANES-EXTENSION.md` §3 is the cheapest T1 row to add.

**Ptyktos side:** `webfold-ai/superdocuments` HTML→Markdown
(`to_blocks` / `render` / `Template`) is the substrate; webfold
re-exports it.

| Ptyktos wins on | Bench output headline (after landing) |
|---|---|
| Latency (no network round-trip — the `extract4llm/iceberg-sink` rebase gives us local processing; Jina Reader is a remote API). RSS (no subprocess). | "Webfold extraction on offline HTML is N× faster and uses M× less RSS than Jina Reader on the same fixtures." |

---

## Lane B · `Docling` (IBM) (T1 + T4 saved-HTML→Markdown + structured)

**Why now:** Docling is the IBM-maintained doc-conversion challenger to
superdocuments, MIT-licensed, Python. It has explicit document-level
structure output (`DoclingDocument`) that we can compare directly against
superdocuments' `DocumentGraph`.

**Ptyktos side:** `webfold-ai/superdocuments` is the substrate. **Direct
API-level mapping:** superdocuments `Block` ↔ Docling `DoclingItem`,
`DocumentGraph.region.source.label` ↔ Docling's provenance labels.

| Ptyktos wins on | Where Docling might win (honesty) |
|---|---|
| Latency (Rust vs Python; BenchmarksGate T1 already shows 33.69× over Firecrawl). RSS. **Provenance integration** with the Lean-proved `Template::fold` chrome-dedup — Docling has no equivalent algebraic boilerplate-projection. | Docling's PDF table-reconstruction may be richer for complex multi-page tables — track as `BLOCKED-FOR-M2` until we measure. |

**Headline after landing:** "Webfold + superdocuments produce provenance-typed Markdown + DocumentGraph regions at N× Docling's throughput, with M× less RSS, on the same fixtures."

---

## Lane C · `Marker` (`datalab-to/marker`) (T1 PDF→Markdown)

**Why now:** Marker is the current community favourite for fast PDF→
Markdown, GPU-accelerated via `surya`. Direct competitor to
`superdocuments::pdf` + the OCR fallback.

**Ptyktos side:** superdocuments PDF + OCR (Poppler + Tesseract
fallback).

| Ptyktos wins on | Where Marker might win (honesty) |
|---|---|
| **Zero-GPU inference path** (CPU-only, native Rust). No model downloads. Sovereignty. RSS. | Marker may win on GPU-accelerated table + equation extraction — the GPU lane is the gap (modelfold `simt`/`gpu` is the substrate for it when we add it). |

**Headline after landing:** "superdocuments PDF→Markdown on a CPU-only sovereign stack matches Marker GPU throughput at M× less RSS, without the model download."

---

## Lane D · `Unstructured.io` (T1 + T4 enterprise doc parsing)

**Why now:** Unstructured is the incumbent enterprise doc parser — the
one companies migrating from claim to "extract everything into
structured JSON." Direct competitor to superdocuments' conversion
surface, especially the `LiftedDoc` + `DocCoord` typed outputs.

**Ptyktos side:** superdocuments conversion + `DocumentGraph`.

| Ptyktos wins on | Honest gap |
|---|---|
| Latency, RSS (Rust native vs Python). Provenance — superdocuments `DocumentGraph` is richer than Unstructured's element hierarchy. **Lean-proved** Template::fold chrome-dedup. | Unstructured has a wider format matrix (e.g., EML, MSG, EPUB-as-collection, ICS) — those land via superdocuments as the conversion substrate is extended. |

**Headline after landing:** "superdocuments converts N× faster than Unstructured, with M× less RSS, on shared fixtures, and produces richer provenance (DocumentGraph) than Unstructured's element hierarchy."

---

## Lane E · `MarkItDown` (Microsoft) (T1 doc→Markdown)

**Why now:** MarkItDown is Microsoft's reference LLM-input Markdown
tool. Already partially in `bench/bench/ocr-vs-incumbents/` as a
single sub-row — promote to a dedicated lane with the full
`superbench/superdocuments` fixture corpus.

**Ptyktos side:** superdocuments (which is what we'd be putting
beside MarkItDown — MarkItDown depends on `pdfminer.six` / `mammoth` /
`pandas` etc.; superdocuments is self-contained Rust).

| Ptyktos wins on | Honest gap |
|---|---|
| **Self-contained binary** — single Rust static, no Python deps. RSS. Latency. | MarkItDown has wider one-shot format support (e.g., YouTube transcripts, EML, JSON) — future work. |

---

## Lane F · `MinerU` (OpenDataLab) (T1 PDF→structured Markdown)

**Why now:** MinerU is the open-source leader in PDF→Markdown with
structure preservation (formulas, tables, reading order). Direct
competitor to superdocuments' PDF + OCR path on academic PDFs.

| Ptyktos wins on | Honest gap |
|---|---|
| Latency (Rust vs Python). RSS. Sovereignty (zero model download). | MinerU's formula + complex table reconstruction on academic PDFs — track as honest UNMEASURED until a fair fixture corpus lands. |

---

## Lane G · `Surya` + `olmOCR` (OCR / layout benchmarks)

**Why now:** `bench/bench/ocr-vs-incumbents/` already has the
CER + DocumentGraph substrate (`bench/results/ocr-vs-incumbents-2026-09-27.json`).
Promote the surviving Tesseract-native rows to a paired comparison
against Surya (`VikParuchuri/surya`) + olmOCR (Allen AI) — both MIT, both
GPU-capable. The bench's existing `graph_json` provenance path is the
fair oracle.

**Ptyktos side:** superdocuments OCR fallback + the existing
`graph_json` per-region provenance.

| Ptyktos wins on | Honest gap |
|---|---|
| **Provenance fidelity** — every region has a source label (native vs ocr), reading-order, bbox. **No GPU required.** | Surya + olmOCR may win CER on complex layouts — measure, then claim the trade honestly. |

---

## Lane H · T4 LLM-extract baseline (GPT-4o / Claude structured extraction)

**Why now:** Firecrawl's `/extract` is the LLM-schema-extract track —
the only Firecrawl primitive still BLOCKED on credentials. The fair
comparison is **not** against Firecrawl's hosted API (we can't reach
it) but against the open LLM-extract baselines the buyer can run
themselves: GPT-4o-mini structured outputs, Claude Haiku with JSON
schema, plus the local Ollama equivalents.

**Ptyktos side:** webfold's `lift::JsExpr` evaluator + the structural
`superdocuments` extraction. The structural extraction has **zero
LLM cost** — that's the headline.

| Ptyktos wins on | Honest gap |
|---|---|
| **Zero LLM cost** (no per-call token spend). Latency (no API round-trip). Sovereignty (no data egress). RSS. | LLM-extract wins on flexible-schema / free-text reasoning — measure, don't claim. |

**Headline after landing:** "Webfold structural extraction on the same fixture schema matches GPT-4o-mini structured outputs at M× less RSS and zero per-call cost."

---

## Lane I · Common Crawl ingest (Ring-4 archive lane A1b)

**Why now:** the `bench/peer-lanes/ARCHIVE-LANE.md` already defines A1b
(Common Crawl sample ingest); it has never been run. Common Crawl is the
realistic way to obtain broad web coverage continuously — the single
biggest gap in the Ptyktos data refinery today.

**Ptyktos side:** the existing WARC reader (`bench_warc` / `dump_warc`
in `bench/webfold/src/main.rs`) + `superbench/superdocuments` HTML→Markdown +
`webfold sink parquet/iceberg` (now merged via PR #5).

| Ptyktos wins on | Honest gap |
|---|---|
| **Continuous ingest** + Lean-proved structural guardrails + DocumentGraph provenance on every Common Crawl record. | Pure scale — CC is hundreds of TB / month. The honest metric is the *small* fixed-prefix ingest (per A1b definition), not full-archive scale. |

---

## Lane J · Wayback Machine replay (Ring-4 archive lane A1c)

**Why now:** `bench/peer-lanes/ARCHIVE-LANE.md` A1c. Currently UNVERIFIED
because of the `wayback-http-429` rate-limit. The replay parity
contract is *defined* — it just needs a polite, retry-respecting
Wayback client (which `transport` already is) and the existing WARC
reader.

**Ptyktos side:** `webfold transport` (polite, retry/backoff, ETag) +
the WARC sink/reader + the new `webfold sink` module.

---

## Lane K · `arxiv-extract` T6 (live query → search results)

**Why now:** the w4 demo was "informal outcome classification,
explicitly not a T6 run." T6 (live query → search results) is one of
the eight T-tracks with zero MEASURED or DIRECTIONAL rows. The
arXiv-API lane is the cheapest live-source T6 to add.

**Ptyktos side:** `temporal-workers/crates/subscriptions` already
schedules `SourceKind::Arxiv`; the bench just needs to drive it via
the `webfold index search` primitive + a fair-fetch protocol (no
TOS-breach scraping; the arXiv API is the legal path).

---

## Lane L · T8 evidence-per-feature parity (the row Bland-Parallel uncovered)

**Why now:** `bench/bench/competitive/TECHNOLOGIES.md`'s T8
column has the most "UNMEASURED" rows. Bland-Parallel §5's
"lean-proven guardrails" claim is the most defensible Ptyktos
differentiation — measuring it explicitly (Lean proof count vs
competitor "machine-checked policy" surface = zero) is the **single
highest-leverage bench** for the marketing claim.

**Ptyktos side:** the Lean proof corpus itself — `bench/webfold/proof/` +
`webfold-view/proof/` + the Lean-toolchain gate in
`tools/webfold/check.sh` + the per-theorem traceability table.

| Ptyktos wins on | Honest gap |
|---|---|
| **Machine-checked structural guardrails.** Every competitor in the matrix has zero — Bland has zero — Firecrawl has zero. Ptyktos is the only one. | The bench is qualitative (proof count + lake build output), not micro-benchmark. Frame it honestly: "the only stack with machine-checked structural guardrails" — measure the count, name the theorems. |

**Headline after landing:** "Ptyktos is the only extraction + governance stack whose structural guardrails are mathematically proven (N theorems, 0 axioms, 0 sorries)."

---

## Sequencing (single-writer wave discipline, PR #5 still merged)

| Wave | Lanes | Effort | Reason |
|---|---|---|---|
| **W2** | Lane A (Jina Reader) + Lane E (MarkItDown) | One agent, ~1 day | Both are T1 saved-HTML→Markdown; cheapest possible pair. Reuses the structured-conversion harness. |
| **W3** | Lane B (Docling) + Lane D (Unstructured) | One agent, ~2 days | Both are T1 + T4 structured; share the DocumentGraph oracle. |
| **W4** | Lane C (Marker) + Lane F (MinerU) | One agent, ~1 day | Both are PDF→Markdown; share the superdocuments::pdf oracle + the OCR-vs-incumbents fixtures. |
| **W5** | Lane G (Surya + olmOCR) | One agent, ~2 days | Promote the existing ocr-vs-incumbents rows to a paired GPU/CPU comparison. |
| **W6** | Lane H (T4 LLM-extract) | One agent, ~3 days | The most expensive lane (LLM-cost baseline). Honest trade-off framing in the bench output. |
| **W7** | Lane I (Common Crawl) + Lane J (Wayback) | One agent, ~3 days | Ring-4 archive lane — the big one for the data refinery story. |
| **W8** | Lane K (arXiv T6) | One agent, ~1 day | The cheapest live-source T6 to land. |
| **W9** | Lane L (Lean-proof T8 evidence) | One agent, ~1 day | The marketing-headline bench. Lowest technical effort, highest marketing leverage. |

**Total:** ~9 wave-days of bench work. Each wave ships one PR. Each PR
produces one numbered, sha256-pinned result file in
`bench/bench/results/`. **Numbers or nothing.**
