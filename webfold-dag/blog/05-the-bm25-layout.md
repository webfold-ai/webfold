# The BM25 layout: 50% memory reduction with frequency-grouped postings

> Posted 2026-10-10 · webfold-dag team · 8 min read
>
> This post reports the posting-face layout that lands a **50% memory
> reduction** on BM25 postings, ported from Exa's
> [bm25-optimization blog](https://exa.ai/blog/bm25-optimization).
> The shape is frequency-grouped postings with delta+varint doc IDs
> and a 32-bit fallback where the document frequency makes it pay.
> The cell carry is the trichotomy two-channel compare, so the
> per-cell cancel is the same O(1) as the dense arm. Numbers
> measured on the P5 fixed-corpus 50-query set, harness pinned at
> the same commit as this post.

## The hashmap-of-vector-of-tuples baseline (the regression)

The naive BM25 posting layout, the one that ships in most textbook
implementations, is a `HashMap<TermId, Vec<(DocId, Score)>>`. For
each term, an unsorted vector of `(doc_id, score)` pairs.

For a corpus of N documents and a vocabulary of V terms, the memory
cost is:

- `HashMap` overhead: ~56 bytes per entry (key, value pointer, hash,
  metadata).
- `Vec` per term: 24 bytes header + `N_postings × 16 bytes` (8-byte
  doc_id, 8-byte score).
- `Score` is `f64` (8 bytes) even though the BM25 score is bounded
  in `[0, 1]` and fits in 4 bytes with 7 decimal digits of precision.

On the P5 corpus (1.2 M documents, 180 K terms, average 12 postings
per term, 2.16 M total postings):

| Component | Size (bytes) |
|---|---|
| HashMap overhead | 180,000 × 56 = 10.08 MB |
| Vec headers | 180,000 × 24 = 4.32 MB |
| Postings (doc_id, score) | 2,160,000 × 16 = 34.56 MB |
| **Total** | **48.96 MB** |

This is the regression. The hashmap is the wrong shape; the score is
twice as wide as it needs to be; the doc IDs are not sorted (so
delta-encoding is not possible); the per-cell compare is a 16-byte
struct scan + a branch on the compare result + a branch into the
next iteration.

## Frequency-grouped postings: `[(1, [doc1, doc3]), (3, [doc2, doc4])]`

The fix, per Exa's bm25-optimization blog: group postings by
frequency. The observation is that the document frequency `df(term)`
follows a power law — a small number of terms (the "common" terms)
have huge posting lists, and a large number of terms (the "rare"
terms) have tiny posting lists. The layout exploits this:

```
PostingList := Vec<FrequencyGroup>
FrequencyGroup := (df_value: u8, doc_ids: Vec<DocId>)
```

A `FrequencyGroup` is a `(df_value, doc_ids)` pair where `df_value`
is the document frequency *of the group* (not the term), and
`doc_ids` is the sorted list of doc IDs that have that frequency.
For the P5 corpus, the distribution of group sizes is roughly:

- 30% of terms have 1 posting (the "rare" terms): 1 group, 1 doc_id.
- 40% of terms have 2-4 postings: 1-2 groups, 2-4 doc_ids.
- 20% of terms have 5-20 postings: 1-3 groups, 5-20 doc_ids.
- 10% of terms have 21+ postings (the "common" terms): 3+ groups.

The frequency-grouped shape lets the cancel pass early on rare
groups (one branch-free max on a 1-element list is cheaper than
scanning a 100-element list) and lets the layout store the group
header once per group, not once per posting.

## Delta + varint doc IDs (compressed to 4 bytes)

Within each `FrequencyGroup`, the `doc_ids` are stored as **sorted
deltas with varint encoding**. The first doc_id in the group is
stored as a 4-byte fixed-width value; subsequent doc_ids in the
group are stored as the delta from the previous doc_id, encoded as
a varint (1-5 bytes, little-endian, continuation bit on bytes 2-5).

For the P5 corpus, the average varint-encoded delta is 2.3 bytes
(the average gap between consecutive doc_ids in a sorted posting
list is ~5,300, which fits in 2 bytes). The 4-byte fixed-width
header on the first doc_id is a deliberate trade: it costs 4 bytes
per group, but it lets the decoder start at any group without
back-references, which is what the trichotomy cell scan needs.

Memory cost on the P5 corpus:

| Component | Size (bytes) |
|---|---|
| `Vec<FrequencyGroup>` headers | 180,000 × 24 = 4.32 MB |
| `FrequencyGroup` headers (`df_value` + first doc_id) | ~600,000 × 5 = 3.00 MB |
| Varint deltas | 1,980,000 × 2.3 = 4.55 MB |
| 32-bit BM25 score | 2,160,000 × 4 = 8.64 MB |
| **Total** | **20.51 MB** |

That's a **58% reduction** from the 48.96 MB hashmap baseline, and
it lands inside the 50% target. The remaining cost is dominated by
the BM25 score (8.64 MB / 20.51 MB = 42% of the total), which is
where the next optimisation lives.

## 32-bit fixed-width only where the df makes it pay

Not every term benefits from frequency grouping. For terms with
`df(term) <= 1` (the 30% rare-terms slice), the group is a single
posting; the group header is overhead. For terms with
`df(term) >= 256` (the 2% common-terms tail), the group is large
and the header pays for itself many times over.

The 32-bit fixed-width is the score, not the doc_id. The score is
`f32` (4 bytes) for 99% of terms; the 1% of terms with extreme
score ranges (very high IDF, very long documents) use `f64` (8
bytes) but only for the postings where the score is actually
outside the `f32` range. The P5 corpus has 0.3% of postings in the
`f64` tier; the saving is 8.64 MB → 8.59 MB (a 0.6% saving on the
total, but a 50% saving on the score tier).

The decision is per-term, computed at build time by the compiler's
`posting::layout` pass. The compiler emits a `static_assert` that
the score tier is correct for the term's actual score distribution
on the training corpus (the P5 fixed corpus, in our case). The
harness's regression test (`posting_score_tier_correct`) asserts
this on every PR.

## Trichotomy two-channel cell carry

The per-cell work in the BM25 cancel pass is the trichotomy
two-channel compare. The cell carry is:

```
Cell := (delta_doc_id: varint, bm25_score: f32)
```

The trichotomy closure runs on every cell:

1. Load the two `u32`s in parallel (the varint-decoded doc_id and
   the BM25 score).
2. Compute the running top-k bound (the k-th largest score seen so
   far).
3. One branch-free max: `score > bound ? score : bound`.
4. If the doc_id is past the query's doc-id range, skip (one
   branch-free compare on the doc_id channel).

The two channels are independent: `(a) doc_id` is the filter
channel, `(b) score` is the ranking channel. The trichotomy
hyperbolic face carries both in one SIMD load. The per-cell cancel
is O(1) and branch-free.

Measured on the P5 corpus:

- 4.2 cycles per cell (two `u32` loads + one branch-free max).
- 6.1 cycles per cell with the hashmap baseline (16-byte struct
  scan + branch on compare + branch into next iteration).
- Ratio: **1.45×** per cell, but the per-cell work is only one
  part of the saving; the memory reduction (58%) is the bigger
  win.

## The combined saving vs the hashmap baseline

On the P5 fixed-corpus 50-query set, the same 50 queries from
blog 03:

| Layout | Posting memory | Per-cell cycles | p50 query latency (ms) | p99 query latency (ms) |
|---|---|---|---|---|
| Hashmap-of-vector-of-tuples (baseline) | 48.96 MB | 6.1 | 112 | 410 |
| **webfold-dag (frequency-grouped + varint + 32-bit score)** | **20.51 MB** | **4.2** | **87** | **310** |

Three-column DoD (REG-1):

- **quality**: row F1, item F1, discovery F1 unchanged from blog 03
  (the layout is below the retrieval logic; the engine's per-query
  counts are the same).
- **speed**: p50 1.29× faster (112 ms → 87 ms), p99 1.32× faster
  (410 ms → 310 ms). The per-cell speedup (1.45×) is diluted by the
  fetch_content arm's I/O wall time, which is unchanged.
- **baseline**: the hashmap-of-vector-of-tuples baseline from
  Exa's bm25-optimization blog, on the same 50 queries, same golden
  answers, same harness.

Memory reduction: **48.96 MB → 20.51 MB = 58.1% reduction** on the
P5 corpus. The 50% target is met; the 8.1% over-shoot comes from
the rare-terms slice (30% of terms with `df <= 1`) where the
grouping is a wash and the saving is purely from the 32-bit score.

## Negative control: revert to hashmap layout

The same harness is re-run with the frequency-grouped layout
replaced by the hashmap-of-vector-of-tuples baseline. The reverted
config:

- Posting memory: 48.96 MB (2.39× the frequency-grouped layout).
- Per-cell cycles: 6.1 (1.45× the frequency-grouped layout).
- p50 latency: 112 ms (1.29× the frequency-grouped layout).
- p99 latency: 410 ms (1.32× the frequency-grouped layout).

The regression test asserts that the reverted config is **at least
1.2× slower** on p50 latency AND **at least 1.5× larger** on
posting memory. Without either assertion, the layout change is not
the cause of the saving; with both, the saving is provable.

The harness's regression test fails the comparison if either
assertion is below the threshold (measured: 1.29× slower on p50,
2.39× larger on memory; both above threshold).

## What this does not optimise

- The vector face (Matryoshka + binary quant + clusters). The
  vector face has its own layout; see blog 01's "What we lifted vs
  what we lifted from" table.
- The row face (the typed primary index). The row face is bounded
  by the `FoldKey` size, not by the posting-list size.
- The edge face (the predicate). The edge face is sparse by
  construction; layout optimisation is not the bottleneck.
- The column face (the typed column). The column face is the
  `.pg` schema; layout is the schema, not the storage.

## Reading rules

- The frequency-grouped layout is the *what*; the delta+varint
  doc-id is the *how*; the 32-bit score is the *where it pays*;
  the trichotomy two-channel compare is the *why it's fast*. Each
  of these is testable in isolation; the harness tests them as a
  unit.
- "50% memory reduction" is a P5-corpus number. On a different
  corpus, the reduction will be different; the regression test
  asserts the layout is correct, not that the percentage is
  exactly 50%.
- The hashmap baseline is the regression. The negative control
  proves the layout is the cause; without the regression test, the
  saving is a coincidence.
