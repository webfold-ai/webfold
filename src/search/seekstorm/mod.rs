//! The seekstorm reference protocol, run against webfold's own index.
//!
//! This is the measurement instrument for Q4 of
//! `webfold-dag/planning/query-side-instruments.md`: "which documents answer this
//! query?" is a **ranking among candidates**, and the law that licenses it is the one
//! webfold already owns — **BM25 over the postings** (`webfold::postings` +
//! `iotadb_bm25`, the one formula) and the **exact RRF fusion** (`webfold::rrf`).
//! No Gram, no ridge: those answer a different question, and the plan says so.
//!
//! # The protocol, exactly
//!
//! The reference is the search-benchmark-game (`SeekStorm/search-benchmark-game`, a fork of
//! `quickwit-oss/search-benchmark-game`): the English Wikipedia corpus, the AOL query set,
//! three query shapes and three modes. The wire protocol is one line per query:
//!
//! ```text
//! <COMMAND>\t<query>
//! ```
//!
//! and one integer line back. `COUNT` is the number of matching documents, `TOP_10` is the
//! literal `1` (the reference throws the ten ids away and keeps the time), and
//! `TOP_10_COUNT` is the count again, computed alongside the top ten. An unknown command
//! answers `UNSUPPORTED`.
//!
//! The query string carries the shape, the way the reference's query parser reads it:
//! `+a +b` is an intersection, `a b` is a union, `"a b"` is a phrase, and `+"a b" +c` is an
//! intersection whose first clause is a phrase.
//!
//! # The three arms
//!
//! | arm | what it ranks | the law |
//! |---|---|---|
//! | `postings-bm25` | the query's own candidate set, by BM25 over the postings | `iotadb_bm25::term` |
//! | `postings-bm25-alt` | the *other* reading of the same query (loose where the query is strict, strict where it is loose) | the same formula |
//! | `rrf-exact` | the two arms fused by the exact RRF | `rrf::rrf_fuse_exact` |
//!
//! # The storage rule
//!
//! The durable index is iotaDB's (`PostingIndex`, the BM25 face, the tables) and lorelake
//! holds the artifacts. **This harness creates no store and no `HashMap` of its own as
//! primary state**: it builds a *transient* measurement index out of webfold's existing
//! `postings::Postings` structure, and the vocabulary map is a lookup table over that
//! structure, not a second index. The iotaDB engine is the **baseline arm** of the
//! reference run, measured on the same corpus and the same host.
//!
//! # What this module is not
//!
//! It is not a search engine and it is not wired into the server. It is the instrument:
//! the thing that produces a number with an evidence row next to it.

pub mod bench;
pub mod cellpath;
pub mod corpus;
pub mod index;
pub mod protocol;
pub mod query;

#[cfg(test)]
mod tests;
