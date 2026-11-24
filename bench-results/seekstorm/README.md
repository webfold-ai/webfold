# The seekstorm protocol, measured against webfold's index — and the cell path

**Date:** 2026-11-24. **Branch:** `yokoszn/crw-search-query-plan` (PR webfold-ai/webfold#190).
**Operately:** `crw-h2h-pin-fastcrw-crw-a-HvHhyUL7Yyh4m9Id9KeoJd`.
**Plan:** `webfold-dag/planning/query-side-instruments.md` §5, step 1 — the harness, so that
every later claim has a number to sit next to.

## 0. The question, the shape, the instrument

```text
question:   how fast is Webfold's search index against the seekstorm reference protocol, and with
            spell correction, stemming and segmentation added?
shape:      a benchmark — a ranking among candidates (documents), measured on speed and quality
instrument: the measurement harness that runs the protocol; the ranking law under test is the
            INTERVAL CELL (apeiron::cell::Cell<R>) over webfold's postings, fused by the exact RRF.
            NOT a Gram, NOT a ridge.
```

**What this slice answers.** The harness, the protocol, the arms and the first real run:
webfold's index against the reference's corpus, queries, shapes and modes, with the three
columns for every arm. **What this slice does not answer.** The owner's question has three
more parts — spell correction, stemming, segmentation — which are steps 2, 3 and 4 of the
plan and are not in this slice. The harness is built so that they can be added as arms: the
query analysis is one function (`src/search/seekstorm/query.rs`) and the arms are an enum
(`src/search/seekstorm/index.rs`).

## 1. What was built, and where

| what | where | why there |
|---|---|---|
| the harness core (the protocol, the query shapes, the index, the arms, the cell path, the tests) | `src/search/seekstorm/` (new directory, 6 files) | the search core is where the ranking laws live; a new directory keeps `src/search/` at 11 files (the ceiling is 12) and keeps the new code inside `src/`, where the perimeter gate measures it |
| the binary | `src/bin/webfold_seekstorm.rs` (`index`, `serve`, `bench`) | the repo's own convention for a bench binary (`src/bin/dev_search_bench.rs`, `src/bin/bench.rs`); `src/bin/` holds 8 files, the ceiling is 12 |
| the negative mutation controls | `tools/webfold/seekstorm_controls.sh` | the repo's convention (`tools/webfold/dev_search_bench_mutants.sh`): one mutant per law, BASELINE GREEN → MUTANT RED → RESTORE GREEN |
| the report tool | `tools/webfold/seekstorm_report.py` | the numbers in this file are produced by it, from the results files, so every figure is reproducible |
| this report and its evidence | `bench-results/seekstorm/` | the repo's convention for committed run artifacts (`bench-results/`) |

**No new crate.** `Cargo.toml` and `Cargo.lock` do not change: the harness uses what webfold
already depends on (`apeiron` for the cell algebra, `iotadb-bm25` for the incumbent's
formula) and the binary is auto-discovered under `src/bin/`. **The edition is the repo's**
(`edition = "2021"`); the code is written to be valid under both 2021 and 2024, and
`Cargo.toml` does not change, so the edition does not either.

## 2. The protocol, exactly

The reference is the search-benchmark-game (`SeekStorm/search-benchmark-game`, a fork of
`quickwit-oss/search-benchmark-game`), run in `sbg-seekstorm`:

* the corpus: the English Wikipedia dump, normalised by `corpus_transform.py`
  (`[^a-zA-Z]+` → a space, lowercased) and sliced to 100,000 articles;
* the queries: the AOL query set, 903 queries, each at least two terms and at least one
  phrase hit;
* the three shapes, carried by the query string: `+a +b` (intersection), `a b` (union),
  `"a b"` (phrase), and `+"a b" +c` (an intersection whose first clause is a phrase);
* the three modes, carried by the command: `COUNT` (the number of matching documents),
  `TOP_10` (the literal `1` — the reference throws the ten ids away and keeps the time), and
  `TOP_10_COUNT` (the count again, computed alongside the top ten);
* the wire protocol: one `<COMMAND>\t<query>` line in, one integer line out,
  `UNSUPPORTED` for a command the protocol does not have;
* the measurement: a 20-second warm-up, then ten passes over the query set, the **round
  trip over a pipe** timed per query, the ten durations kept per query.

`webfold_seekstorm serve` speaks exactly that protocol, so the reference's own client can
drive webfold, and `webfold_seekstorm bench` drives it with the same method.

## 3. The arms

| arm | what it ranks | the law |
|---|---|---|
| `cell-meet` | the meet of the query's terms' cells, ranked by the norm form of that meet | `apeiron::cell`: the postings carry a **cell**, the terms are combined by `Cell::mul` (the meet), the key is `Cell::norm_form`, the bounds are `Cell::upper`/`Cell::lower`, the aggregation over documents is `Cell::add` (componentwise) |
| `bm25-floats` | the incumbent: BM25 over the postings, summed over the query's terms | `iotadb_bm25` — the one formula, in webfold's `postings::Postings` |
| `rrf-exact` | the two arms fused | `webfold::rrf::rrf_fuse_exact` — fixed-point integers, two channels, a pruning that never changes the answer |
| `cell-meet-shuffled` | the cell path over a destroyed correspondence | the shuffled control: the same cells, the weights permuted among the documents |

The two real arms differ in exactly one thing: **how the per-term contributions are
combined** — the incumbent sums them, the cell path meets them. The per-term weights are
the same numbers (the same `idf`, the same `tf` normalisation, `iotadb_bm25`), carried as
fixed-point integers in the cell.

**The floors and the controls.** The floor for the cell arm is BM25 itself (the plan's
control: "for Q4 … BM25 itself"). The shuffled control is the cell path over the same
weights with the term–document correspondence destroyed: a tool that beats the floor but
not the shuffle carries no signal.

## 4. The three columns

The full tables are in [`run-2026-11-24.json`](run-2026-11-24.json) (machine-readable) and
were produced by `tools/webfold/seekstorm_report.py`. The corpus, the queries, the host
and the binary are the same for every row.

### 4.1 The protocol's main mode, `TOP_10_COUNT` (903 queries, 10 iterations each)

| arm | answered | n samples | median µs | p95 µs | max µs | count agreement vs `tantivy-0.25` | top-10 overlap vs the floor |
|---|---|---|---|---|---|---|---|
| `cell-meet` | 903/903 | 9030 | **86** | 2987 | 53298 | **903/903** | 0.772 (n=730) |
| `bm25-floats` (the incumbent, the floor) | 903/903 | 9030 | **66** | 2060 | 28517 | **903/903** | 1.000 (n=732) |
| `rrf-exact` | 903/903 | 9030 | **195** | 5305 | 81385 | **903/903** | 0.864 (n=732) |
| `cell-meet-shuffled` (the control) | 903/903 | 9030 | **94** | 3123 | 57679 | **903/903** | 0.506 (n=731) |
| _(baseline)_ `tantivy-0.25` | 903/903 | 9030 | 41 | 260 | 2935 | _baseline_ | _baseline_ |
| _(baseline)_ `lucene-10.3.0-bp` | 903/903 | 9030 | 68 | 446 | 2744 | _baseline_ | _baseline_ |
| _(baseline)_ `seekstorm-1.0.0` | 903/903 | 9030 | 104 | 339 | 5417 | _baseline_ | _baseline_ |
| _(baseline)_ `iotadb-planner` | 903/903 | 6020 | 83 | 1787 | 8865 | _baseline_ | _baseline_ |

The other two modes are in the JSON artifact; the medians move by less than 10 µs between
the three modes for every arm.

**Speed.** The cell path's median is 1.3× the incumbent's and 2.1× tantivy's; its p95 is
1.45× the incumbent's and **11.5× tantivy's** (2987 µs against 260 µs). The p95 is where
the protocol hurts: the phrase shape and the long queries.

**Quality.** The count agreement is **903/903 against tantivy** for every arm: webfold's
counts are exactly tantivy's, query for query. The AOL query set carries no relevance
labels, so the count agreement is the only quality the protocol can measure — the
reference engines' counts are the ground truth. Against the **iotaDB** engine (the
storage-rule baseline) the agreement is 745/903, and that is *tantivy's* agreement too:
the two reference engines differ on 158 queries, and webfold sides with tantivy on all of
them.

**The control.** The shuffled control's ranking agrees with the floor on 0.506 of the
top-10s; the cell path's agrees on 0.772. The cell path carries signal the shuffle does
not — but the gap (0.772 against 1.000) is also the price of the product-form score: it
does not rank like BM25, and it is not supposed to.

### 4.2 Per shape (the `TOP_10_COUNT` medians, µs)

| arm | intersection (n=3000) | phrase (n=3000) | union (n=3010) | the two long queries (n=20) |
|---|---|---|---|---|
| `cell-meet` | 47 | 124 | 138 | 25858 |
| `bm25-floats` | 36 | 81 | 127 | 14664 |
| `rrf-exact` | 67 | 178 | 372 | 41900 |
| `cell-meet-shuffled` | 50 | 135 | 151 | 27236 |
| _(baseline)_ `tantivy-0.25` | 35 | 36 | 61 | 1379 |
| _(baseline)_ `lucene-10.3.0-bp` | 58 | 58 | 105 | 486 |
| _(baseline)_ `seekstorm-1.0.0` | 96 | 91 | 140 | 92 |
| _(baseline)_ `iotadb-planner` | 45 | **no answer** | 229 | 2832 |

Two things stand out. The **phrase shape is where webfold loses**: 124 µs against tantivy's
36 µs, because webfold's postings carry no positions — the phrase is answered by scanning
the candidates' token streams (`src/search/seekstorm/index.rs::phrase_docs`). And the
**iotaDB engine does not answer the phrase shape at all** (zero samples): the storage-rule
baseline cannot do phrase queries, while the cell path and the incumbent can.

### 4.3 The index

| | documents | terms | postings | tokens | mean length | build |
|---|---|---|---|---|---|---|
| webfold (in RAM, both postings) | 100,000 | 338,367 | 8,800,623 | 18,303,155 | 183.03 | 14.4 s |
| _(baseline)_ `tantivy-0.25` | 100,000 | — | — | — | — | 45 MB on disk |
| _(baseline)_ `seekstorm-1.0.0` | 100,000 | — | — | — | — | 192 MB on disk |
| _(baseline)_ `lucene-10.3.0-bp` | 100,000 | — | — | — | — | 37 MB on disk |
| _(baseline)_ `iotadb-planner` | 100,000 | — | — | — | — | 26 MB on disk |

## 5. The findings, located

1. **The cell path is 1.3× the incumbent's median and 11.5× tantivy's p95.** The product
   form costs more than the sum form: the meet is a multiplication per term per candidate,
   and the norm form is a square of it.
2. **The cell path could not rank 2 of the 732 matchable queries**, and the reason is
   located exactly: the per-query power-of-two scale (which keeps the product inside
   `i64`) collapses the cell's two slots when the document's length spread is nearly the
   whole weight, so the cell lands **on the null cone** and its norm form — the key —
   vanishes. The two queries are the five- and six-term ones
   (`+george +r +brown +convention +center`, `+laborers +international +union +of +north
   +america`); for the first, the meet is `a = 288, b = 288`, and the key is `288² − 288² =
   0`. The fix is a scale that preserves the ratio between the slots (or a rational
   weight), and it belongs to the next slice of the cell path.
3. **The phrase shape is a structural cost, not an implementation slip:** webfold's
   postings carry `(doc_id, term_freq)` and no positions, so a phrase is answered by
   scanning the candidates' token streams. The reference engines keep positions.
4. **The iotaDB baseline does not answer the phrase shape** (zero samples): the storage
   rule's index cannot serve phrase queries today, while webfold's own postings can.
5. **The counts are exact**: webfold agrees with tantivy on 903/903 queries. The tokenizer
   matches the reference's on the transformed corpus (alphanumeric runs, lowercased, the
   40-byte filter).

## 6. The evidence rows

| what | command | result |
|---|---|---|
| the harness's build (release) | `box-run <worktree> -- cargo build --release --bin webfold_seekstorm --no-default-features --features native,osint,secrets` | `BUILD_RC=0`; binary `sha256 94e34fb0033a71d4fe966ad5590047e9e593f6b8938f8e0222da18be4ed3c13b` — and the rebuild from the committed source has the **same** digest |
| the laws | `box-run <worktree> -- cargo test --locked --lib --no-default-features --features native,osint,secrets search::seekstorm` | `TEST_RC=0` — **20 passed, 0 failed** (the cell laws included) |
| the negative controls | `box-run <worktree> -- bash tools/webfold/seekstorm_controls.sh` | `CONTROLS_RC=0` — 10 mutants, 10 named assertions reached, BASELINE GREEN → MUTANT RED → RESTORE GREEN |
| the run (four arms) | `webfold_seekstorm bench --corpus corpus.json --queries queries.txt --arm <arm> --out results-<arm>.json` | 2026-11-24T00:48–00:53 UTC, `n=9030` samples per arm per command |
| the baseline (four reference engines) | `COMMANDS="TOP_10 TOP_10_COUNT COUNT" ENGINES="tantivy-0.25 lucene-10.3.0-bp seekstorm-1.0.0 iotadb-planner" make bench` | 2026-11-24T00:55–01:02 UTC, the same corpus (`sha256 0a1d5344…`), the same queries (`sha256 f6582fb8…`), the same host |
| the host | — | `nervous-system-twn`, AMD Ryzen 7 5700X, 8 cores, 71 GB; load 5.58 at the harness run and 5.97 at the baseline run — **the box was busy, so the speed numbers are a loaded-machine sample, not an idle-machine one** |

The full results files (four arms, ~1.7 MB each, plus the reference's 1.6 MB) are on the
build box at `/home/ctown-admin/factory/seekstorm-harness/.box/logs/` and the reference's
at `/home/ctown-admin/factory/sbg-seekstorm/results.json`; the compact artifact committed
here is `run-2026-11-24.json`, and `tools/webfold/seekstorm_report.py` regenerates every
figure in this file from those files.

## 7. Boundaries, and the requests for the files I do not own

**Boundaries of this run.**

* The corpus is the reference's **100,000-article slice**, not the full 5.6 M-article
  Wikipedia dump (the reference's own lane does the same, for the same disk reason). The
  counts are therefore counts *over that slice*.
* The box was **not idle** (load ≈ 6 on 8 cores, another agent's benchmark). The speed
  column is a loaded-machine sample; the arms and the baseline were measured in the same
  session on the same host, so the comparison between them holds; the absolute numbers
  would be better on an idle box.
* The reference's engines answer the phrase shape with a position index; webfold's
  postings do not carry positions (§5.3).
* **The protocol does not ask for a document aggregate.** The cell path's aggregation
  over documents (`Cell::add`, componentwise, order-free) is implemented in
  `src/search/seekstorm/cellpath.rs::aggregate` and law-tested
  (`the_aggregate_over_documents_is_the_componentwise_sum`), but the reference's answers
  are a count and a top ten, so this run reports no aggregate. Where it would go: a
  per-query total over the top ten's score cells, next to the bounds the run already
  records per query.
* `box-run`'s own disk guard refused one build during this session (the box fell to
  5.6 GB free against a 6 GB script guard and a documented 12 GB guard). **The guard was
  not lowered.** The space that was freed was only what this slice created (the copied
  corpus, the re-built reference indexes, this lane's own target directory).

**Requests — changes to files I do not own.**

1. `Cargo.toml` / `Cargo.lock`: add `proptest` to `[dev-dependencies]`
   (`proptest = "1"`, MIT OR Apache-2.0, per `caretaker/docs/practices/testing-toolkit.md`).
   The property tests for the cell laws are in the harness today as **deterministic
   seeded generators** (the same law, the same generated inputs, reproducible from the
   seed in the test), because rule 1 of the plan forbids touching `Cargo.toml`. With
   `proptest`, `src/search/seekstorm/tests.rs` becomes `proptest!` blocks with shrinking,
   and the persisted counterexamples become regression files.
2. `webfold-ai/iotadb`: the storage rule says the index and its vocabulary live in
   iotaDB (`PostingIndex`, the BM25 face, the tables). The **cell path's postings are
   cells, not `(doc_id, tf)` pairs** — iotaDB's `PostingIndex` stores the float postings,
   so a cell path in production needs an iotaDB change that is outside this slice. The
   harness's cell postings are transient and in RAM; they are the measurement instrument,
   not a new store.
3. The reference repository (`sbg-seekstorm`): to let the reference's **own** client
   drive webfold in the reference's lane, the lane needs one engine directory
   (`engines/webfold-postings/` with a `Makefile` whose `serve` runs
   `webfold_seekstorm serve <idx>`). This slice did not touch that repository; it ran the
   protocol with the same client method instead, and the harness speaks the protocol
   byte-for-byte, so the engine directory is a two-line addition whenever the owner wants
   it.
