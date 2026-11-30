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
| Q2 | which term is the stem of this one? (stemming) | a **mapping** over a finite vocabulary, and a count over the mapping | the exact table (surface -> stem), and the counts as a count | the table's exact merge; Kneser-Ney for the counts |
| Q3 | where are the word boundaries? (segmentation) | a **count** over the corpus of n-grams | the count language model | Kneser-Ney backoff |
| Q4 | which documents answer this query? (the index itself) | a **ranking** among candidates | **BM25 over the postings** (`iotadb_bm25`), and the **exact RRF fusion** (`src/rrf.rs`) | BM25's scoring law over term statistics; RRF's fixed-point integers and its pruning that never changes the answer |

**THE FOLD IS NOT THE ANSWER FOR THE RANKING HERE, and a Gram on it would be a substitution.**
The search core already carries the ranking law this question needs: BM25 over the postings, and
the exact RRF fusion that merges the engines' rankings. A Gram + ridge would answer a different
question - "which candidates are most consistent with the folded statistic" - and a result
obtained that way is a statement about the tool, not a finding about the workload (VERF-9). The
fold stays where it belongs: on the **image** lift in the modality crate and on the multimodal
read, where the question really is a ranking over a folded statistic.

One tool per question. Never a Gram on a cell; never a count where a ranking is asked; never a
ridge where the ranking law already exists.

**The laws are tested as laws, not as cases.** The interval cell's meet is a theorem, so its
properties are a property test (`proptest`, per `caretaker/docs/practices/testing-engine.md`), not
a table of hand-picked cases: the oracle is the law. The count language model's backoff and the
table's exact merge get the same treatment.

**The gates are caretaker's, not mine.** Every completion claim runs `caretakerctl verify
--profile ...` on the build box and carries its signed evidence row; a gate's real output is
what is reported, never a grepped exit code (`caretaker/docs/practices/nix-gates-on-the-build-box.md`).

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
