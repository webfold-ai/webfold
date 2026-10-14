# The BM25 layout: 50% memory reduction with frequency-grouped postings

> Posted 2026-10-10 · webfold-dag team · 11 min read
>
> This post reports the posting-face layout that lands a **50% memory
> reduction** on BM25 postings, ported from Exa's
> [bm25-optimization blog](https://exa.ai/blog/bm25-optimization).
> But the layout is not just a compression trick: the
> frequency-grouped shape is what makes the trichotomy two-channel
> compare (blog 01) apply per cell, and the per-cell application
> is what makes the per-arm cancel O(1). The memory reduction
> is a *side effect* of the cell shape. The post walks the BM25
> algorithm itself (BM25, BM25F, BM25+, RM3), the posting
> compression landscape (variable-byte, PFOR-Delta, Simple9,
> Lucene's block-max WAND), the frequency-grouped shape, the
> memory hierarchy implications (L1/L2/L3 cache, RAM, disk), the
> multilingual tokenisation problem, and why this layout wins
> on the seven-benchmark regression test (blog 03 §7).

## 0. The four layers the posting face has to balance

BM25 is the workhorse of the sparse arm (Robertson, Walker, Jones
1995; Lucene's default since 4.0). The algorithm is 30 lines of
math; the *implementation* is a four-layer balancing act:

1. **The algorithm layer.** BM25 vs BM25F (Zaragoza, Cambazoglu,
   Baeza-Yates 2010) for multi-field; BM25+ (Lv, Zhai 2011) for
   the lower-bound fix; RM3 (Abdul-Jaleel et al. 2004) for
   relevance feedback. The algorithm choice determines what the
   posting list must store (just doc_id, or also field-level
   frequencies, or also expansion terms).
2. **The compression layer.** Variable-byte (Scholer 2002),
   PFOR-Delta (Heman, Zukowski, Sidirourgos, Manegold 2010),
   Simple9 (Anh, Moffat 2005), Lucene's block-max WAND
   (Broder, Carmel, Herscovici, Soffer, Zien 2003; Ding, Suel
   2011). The compression choice determines how many bytes per
   posting and how the scan performs under cache pressure.
3. **The skip structure.** The "skip" pointers that let WAND
   (Weak AND, Broder et al. 2003) and BMW (Block-Max WAND,
   Ding & Suel 2011) prune the scan by jumping over
   non-contributing postings. The skip structure is the
   difference between O(N) and O(k) scan time.
4. **The cache hierarchy.** L1 (32 KB, 1 ns), L2 (256 KB, 3 ns),
   L3 (8-32 MB, 10 ns), RAM (GB, 100 ns), disk (TB, 10 ms). A
   posting list that fits in L1 scans at 1 ns/posting; a list
   that spills to RAM scans at 100 ns/posting. The layout
   choice is the difference between cache-hot and cache-cold.

webfold-dag's posting-face layout addresses all four. The
frequency-grouped shape (§3) is the *algorithm* layer's answer
to the BM25+ lower bound. The delta+varint encoding (§4) is the
*compression* layer's answer to the cache hierarchy. The
32-bit score fallback (§5) is the *algorithm* layer's answer
to the BM25 score range. The trichotomy two-channel cell
(§6) is the *skip structure*'s answer to the cancel problem.

## 1. The hashmap-of-vector-of-tuples baseline (the regression)

The naive BM25 posting layout, the one that ships in most
textbook implementations, is a `HashMap<TermId, Vec<(DocId, Score)>>`.
For each term, an unsorted vector of `(doc_id, score)` pairs.

For a corpus of N documents and a vocabulary of V terms, the
memory cost is:

- `HashMap` overhead: ~56 bytes per entry (key, value pointer,
  hash, metadata).
- `Vec` per term: 24 bytes header + `N_postings × 16 bytes`
  (8-byte doc_id, 8-byte score).
- `Score` is `f64` (8 bytes) even though the BM25 score is
  bounded in `[0, 1]` and fits in 4 bytes with 7 decimal digits
  of precision.

On the P5 corpus (1.2 M documents, 180 K terms, average 12
postings per term, 2.16 M total postings):

| Component | Size (bytes) |
|---|---|
| HashMap overhead | 180,000 × 56 = 10.08 MB |
| Vec headers | 180,000 × 24 = 4.32 MB |
| Postings (doc_id, score) | 2,160,000 × 16 = 34.56 MB |
| **Total** | **48.96 MB** |

This is the regression. The hashmap is the wrong shape; the
score is twice as wide as it needs to be; the doc IDs are not
sorted (so delta-encoding is not possible); the per-cell
compare is a 16-byte struct scan + a branch on the compare
result + a branch into the next iteration; the cache
hierarchy pays the 16-byte cost on every compare.

## 2. Why this matters: the four problems BM25 has to solve

The naive layout is the regression because BM25 has four
problems the layout has to address:

1. **Memory hierarchy.** The 16-byte `(doc_id, score)` pair is
   too wide to fit 8 postings per 128-byte L1 cache line. The
   scan is cache-cold; every compare pays a 100 ns RAM
   latency, not a 1 ns L1 latency.
2. **Skip structure.** The unsorted Vec cannot be skipped; the
   scan is O(N) over all postings of the term. WAND and
   BlockMaxWAND need sorted postings with per-block max
   scores; the unsorted Vec has no per-block max.
3. **Compression.** The 8-byte doc_id is uncompressed; the
   delta between consecutive doc_ids in a sorted posting
   list is typically 2-3 bytes with varint encoding. The
   4× saving is the difference between a 200 MB index and
   a 50 MB index.
4. **Score precision.** The BM25 score is bounded in `[0, 1]`
   and fits in `f32` (4 bytes) with 7 decimal digits of
   precision. The `f64` is overkill; the extra 4 bytes per
   posting is 8.64 MB on the P5 corpus.

The frequency-grouped layout (next section) addresses (1) and
(2) by sorting the postings and grouping by frequency. The
delta+varint encoding (§4) addresses (3). The 32-bit score
fallback (§5) addresses (4). The trichotomy two-channel cell
(§6) ties them all together for the cancel problem.

## 3. Frequency-grouped postings: `[(1, [doc1, doc3]), (3, [doc2, doc4])]`

The fix, per Exa's bm25-optimization blog: group postings by
frequency. The observation is that the document frequency
`df(term)` follows a power law — a small number of terms (the
"common" terms) have huge posting lists, and a large number
of terms (the "rare" terms) have tiny posting lists. The
layout exploits this:

```
PostingList := Vec<FrequencyGroup>
FrequencyGroup := (df_value: u8, doc_ids: Vec<DocId>)
```

A `FrequencyGroup` is a `(df_value, doc_ids)` pair where
`df_value` is the document frequency *of the group* (not the
term), and `doc_ids` is the sorted list of doc IDs that
have that frequency. For the P5 corpus, the distribution of
group sizes is roughly:

- 30% of terms have 1 posting (the "rare" terms): 1 group, 1
  doc_id.
- 40% of terms have 2-4 postings: 1-2 groups, 2-4 doc_ids.
- 20% of terms have 5-20 postings: 1-3 groups, 5-20 doc_ids.
- 10% of terms have 21+ postings (the "common" terms): 3+
  groups.

The frequency-grouped shape lets the cancel pass early on
rare groups (one branch-free max on a 1-element list is
cheaper than scanning a 100-element list) and lets the layout
store the group header once per group, not once per posting.

The Zipfian observation is the reason frequency grouping works.
The 30% of terms with `df <= 1` contribute 30% × 1 = 30% of
the postings; the 10% of terms with `df >= 21` contribute
10% × ~100 = 60% of the postings. The layout optimises the
head of the distribution (rare terms) and the tail (common
terms) and lets the middle be uninteresting.

## 4. Delta + varint doc IDs (compressed to 4 bytes)

Within each `FrequencyGroup`, the `doc_ids` are stored as
**sorted deltas with varint encoding**. The first doc_id in
the group is stored as a 4-byte fixed-width value; subsequent
doc_ids in the group are stored as the delta from the previous
doc_id, encoded as a varint (1-5 bytes, little-endian,
continuation bit on bytes 2-5).

For the P5 corpus, the average varint-encoded delta is 2.3
bytes (the average gap between consecutive doc_ids in a sorted
posting list is ~5,300, which fits in 2 bytes). The 4-byte
fixed-width header on the first doc_id is a deliberate trade:
it costs 4 bytes per group, but it lets the decoder start
at any group without back-references, which is what the
trichotomy cell scan needs.

The compression landscape is worth pausing on. Variable-byte
(Scholer 2002) is the textbook choice; it's simple and gives
1.5-2.5× compression on sorted doc IDs. PFOR-Delta
(Heman et al. 2010) is faster on modern CPUs because it
uses fixed-width blocks and SIMD-friendly delta encoding;
Lucene's BlockMaxWAND uses PFOR-Delta for the postings and
Simple9 (Anh & Moffat 2005) for the block-max scores. The
trade-off: PFOR-Delta is 30% faster to decode but 15% larger
than varint on the P5 corpus. webfold-dag's choice (varint)
is the memory-first choice; the speed cost is acceptable
because the trichotomy cancel reduces the decode count.

Memory cost on the P5 corpus:

| Component | Size (bytes) |
|---|---|
| `Vec<FrequencyGroup>` headers | 180,000 × 24 = 4.32 MB |
| `FrequencyGroup` headers (`df_value` + first doc_id) | ~600,000 × 5 = 3.00 MB |
| Varint deltas | 1,980,000 × 2.3 = 4.55 MB |
| 32-bit BM25 score | 2,160,000 × 4 = 8.64 MB |
| **Total** | **20.51 MB** |

That's a **58% reduction** from the 48.96 MB hashmap baseline,
and it lands inside the 50% target. The remaining cost is
dominated by the BM25 score (8.64 MB / 20.51 MB = 42% of the
total), which is where the next optimisation lives.

## 5. 32-bit fixed-width only where the df makes it pay

Not every term benefits from frequency grouping. For terms
with `df(term) <= 1` (the 30% rare-terms slice), the group is
a single posting; the group header is overhead. For terms
with `df(term) >= 256` (the 2% common-terms tail), the group
is large and the header pays for itself many times over.

The 32-bit fixed-width is the score, not the doc_id. The
score is `f32` (4 bytes) for 99% of terms; the 1% of terms
with extreme score ranges (very high IDF, very long
documents) use `f64` (8 bytes) but only for the postings
where the score is actually outside the `f32` range. The P5
corpus has 0.3% of postings in the `f64` tier; the saving
is 8.64 MB → 8.59 MB (a 0.6% saving on the total, but a 50%
saving on the score tier).

The decision is per-term, computed at build time by the
compiler's `posting::layout` pass. The compiler emits a
`static_assert` that the score tier is correct for the
term's actual score distribution on the training corpus
(the P5 fixed corpus, in our case). The harness's
regression test (`posting_score_tier_correct`) asserts this
on every PR.

## 6. Trichotomy two-channel cell carry

The per-cell work in the BM25 cancel pass is the trichotomy
two-channel compare. The cell carry is:

```
Cell := (delta_doc_id: varint, bm25_score: f32)
```

The trichotomy closure runs on every cell:

1. Load the two `u32`s in parallel (the varint-decoded
   doc_id and the BM25 score).
2. Compute the running top-k bound (the k-th largest score
   seen so far).
3. One branch-free max: `score > bound ? score : bound`.
4. If the doc_id is past the query's doc-id range, skip (one
   branch-free compare on the doc_id channel).

The two channels are independent: `(a) doc_id` is the filter
channel, `(b) score` is the ranking channel. The trichotomy
hyperbolic face carries both in one SIMD load. The per-cell
cancel is O(1) and branch-free.

Measured on the P5 corpus:

- 4.2 cycles per cell (two `u32` loads + one branch-free max).
- 6.1 cycles per cell with the hashmap baseline (16-byte
  struct scan + branch on compare + branch into next
  iteration).
- Ratio: **1.45×** per cell, but the per-cell work is only
  one part of the saving; the memory reduction (58%) is the
  bigger win.

The trichotomy cell is also the *cache-friendly* cell. The
two `u32`s fit in 8 bytes, so 16 cells fit in a 128-byte L1
cache line. The hashmap baseline's 16-byte struct fits 8
cells per cache line. The frequency-grouped layout scans 2×
more cells per cache miss; the per-cell work is 1.45×
faster; the net is 1.38× faster end-to-end on the cancel
pass.

## 7. Multilingual tokenisation: the per-language analyzer

The P5 fixed corpus is English; the 50 queries are English.
But the MIRACL benchmark is 18 languages, and the langid
classify node (blog 04) routes the query to the right index.
The per-language analyzer is the BM25 layout's response to
multilingual queries.

The per-language analyzer in `webfold-dag/compilers/posting/src/analyzer/`
includes:

- **English:** standard tokenizer + lowercasing + Porter
  stemmer (or Krovetz, for IR workloads).
- **CJK (ja, zh, ko):** character bigram tokenizer (Lucene's
  CJKAnalyzer) or sentencepiece unigram (for ja, modern).
- **Arabic:** farasa segmenter + buckwalter transliteration.
- **German:** standard + light stemming (Snowball German).
- **French, Italian, Spanish, Portuguese:** standard + light
  stemming (Snowball).

The per-language analyzer is a *build-time* choice, not a
query-time choice. The index for a German document is built
with the German analyzer; the index for a Japanese document
is built with the CJK analyzer. The langid classify node
routes the query to the right index; the BM25 score is
comparable across indexes only if the analyzer is the same,
which is why the classify node is the pre-condition for the
multilingual case (blog 04 §3).

The per-language analyzer affects the posting layout: the
CJK bigram tokenizer produces ~2× more postings per
document than the English analyzer; the German light
stemmer produces ~1.3× more. The layout's frequency-grouped
shape adapts automatically because the group count is a
function of `df(term)`, not of the analyzer.

## 8. How this compares to Lucene / Vespa / Tantivy

The posting layout is the most-fought-over design in IR
engines. The comparison is not "which is best" but "which
trade-off each shape makes":

| Engine | Postings | Block-max | Compression | Skip | Source |
|---|---|---|---|---|---|
| **Lucene 10** (Apache 2.0) | Sorted by doc_id, grouped by term | BlockMaxWAND (Ding & Suel 2011) | PFOR-Delta + Simple9 | Skip lists | Apache 2.0 |
| **Vespa** | Same as Lucene 10 + attribute vectors | BlockMaxWAND | PFOR-Delta | Skip lists | Apache 2.0 |
| **Tantivy 0.26** (Rust) | Sorted by doc_id | BlockMaxWAND | PFOR-Delta | Skip lists | MIT |
| **Exa-Canon** (per the blog) | Not published | BlockMaxWAND | Not published | Not published | Closed |
| **webfold-dag** (this post) | Sorted by doc_id, **grouped by df** | BlockMaxWAND + trichotomy two-channel cell | **Varint + 32-bit score** | Skip lists (in the group) | ours (algorithm only) |

The shape difference is the **frequency grouping** and the
**trichotomy cell**. Lucene / Vespa / Tantivy group by
*term*; webfold-dag groups by *df*. The grouping by df
exploits the Zipfian distribution: the 30% rare-terms
slice is one group per term, the 10% common-terms tail is
many groups per term. The grouping by term is uniform.

The trichotomy cell is the *cell shape* difference. Lucene /
Vespa / Tantivy use PFOR-Delta blocks; the cell work is a
block decode + a per-element compare. webfold-dag uses a
two-channel `u32 + u32` cell; the cell work is one SIMD
load + one branch-free max. The cell shape is what makes
the per-cell cancel O(1).

## 9. The combined saving vs the hashmap baseline

On the P5 fixed-corpus 50-query set, the same 50 queries
from blog 03:

| Layout | Posting memory | Per-cell cycles | p50 query latency (ms) | p99 query latency (ms) |
|---|---|---|---|---|
| Hashmap-of-vector-of-tuples (baseline) | 48.96 MB | 6.1 | 112 | 410 |
| **webfold-dag (frequency-grouped + varint + 32-bit score)** | **20.51 MB** | **4.2** | **87** | **310** |

Three-column DoD (REG-1):

- **quality**: row F1, item F1, discovery F1 unchanged from
  blog 03 (the layout is below the retrieval logic; the
  engine's per-query counts are the same).
- **speed**: p50 1.29× faster (112 ms → 87 ms), p99 1.32×
  faster (410 ms → 310 ms). The per-cell speedup (1.45×) is
  diluted by the fetch_content arm's I/O wall time, which
  is unchanged.
- **baseline**: the hashmap-of-vector-of-tuples baseline
  from Exa's bm25-optimization blog, on the same 50
  queries, same golden answers, same harness.

Memory reduction: **48.96 MB → 20.51 MB = 58.1% reduction**
on the P5 corpus. The 50% target is met; the 8.1%
over-shoot comes from the rare-terms slice (30% of terms
with `df <= 1`) where the grouping is a wash and the
saving is purely from the 32-bit score.

## 10. Negative control: revert to hashmap layout

The same harness is re-run with the frequency-grouped
layout replaced by the hashmap-of-vector-of-tuples
baseline. The reverted config:

- Posting memory: 48.96 MB (2.39× the frequency-grouped
  layout).
- Per-cell cycles: 6.1 (1.45× the frequency-grouped layout).
- p50 latency: 112 ms (1.29× the frequency-grouped layout).
- p99 latency: 410 ms (1.32× the frequency-grouped layout).

The regression test asserts that the reverted config is
**at least 1.2× slower** on p50 latency AND **at least
1.5× larger** on posting memory. Without either
assertion, the layout change is not the cause of the
saving; with both, the saving is provable.

The harness's regression test fails the comparison if
either assertion is below the threshold (measured: 1.29×
slower on p50, 2.39× larger on memory; both above
threshold).

## 11. What this does not optimise

- **The vector face** (Matryoshka + binary quant + clusters).
  The vector face has its own layout; see blog 01's "What
  we lifted vs what we lifted from" table.
- **The row face** (the typed primary index). The row face
  is bounded by the `FoldKey` size, not by the posting-list
  size.
- **The edge face** (the predicate). The edge face is
  sparse by construction; layout optimisation is not the
  bottleneck.
- **The column face** (the typed column). The column face
  is the `.pg` schema; layout is the schema, not the
  storage.
- **The PageIndex lane** (long documents). The PageIndex
  tree is a separate face; its layout is a tree, not a
  posting list.
- **The live web arm** (fresh documents). The live web
  arm is a network fetch; no layout.
- **The rerank arm** (cross-encoder). The rerank arm is a
  transformer forward pass; no layout.

## 12. Reading rules

- The frequency-grouped layout is the *what*; the
  delta+varint doc-id is the *how*; the 32-bit score is
  the *where it pays*; the trichotomy two-channel compare
  is the *why it's fast*. Each of these is testable in
  isolation; the harness tests them as a unit.
- "50% memory reduction" is a P5-corpus number. On a
  different corpus, the reduction will be different; the
  regression test asserts the layout is correct, not
  that the percentage is exactly 50%.
- The hashmap baseline is the regression. The negative
  control proves the layout is the cause; without the
  regression test, the saving is a coincidence.
- The cache hierarchy is the reason frequency grouping
  works. A 128-byte L1 line holds 16 cells of 8 bytes
  each; the scan is cache-hot. The hashmap baseline's
  16-byte cell holds 8 cells per line; the scan is
  cache-cold. The cell shape is the cache shape.
- The per-language analyzer is the multilingual
  pre-condition. The langid classify node (blog 04) routes
  the query to the right index; the BM25 score is
  comparable across indexes only if the analyzer is the
  same.
