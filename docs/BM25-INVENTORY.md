# The BM25 inventory, and what became THE implementation

Owner decision (Orca item 59): **one BM25**, and no separate services, crates or binaries for kleis, memoryfold or
lorelake. This document is the first half of that decision: what every BM25-family scorer in this repository is, which
one survives, what the others do that it cannot do, and what folding kleis, memoryfold and lorelake into the main crates
would break. The service split is **reported here, not changed here**: it is a design change with a migration each, and
it gets its own slice with this inventory as its input.

Every claim carries its grade (`tested` / `measured` / `anchor`), per `AGENTS.md` §3. A number from documentation is a
hypothesis until it is re-measured; the numbers below were measured on the build box against this repository's own
documentation as the corpus.

---

## 1 · The inventory

Seven places in this repository score documents with a BM25-family formula, plus three that look like scorers and are
not. The table is what the counting found; the "was" column is what the code did before this branch.

| # | file · symbol | who calls it | corpus it serves | what it does differently | parity / reference test |
|---|---|---|---|---|---|
| 1 | `src/folder.rs:256` `Index::query` | `folder::search_folder_hybrid_cached` (the BM25 + embedding arm of `webfold folder-search` and the MCP `webfold_folder_search`); `folder::search_folder` and `search_folder_cached` delegate to #2 instead | a local folder, split into 25-line passages | BM25 over a **naive postings map** (`HashMap<String, Vec<(u64, u32)>>`) it keeps itself; document length = the passage's token count; no field weights; top-n by score then passage id | `examples/bm25_parity_webfold.rs` (`folder` arm), `tests/bm25_parity.rs` |
| 2 | `src/folder_ix/rank.rs:55` `search_weighted` | `folder_ix::Engine::query` → `folder::search_folder`, `folder::search_folder_cached`, the resident `folder_ix::serve` process | the same folder, from the saved memory-mapped index | BM25 **plus** a positional and proximity boost on top, in units of the summed idf; the boost needs each word's position in the text; document length = the chunk's token count | `examples/bm25_parity_webfold.rs` (`folder_ix` arm), `tests/bm25_parity.rs`, `src/folder_ix/tests.rs` |
| 3 | `src/doctree/mod.rs:1318` `DocIndex::score` | `DocTree::search` → `search::answer::rank_with`'s tree walk | a Markdown document tree (PageIndex-shaped) | BM25 with **field weights**: title·3 + summary·2 + subtree body·1, plus every descendant's title and summary; document length = the **body** term count only (the weighted tf is not in the length); a beam walk and MMR on top | `examples/bm25_parity_webfold.rs` (`doctree` arm), `tests/bm25_parity.rs`, `src/doctree/tests.rs` (ported from memoryfold) |
| 4 | `src/corpus/doctree.rs:152` `NodeIndex::search` | **no production caller** (its own tests and the parity measurement only) | the corpus API's sources, as paragraphs | BM25 over node **summaries only** (no title, no subtree); postings in the **compressed** shape (`src/corpus/postings.rs`: frequency-grouped, delta + varint doc ids); `idf * tf_norm` as two calls rather than one `term`; sorts with `partial_cmp`, so a NaN would break the order | `examples/bm25_parity_webfold.rs` (`corpus_tree` arm), `tests/bm25_parity.rs`, `src/corpus/doctree.rs` unit tests |
| 5 | `src/arxiv/index.rs:143` `PaperIndex::search` | `arxiv::warm` and the arXiv search surface | arXiv papers | BM25 with the **title weighted ×2** and the authors' names indexed; document length = the **weighted** token count, so the length norm counts the title twice | `examples/bm25_parity_webfold.rs` (`arxiv` arm), `tests/bm25_parity.rs`, `src/arxiv/index.rs` unit tests |
| 6 | `src/search/answer.rs:219` `PassageIndex::scores` | `search::answer::rank` → the answer engine and the MCP answer tools | fetched pages, split into passages of ≤120 words | BM25 over passages, **plus** a phrase bonus (×1.25 when the query's words appear together in order); the passages' **word count** (not the term count) is the length | `examples/bm25_parity_webfold.rs` (`answer` arm), `tests/bm25_parity.rs` |
| 7 | `src/postings.rs:190` `Postings::bm25_score` | **no production caller in this repository** (a public API "other crates can build on"; `crawl_index::postings()` exports the structure) | whatever a caller builds | the postings structure (`term → sorted (doc_id, tf)`) with one scoring call | `src/postings.rs` unit tests only |
| — | `src/iotadb/posting.rs:157` `PostingClient::bm25` | `src/search/service/index.rs` (the search service) | the iotaDB posting face | **no formula**: an HTTP client for the iotaDB server's `GET /<table>/bm25` | `src/iotadb/posting.rs` tests |
| — | `src/crawl_index.rs:741` | the crawl index's own search | the crawl index | **not BM25**: boundary matches over the query's term count, `b / u.ln_1p()` | `src/crawl_index/tests.rs` |
| — | `src/search/rerank.rs:95` | the rerank arm of the search service | the fetched text of the candidates | **not BM25**: a TF-IDF cosine reranker — but it carries its **own idf**, `((1 + n) / (1 + df)).ln() + 1`, which is not iotaDB's idf. A second idf, in a different family | `src/search/rerank.rs` unit tests |

### The four tokenisers, which is the defect

The scorers above did not agree on what a term is. That is the disagreement the owner rule names, and it is a retrieval
defect that looks like a ranking regression.

| rule | where | what it did differently |
|---|---|---|
| two or more **characters** | `folder.rs`, `folder_ix`, `arxiv/index.rs` | the majority rule |
| two or more **bytes** | `doctree/mod.rs`, and `search/answer.rs`, which indexed with it | kept a one-character non-ASCII run (`é` is two bytes); lowercased ASCII only, so `Ünïcode` stayed capitalised |
| three or more bytes | `search/service/index.rs:167`, `bin/webfold_mcp.rs:2506` | the crawl-index path: not a BM25 scorer, and out of scope here |
| none | `search/answer.rs::words` | every alphanumeric run — which answers "how long is this passage", not "which terms are these" |

**The winner of the tokeniser rule is the one the majority of the scorers already used**: a maximal run of alphanumeric
characters, two or more characters long, lowercased. It now lives in `src/lexical.rs` and every BM25 scorer calls it.

---

## 2 · Which implementation is THE one

**The formula is iotaDB's.** `iotadb-bm25` (crate `iotadb-bm25`, in the `webfold-ai/iotadb` workspace) owns `K1`, `B`,
`idf`, `tf_norm` and `term`. Every scorer in the table above calls it; there is no second copy of the formula in this
repository, and `tests/search_platform.rs::the_one_bm25_formula_stays_in_iotadb` says so (grade: **tested**).

**The tokeniser is this repository's.** `src/lexical.rs` owns it, and
`tests/search_platform.rs::the_one_tokeniser_stays_in_one_place` keeps it there (grade: **tested**).

**What survives as "a scorer" is deliberately plural.** One BM25 *formula* does not mean one BM25 *pipeline*: a field
weight, a length unit, a pruning rule and a tie-break are decisions about the corpus, not about the formula, and two
of them (the document tree's title·3 + summary·2 + body, the arXiv title ×2) carry real ranking signal. Merging them
would be a quality decision with no measurement behind it, so this slice does not make it. The inventory above is the
input to that decision.

### The evidence for the change that was made (measured, not asserted)

Frozen corpus: **10 documents of this repository's own documentation** (`tests/data/bm25-corpus/`, 476 KB), **15 fixed
queries** (`tests/data/bm25_queries.txt`), **872 ranking rows** over six pipelines. The dump is
`webfold::bm25_parity::dump`; the expected dump is committed at `tests/data/bm25_parity_expected.tsv`, re-recorded on
2026-12-08 over the corpus re-frozen from the published documentation (Orca item 59). The tokeniser-consolidation pair of
PR #279, recorded over the previous corpus, is kept as `tests/data/bm25_parity_pre.tsv` and `tests/data/bm25_parity_post.tsv`.

| pipeline | rows | items and ranks | score bits |
|---|---|---|---|
| `folder` | 150 | unchanged | **identical** |
| `folder_ix` | 150 | unchanged | **identical** |
| `arxiv` | 123 | unchanged | **identical** |
| `corpus_tree` | 150 | unchanged | **identical** (untouched pipeline: the control) |
| `doctree` | 149 | unchanged (149/149 the same items at the same ranks) | moved by at most **8.6e-4** relative |
| `answer` | 150 | unchanged (150/150 the same items at the same ranks) | moved by at most **2.3e-4** relative |

**The cause of the delta, named:** the old byte-counting tokeniser admitted a one-character non-ASCII run as a term;
the frozen corpus carries one (`µ`, in `DOD-REGISTER.md`). The documents holding it changed length, so the length
normalisation moved every score a little. The **ranking did not move at all**.

So: the change is behaviour-preserving where the rules already agreed, and it removes a disagreement where they did
not. `tests/bm25_parity.rs` pins both halves — the live dump against the recorded one, and the recorded delta against the
pre-move dump (which pipelines may differ, and that inside those two the ranking is unchanged). Grade: **tested**.

### What each of the others does that the winner cannot do

| loser | what it does that the winner cannot | port it, or change the caller |
|---|---|---|
| `folder.rs`'s own postings map | keeps a postings map next to the saved vectors, so the **hybrid** arm (BM25 + embedding, fused by RRF) can score a passage and embed the same passage | **caller**: point the hybrid arm's BM25 half at `folder_ix::Engine` (the engine already answers the same query and already carries the positional boost) and keep the vectors where they are. The postings map goes with it. Not done in this slice: it changes the hybrid ranking and needs its own parity row. |
| `folder_ix`'s positional boost | adds a proximity score in units of the summed idf | **port**: the boost needs each word's position in the text, which is `lexical::tokenize_with_positions` — it survives the consolidation |
| `doctree`'s field weights | title·3 + summary·2 + body, and the length norm over the body only | **port**: they are decisions about the tree, not about the terms. They stay where they are. |
| `corpus/doctree.rs`'s compressed postings | the frequency-grouped, delta + varint postings | **port**: the codec (`src/corpus/postings.rs`) is the compression work, and it is the one piece of the BM25 estate here that is **written but unused** — see §5 |
| `arxiv`'s title weight ×2 and its stopwords | weights the title twice and drops the stopwords | **port**: a field weight and a field filter are not a tokeniser; the arXiv index keeps both |
| `answer`'s phrase bonus | ×1.25 when the query's words appear together | **port**: it is a ranking signal over the passages, not a term rule |
| `postings.rs::bm25_score` | nothing the others lack; it is the postings structure with one scoring call | **delete or move**: with no production caller it is a second place a BM25 score is written. The structure stays (`crawl_index::postings()` exports it, `arxiv` and `answer` use it); the scoring call is the piece that has no home. |
| `search/rerank.rs`'s idf | a TF-IDF cosine arm with its own idf | **different family**: it is not BM25 and the owner rule is about BM25. It stays, and it is named here so it is not mistaken for a fifth BM25. |
| `search/service/index.rs` and `bin/webfold_mcp.rs`'s three-byte tokeniser | the crawl-index path's query terms | **different path**: the crawl index does not score with BM25 (boundary matches, `b / u.ln_1p()`). Out of scope here; named so the next slice starts from the list rather than from a guess. |

---

## 3 · The service split: kleis, memoryfold, lorelake (reported, NOT changed)

The owner wants no separate binaries or crates. Each of these three is a different shape of thing, and the cost of
folding them in is different too. **Nothing below was changed by this slice.**

### kleis — a separate CRATE, consumed in-process; not a service, not a binary here

| what | where |
|---|---|
| the crate | `kleis`, from the `webfold-ai/iotadb` workspace at rev `deb7b7ad` (the public main after the history rewrite), an **optional** dependency behind the `secrets` feature (`Cargo.toml:204`) |
| who calls it | `src/secrets.rs` (TOTP codes from sealed secrets), `src/cdp/login.rs` + `src/cdp.rs` (a sealed login credential), the MCP tools `webfold_totp` and `webfold_login` |
| durable state | a **sealed credential store on disk**: `WEBFOLD_KLEIS_DIR` (the directory), `WEBFOLD_KLEIS_SEED_FILE` / `WEBFOLD_KLEIS_SEED` (the operator's master seed), `WEBFOLD_KLEIS_TENANT` (the tenant). The store takes an exclusive lock while the server runs (`docs/SELF-HOSTING.md:48`) |
| is it a service? | **No.** There is no kleis daemon in this repository. It is a library, unsealed in-process, and the sealed directory is the only durable secret state webfold holds |
| what folding it in would break | (1) the `secrets` feature's optional dependency and the feature matrix (the `secrets` feature is part of the supported build set: `native,secrets,osint`); (2) the `WEBFOLD_KLEIS_*` environment contract, which the self-hosting guide and the deployment recipes depend on; (3) the **on-disk sealed store format** — the sealed directory is operator data, and a format change is a migration of every operator's secrets; (4) the in-process unseal: the seed never leaves the process, and a network boundary would change that; (5) the source-release boundary: the sealed store is the only durable secret state, so it is the most sensitive thing this crate ships |

### memoryfold — not a crate here at all; a COPY of its document tree

| what | where |
|---|---|
| the crate | **not a dependency of this repository.** The `memoryfold` crate lives in the `webfold-ai/iotadb` workspace (its store: `RoomStore`/`Drawer`/`Decision`) |
| what is here | `src/doctree/mod.rs` is a **whole-module port** of memoryfold's `src/doctree.rs` (rev `bec19e1`, MIT OR Apache-2.0), and `src/doctree/tests.rs` is its tests. Before this branch it carried **memoryfold's own tokeniser**, copied so the scores would agree with memoryfold's; this branch replaced it with the one tokeniser, so the copy no longer has a rule of its own |
| who calls it | `search::answer::rank_with` — the answer engine's tree walk |
| durable state | none: the tree is derived from the page's Markdown on every query |
| what folding it in would break | (1) the answer engine's tree walk would depend on memoryfold's heavy dependency set, which is why the module was ported in the first place; (2) the port carries memoryfold's PageIndex provenance and its tests, and deleting the port without moving the tests loses the coverage; (3) memoryfold's own copy is in a **different repository**, so this is a two-repository change, not one |

### lorelake — not in this repository at all

| what | where |
|---|---|
| the crate | lorelake is a **type and a service in the `webfold-ai/iotadb` workspace**: the S3-compatible lake service (the `iotalake` binary), the durable storage behind the row, column, posting, vector and edge faces |
| what is here | nothing but a doc mention (`src/osint/mod.rs:42`). There is no lorelake code, no lorelake binary and no lorelake deployment in this repository |
| who calls it | nobody here. webfold calls the **iotaDB** server's faces over HTTP (`src/iotadb/posting.rs`) and the lake is that server's storage |
| durable state | the lake's own data directory — the durable state of every face |
| what folding it in would break | this repository cannot fold in something it does not contain. The decision that is actually on the table is in the iotaDB repository: the lake is a **separate binary** (`iotalake`) with a separate deployment, a separate durable store and its own proof and assurance programme (`iotadb-lake-s3-assurance`). Folding that binary into the iotaDB server means one process serving the faces **and** the S3 gateway, which collides with the assurance boundary that exists because the lake is a separate, independently verifiable component |

**The honest summary of the split:** in this repository there is no separate kleis service, no separate memoryfold crate
and no lorelake at all. The three names are three *shapes* of the same question, and they live in other repositories.
Folding them in is therefore a set of migrations in those repositories — with the migration named in each case above —
and this slice's contribution is that the inventory is now written down instead of guessed at.

---

## 4 · What this slice did NOT change (the next slice's input)

* The field weights, length units, pruning and tie-breaks of the six pipelines. They are decisions about a corpus, and
  merging them needs a quality measurement on a real corpus, not a parity dump.
* The postings **representations**: `folder.rs` keeps a `HashMap<String, Vec<(u64, u32)>>`, `postings.rs` and `answer.rs`
  keep a `BTreeMap<String, Vec<Posting>>`, `folder_ix` keeps its own memory-mapped format, `doctree` keeps a per-node term
  table, and only the **unused** corpus index keeps the compressed one. One representation is the next slice.
* `src/corpus/doctree.rs` and `src/corpus/postings.rs` have **no production caller** in this repository: the corpus
  API's serving path is not here. Deleting them, or moving the compressed postings onto the index people use, is a
  decision with a caller to check first.
* `src/postings.rs::bm25_score` has no production caller either.
* The three-byte tokenisers on the crawl-index path (`search/service/index.rs`, `bin/webfold_mcp.rs`).
* `src/search/rerank.rs`'s own idf: a second idf, in a different family.

---

## 5 · The compression question, with numbers

"Compressed etc" for the survivor means: the postings representation the scorers that people actually use keep in the
naive shape, and the compressed shape that is already written sitting on an index nobody calls.

**The codec exists.** `src/corpus/postings.rs` implements the frequency-grouped, delta + varint doc-id postings of
exa.ai/blog/bm25-optimization: the frequency stored once per group, doc ids as deltas in variable-length encoding, a
reserved zero separator (safe because every encoded id is shifted by +1), a singleton special case for a term in exactly
one document, and one flat buffer so a term costs an (offset, len) pair instead of a `Vec` header.

**What it buys, measured** (grade: **measured**, build box, `webfold::bm25_parity::index_sizes` over the
frozen corpus of 10 documents and 33,145 postings):

| shape | bytes | per posting |
|---|---|---|
| naive `(doc_id: u32, freq: u16)`, padded | 198,870 | **6.000 B** |
| encoded (frequency-grouped, delta + varint) | 67,289 | **2.030 B** |
| saving | 131,581 | **66.2 %** |

**What it would trade.** The encoded shape is not free, and the trade is specific:

* **Decode cost at query time.** Every posting list is scanned end to end, so the saving is paid back in decoding on
  every query that touches the term. The codec is built for that (streaming decompression is free when the query path
  scans the list anyway), but a scorer that looks postings up **one doc at a time** — `postings::bm25_score` does
  exactly that — would get slower, not faster, on the encoded shape. That is a caller to change, not a format to
  change.
* **Random access.** A varint delta chain must be walked from the group start to reach a doc id, so a random lookup
  into the middle of a list is O(position). The naive shape is O(1) per lookup and O(n) to build; the encoded shape is
  O(n) to decode and O(1) per doc **once decoded**.
* **Frequency clamping.** Frequencies above 15 are clamped, on the observation (not a measurement of ours) that beyond
  that a frequency adds almost nothing to the ranking. That is a small, deliberate loss of fidelity, and it is the one
  place where the compressed shape changes a score.
* **Build cost.** The naive shape is a push per posting; the encoded shape sorts, groups and encodes. Building an
  index is slower; querying it is where the saving lands.

**So the compression slice is:** put the compressed postings on the index the production paths use (the folder index
and the answer engine's passages are the two that grow with the corpus), and delete the copy nobody calls. The
measurement says the shape is worth 66 % of the postings bytes on our own text; what it costs is named above, and the
per-doc lookup caller is the one to change first.

---

## 6 · The receipts

| claim | grade | where it is |
|---|---|---|
| the formula is iotaDB's and there is no second copy | **tested** | `tests/search_platform.rs::the_one_bm25_formula_stays_in_iotadb` |
| the tokeniser is this repository's and there is no second rule | **tested** | `tests/search_platform.rs::the_one_tokeniser_stays_in_one_place` |
| six scorers rank the frozen corpus as recorded | **tested** | `tests/bm25_parity.rs` (3 tests) |
| the recorded delta is confined to `doctree` and `answer`, and inside those the ranking did not move | **tested** | `tests/bm25_parity.rs::the_recorded_delta_is_confined_to_the_two_pipelines_that_changed` |
| the compression saving on our own text | **measured** | `webfold::bm25_parity::index_sizes`, 198,870 → 67,289 bytes over 33,145 postings |
| the dump is deterministic (the answer pipeline ranks on a worker pool) | **tested** | `tests/bm25_parity.rs::the_dump_is_deterministic` |

The formula guard was **red on `main`** before this branch: it flagged the SSIM constant `K1` in
`src/crates/webfold-qa/src/visual/ssim.rs` and the iotaDB HTTP client's `fn bm25` in `src/iotadb/posting.rs` — two false
positives, measured by running the base commit's copy of the guard against the base tree on the build box (5 passed, 1
failed). A guard that cries wolf gets switched off, so it was narrowed to the **formula's** shapes in the same PR that
relies on it.
