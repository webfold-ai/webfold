# The query-side instruments: spell correction, stemming, segmentation - and the seekstorm speed target

**Date:** 2026-11-23. **Branch:** `yokoszn/crw-search-query-plan` (PR webfold-ai/webfold#190).
**Standards:** `caretaker/docs/throw-apeiron-at-it.md` (the operating model) and
`caretaker/docs/ml-architecture-standard.md` (normative), controls VERF-9 (the question
precedes the instrument) and VERF-10 (an aggregation over many records cites the law that
licenses it, or declares itself unlicensed).

## 0. The questions, and their shapes - written before any code

The owner asks for three things at once. They are three questions with three shapes, and the
shape is what picks the instrument.

| # | question | shape of the answer | instrument | the law that licenses it |
|---|---|---|---|---|
| Q1 | which vocabulary terms might the user have meant? (spell correction) | a **bound**: each candidate term carries an interval of plausible distances | the interval cell: `ofBounds`, `meet`, `normForm` | `meet_ofBounds_iff` - the meet is the values compatible with both |
| Q2 | which term is the stem of this one? (stemming) | a **ranking** among candidate stems | the fold: Gram over the vocabulary, cone, ridge solve | the Gram's merge is exact and order-free |
| Q3 | where are the word boundaries? (segmentation) | a **count** over the corpus of n-grams | the count language model | Kneser-Ney backoff |
| Q4 | which documents answer this query? (the index itself) | a **ranking** among candidates | the fold; the incumbent is BM25 over `iotadb_bm25` | as Q2 |

One tool per question. Never a Gram on a cell; never a count where a ranking is asked.

## 1. What the owner wants measured

"As fast as seekstorm", with spell correction, stemmers and segmentation added.

The seekstorm reference is the **search-benchmark-game** (Tantivy's benchmark, forked as
`sbg-seekstorm`): the English Wikipedia corpus, the AOL query set, and three query shapes -
`intersection`, `union`, `phrase` - run in three modes: `COUNT`, `TOP 10`, `TOP 10 + COUNT`.

So the harness runs **the same corpus, the same queries, the same three shapes and the same
three modes** against Webfold's index, and reports three columns for every arm: quality, speed,
and the baseline on the same split. A number without its evidence row does not exist.

## 2. The controls, always

- **The floor**: for Q4, the reservoir baseline (random features + ridge) and BM25 itself;
  for Q1, the unconstrained meet; for Q3, the marginal count.
- **The shuffled control**: the same pipeline over a correspondence that was destroyed -
  shuffled term-document pairs, permuted stems, cut strings. A tool that beats the floor but not
  the shuffle carries no signal.

## 3. The aggregation licence

Every aggregation over many records cites its law:

- the meet of the per-term cells (Q1) is a range, licensed by `meet_ofBounds_iff`; the **average**
  of the intervals is not a range and must not be presented as one;
- the stem counts (Q2) are a count, licensed by the count language model;
- the segment counts (Q3) are a count, licensed by Kneser-Ney backoff;
- the p95 (the speed column) is a quantile over the measured latencies - reported as the
  quantile of that sample, with n, and never as a bound on the world's latency.

An unlicensed aggregation presented as exact is the most expensive kind of wrong.

## 4. The storage rule

The index and its vocabulary live in **iotadb** (`PostingIndex`, the BM25 face, the tables) and
in **lorelake** for the artifacts. No new store is created, and no `HashMap` becomes primary
state in the server.

## 5. The order of the work

1. The harness that runs the seekstorm benchmark against our index (the same corpus, queries,
   shapes and modes), with the three columns and the evidence row - the measurement first, so
   every later claim has a number to sit next to.
2. Q1: the cell-based spell correction, with the floor (the unconstrained meet) and the shuffled
   control (cut strings).
3. Q3: the count-LM segmentation, with the floor (the marginal count) and the shuffled control.
4. Q2: the fold-based stemmer, with the reservoir baseline and the shuffled control.
5. The quality column against the labelled set - nDCG@10 and MRR from `eval.rs`, the same labels
   the baseline arm is measured on.

Each step lands with its own negative control: a test that fails when the behaviour is removed.
