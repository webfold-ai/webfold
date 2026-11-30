# The cell-first search: the index, the ranking, the bounds and the "cannot tell"

**Date:** 2026-11-23. **Branch:** `yokoszn/crw-search-query-plan` (PR webfold-ai/webfold#190).
**The algebra:** `apeiron::cell::Cell<R>` (`src/cell.rs`) - `a + b*x` with a dial
(`Sigma::Hyperbolic | Parabolic | Elliptic`), and the Lean names it carries: `Trichotomy.Basic.mul`,
`Trichotomy.Basic.normForm`, `NullBasis.upper_mul`, `NullBasis.lower_mul`, `Gates.fold_perm`,
`Idempotents.idemPlus`.

## 0. The question, and the shape

| question | shape | instrument | law |
|---|---|---|---|
| which documents answer this query? | a **ranking** whose scores carry **bounds** | the cell: the term factors meet, `norm_form` ranks, `upper`/`lower` bound | `mul_comm` / `mul_assoc` (the fold is order-free), `normForm_mul` (the key is multiplicative) |
| is the answer above or below the decision threshold? | a **bound** | the cell's upper/lower channels | `meet_ofBounds_iff` - the meet of bounds is a bound |

One instrument for both, because they are the same algebra.

## 1. What the cell gives a search score that a float cannot

A float score is one number. A cell is a number **with its interval attached**, and the interval
is what makes three things possible that a float cannot do:

1. **The ranking key is exact.** `norm_form` is `a^2 - sigma*b^2` and it is **multiplicative**:
   `normForm(z*w) = normForm(z)*normForm(w)`. So the ranking key of a meet of cells is the product
   of the keys - and it is zero exactly on the non-invertible cells, which is the precise sense in
   which a degenerate term factor drops a document out of the ranking instead of scoring it zero
   by accident.
2. **The order of the fold does not matter.** `Cell::mul` is commutative and associative on **every**
   face, so `Cell::fold` is permutation-invariant everywhere - not only on the hyperbolic face.
   That is the licence for accumulating postings from many threads and merging at a sync point
   with no ordering, and it is the licence for a **reproducible** ranking: the same corpus and the
   same query give the same order, whichever thread produced which posting.
3. **The score carries a bound.** `upper` and `lower` exist on the hyperbolic face and are refused
   off it (the type refuses what `no_channel_of_disc_neg` says does not exist). So the score is an
   **interval**, and the interval is what a decision reads.

## 2. The posting stores a cell, not a float

The term's contribution to a document is a cell: the exact part in `a`, the uncertainty in `b`.
The postings therefore store `(doc, cell)` and the query's terms meet them:

```
cell(doc) = fold(sigma, [ cell(term_i, doc) for each query term i ])
```

`norm_form(cell(doc))` is the ranking key; `upper(cell(doc))` and `lower(cell(doc))` are the bounds.

**The intersection of bounds is a bound; the average of them is not.** When the query's terms are
combined, the *intersection* of their intervals is what the cell's upper/lower give - and that
intersection is licensed by `meet_ofBounds_iff`. The average of the intervals is NOT a bound and
must never be presented as one (VERF-10: an aggregation over many records cites the law that
licenses it, or declares itself unlicensed).

## 3. The "cannot tell" channel comes from the same cell

A typed decision asks: is this score above the threshold? With a float there is one answer. With
a cell there are three, and the third is the one the house has been missing:

- `lower > threshold` -> **yes**
- `upper < threshold` -> **no**
- the interval **straddles** the threshold -> **cannot tell**

The channel is not a heuristic and not a threshold fudge: it is the cell's own interval, and the
law that licenses it is the same law that licenses the intersection of bounds. A decision that
cannot tell says so, with the interval attached, and the caller decides what to do with an
undecided answer - which is exactly what the peregrine typed-decision surface has been missing.

## 4. What this replaces, and what it does not

- It replaces the float score in the postings with a cell score, and it makes the ranking exact
  and order-free.
- It does **not** replace BM25 as the incumbent: BM25-over-floats stays as the incumbent column in
  the benchmark, because the comparison is the point. What changes is that the arm under test is
  the cell path.
- It does not replace the corpus, the queries, or the protocol: the seekstorm benchmark protocol
  (search-benchmark-game: Wikipedia corpus, AOL queries, `intersection`/`union`/`phrase`, `COUNT`/
  `TOP 10`/`TOP 10 + COUNT`) is the measurement, and it is unchanged.

## 5. The tests are the laws

- the fold is permutation-invariant -> property test over all permutations (the corpus's own
  `tests/three_and_one.rs` measures it over 120 permutations on each face);
- `norm_form` is multiplicative -> property test;
- the meet of the bounds is the bounds of the meet -> property test, the oracle being the law;
- the overflow-refusing `Cell::checked_mul` agrees with `Cell::mul` -> property test.

Property tests, not hand-picked cases (`caretaker/docs/practices/testing-engine.md`): the oracle is
the law, never a re-implementation.

## 6. The storage rule

The postings live in **iotadb** (`PostingIndex`, the tables) and the artifacts in **lorelake**. A
cell is two i64 slots, so the posting row grows by one column; that is a migration, not a new
store, and no `HashMap` becomes primary state.
