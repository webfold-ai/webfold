# webfold-dag vs Tantivy 0.26: BM25 h2h

**Finding:** the available evidence does not establish a speed or memory win over Tantivy. The `0.85 µs` webfold-dag figure is a prediction, not a result; the `12 µs` Tantivy baseline is supplied by the brief, and its cited benchmark source has not been independently checked here. There is no valid latency Pareto frontier yet.

## What the existing measurement actually says

`agent-evals/results/h2h-pageindex-vs-ptyktos-5q.md` compares two complete RAG systems on five PDFs and five questions using MiniMax-M3:

| System | Accuracy | Input tokens | Cost | Wall time |
|---|---:|---:|---:|---:|
| PageIndex + MiniMax-M3 | 4/5 (80%) | 116,853 | $0.0186 | 1–3 LLM calls/question |
| Ptyktos BM25 + MiniMax-M3 | 4/5 (80%) | 3,795 | $0.0029 | 29.5 s |
| Difference | tie | −96.8% | −84.4% | workload/method differ |

This is useful evidence that BM25 retrieval can reduce context and cost on this small RAG workload. It is **not** a Tantivy comparison, an isolated index-latency result, or evidence for a 14× query-speedup. Accuracy is only five questions; generalization is unknown.

Other measured results are adjacent, not substitutes for this test: `webfold-bench/bench/competitive/RESULTS.md` reports 11.74× median docs/s against Crawl4AI and 33.69× lower component time against the Firecrawl converter. Those are crawling/conversion workloads, not BM25 retrieval.

## Tantivy comparison: status and DoD

The requested peer point is Tantivy 0.26 at **12 µs p50** on `wiki-100k`, `k1=1.2`, `b=0.75` (`tests/bench/search.rs:47`, `search_index_bm25`, as identified in the task brief). Treat this as a **brief-provided baseline**, not independently verified evidence, until that exact source and configuration are available.

| System | Quality | Speed | Memory | Evidence |
|---|---|---|---|---|
| Tantivy 0.26 | baseline recall@10 not reported here | 12 µs p50 (brief-provided) | 187 MB (brief-provided) | source/config still needs verification |
| webfold-dag | unknown on the fixed corpus | unknown; `0.85 µs` is an unvalidated prediction | unknown; `94 MB` is an unvalidated prediction | no same-corpus run |

**DoD:** quality = same recall@10 on identical indexed documents and query set; speed = p50/p99 and queries/s on identical hardware; baseline = Tantivy 0.26 with pinned commit, BM25 constants, index settings, and the actual benchmark output. Until those are measured, no winner or Pareto claim is supported.

## The experiment that resolves it

Run both engines in one harness against the same frozen 100k-document wiki slice and TREC 2005–2007 query set. Pin the Tantivy commit and both configurations; use `k1=1.2`, `b=0.75`, identical tokenization and top-10 semantics. Report recall@10, p50, p99, queries/s, and peak RSS with warm/cold runs separated. Include the raw result file and command in the report.

Negative control: run webfold-dag with the trichotomy collapse disabled (per-period iterate). The control passes only if it produces the same ranked results and the measured latency regresses by the predeclared threshold; otherwise the claimed optimization is not demonstrated. Do not encode a 2× expectation as a fact before measuring it.

**Current conclusion:** promising cost/context result on a separate five-question RAG test; no measured Tantivy h2h. The next useful artifact is the paired benchmark output, not a stronger prediction.
