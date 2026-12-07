//! The search platform's load-bearing invariants, asserted by the engine's own gate.
//!
//! The search roadmap (`docs/SEARCH-ROADMAP.md`) is a plan over pieces that mostly
//! exist: the retrieval metrics are `src/search/eval.rs`, the fusion is
//! `src/search/consensus.rs`, the capture sink is `src/warc/`, the one BM25 formula
//! is iotaDB's, the run/metric/lineage store is `iotadb::experiment`, the statistics
//! are `statfold`. What is missing is the wiring, and wiring drifts when the pieces
//! it is made of drift.
//!
//! So this file holds the claims that must not rot:
//!
//! * one BM25 formula, owned by iotaDB (a second copy would silently score differently);
//! * the labelled query set stays well-formed and does not shrink (every sweep is
//!   measured against it, so a silently smaller set invalidates every comparison);
//! * the measurement loop stays reachable (the `search-eval` command is the only thing
//!   that produces the numbers);
//! * the search stack stays ours - no external search or vector service in the
//!   manifest, because the self-host story depends on it;
//! * the capture surface stays present, because "collect it all" needs somewhere to
//!   collect into;
//! * the roadmap stays written down.
//!
//! It is a test rather than a script so it runs in the same gate as correctness and
//! cannot be skipped by anyone with build access. If a claim genuinely stops being
//! true, delete its assertion in the same commit that explains why - do not leave it
//! commented out.

use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn read(rel: &str) -> String {
    let path = repo_root().join(rel);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{} must be readable: {e}", path.display()))
}

fn exists(rel: &str) -> bool {
    repo_root().join(rel).exists()
}

/// Every file under `root` with the given extension, as (repo-relative path, text).
fn files_with_extension(root: &str, ext: &str) -> Vec<(String, String)> {
    let base = repo_root();
    let mut out = Vec::new();
    let mut stack = vec![base.join(root)];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "target" || name == ".git" || name == "node_modules" {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|x| x == ext) {
                let rel = path
                    .strip_prefix(&base)
                    .unwrap_or(path.as_path())
                    .to_string_lossy()
                    .to_string();
                if let Ok(text) = std::fs::read_to_string(&path) {
                    out.push((rel, text));
                }
            }
        }
    }
    out.sort();
    out
}

/// One BM25 formula.
///
/// Owner rule (2026-11-16): iotaDB owns BM25; webfold scores through it. A second
/// copy of the formula in webfold would make webfold's own ranking and iotaDB's
/// disagree for the same corpus, and the disagreement would look like a retrieval
/// regression.
#[test]
fn the_one_bm25_formula_stays_in_iotadb() {
    let manifest = read("Cargo.toml");
    assert!(
        manifest.contains("iotadb-bm25"),
        "the manifest no longer depends on iotaDB's BM25. One formula, owned by iotaDB; \
         webfold scores through it."
    );
    for (rel, text) in files_with_extension("src", "rs") {
        // A local formula, not a local *mention*: a test named `bm25_prefers_...` is not
        // a second BM25, and re-exporting iotaDB's constants (`pub const K1: f32 =
        // iotadb_bm25::K1 as f32;`) is the one formula, not a copy of it. So: the file
        // must either call `iotadb_bm25::` or not carry BM25 machinery at all.
        //
        // The shapes below are the FORMULA's shapes, not the word "bm25": the saturation
        // and length normalisation (`tf_norm`), the idf and term helpers, a parameters
        // struct, a score helper. `fn bm25(` is a NAME and was dropped from this list:
        // `src/iotadb/posting.rs` has one and asks the iotaDB server for a ranking over
        // HTTP -- a client, not a scorer. A file that COMPUTES the formula has one of the
        // shapes above.
        //
        // The whole list is also gated on the file mentioning BM25 at all, because
        // `const K1` is also the SSIM constant in `src/crates/webfold-qa/src/visual/ssim.rs`
        // and that file is not a ranker. (This guard was RED on main for that reason, and
        // for the client above: both were false positives, and a guard that cries wolf
        // gets switched off.)
        let talks_bm25 = text.contains("bm25") || text.contains("BM25");
        let mentions = talks_bm25
            && (text.contains("struct Bm25")
                || text.contains("struct BM25")
                || text.contains("tf_norm")
                || text.contains("fn bm25_score")
                || text.contains("fn bm25_term")
                || text.contains("fn bm25_idf")
                || text.contains("fn bm25_tf_norm")
                || text.contains("const K1"));
        let uses_iotadb = text.contains("iotadb_bm25::");
        let local = mentions && !uses_iotadb;
        let foreign = text.contains("bm25::") && !uses_iotadb;
        assert!(
            !(local || foreign),
            "{rel} appears to carry its own BM25. The formula lives in iotaDB (`iotadb-bm25`); \
             call it instead of copying it."
        );
    }
}

/// One tokeniser.
///
/// Owner rule (2026-11-16): iotaDB owns the BM25 formula; webfold scores through it. The formula was the first
/// half of that rule; the second half is the tokeniser, because a term set that differs between two scorers of the
/// same corpus is a retrieval defect that looks like a ranking regression. Before this, four tokenisers sat on the
/// BM25 path with four rules (two characters, two bytes, three bytes, none) and the copies drifted.
#[test]
fn the_one_tokeniser_stays_in_one_place() {
    // The scorers on the BM25 path. Every one of them must take its terms from the one module.
    const SCORERS: &[&str] = &[
        "src/folder.rs",
        "src/folder_ix/build.rs",
        "src/arxiv/index.rs",
        "src/doctree/mod.rs",
        "src/doctree/pyramid.rs",
        "src/search/answer.rs",
    ];
    for rel in SCORERS {
        let text = read(rel);
        assert!(
            text.contains("lexical::tokenize"),
            "{rel} does not take its terms from `crate::lexical`. The tokeniser lives in ONE place \
             (`src/lexical.rs`): a term is a run of alphanumeric characters, two or more characters long, \
             lowercased. A local copy is a scorer that disagrees with the others on the same text."
        );
        assert!(
            !text.contains("is_alphanumeric"),
            "{rel} splits text on non-alphanumeric characters itself, so it defines its own terms. \
             `crate::lexical::tokenize` is the one tokeniser; a field's own filter (a stopword list, a field \
             weight) is a decision about the TERMS, not about how a term is cut."
        );
    }

    // The one module defines them, once.
    let lexical = read("src/lexical.rs");
    for home in [
        "pub fn tokenize(",
        "pub fn tokenize_with_positions(",
        "pub fn words(",
    ] {
        assert!(
            lexical.contains(home),
            "src/lexical.rs must define `{home}`"
        );
    }
}

/// The labelled query set is the yardstick every sweep is measured against.
///
/// It must stay well-formed (a query with no relevant slot scores zero and would drag
/// the mean down silently) and it must not shrink (a smaller set invalidates every
/// comparison made against the old one).
#[test]
fn the_labelled_query_set_is_kept() {
    let raw = read("tests/data/search-eval-queries.json");
    let queries: Vec<serde_json::Value> =
        serde_json::from_str(&raw).expect("the labelled query set must be valid JSON");
    assert!(
        queries.len() >= 41,
        "the labelled query set has {} queries; it had 41 on 2026-11-17. A silently smaller \
         set invalidates every comparison made against the old one.",
        queries.len()
    );
    let mut seen: Vec<String> = Vec::new();
    let mut kinds: Vec<String> = Vec::new();
    for q in &queries {
        let query = q
            .get("query")
            .and_then(|v| v.as_str())
            .expect("every labelled query has a query string");
        let relevant = q
            .get("relevant")
            .and_then(|v| v.as_array())
            .expect("every labelled query has a relevant array");
        assert!(
            !relevant.is_empty(),
            "the query {query:?} has no relevant slot; it would score zero against every \
             system and drag the mean down silently."
        );
        assert!(
            !seen.iter().any(|s| s == query),
            "the query {query:?} appears twice in the labelled set; a duplicate re-weights it."
        );
        seen.push(query.to_string());
        if let Some(kind) = q.get("kind").and_then(|v| v.as_str()) {
            kinds.push(kind.to_string());
        }
    }
    for kind in [
        "tech", "au", "fact", "academic", "health", "science", "general",
    ] {
        assert!(
            kinds.iter().any(|k| k == kind),
            "the labelled set has no {kind:?} queries; the slice would go unmeasured."
        );
    }
}

/// The measurement loop stays reachable.
///
/// `webfold search-eval --queries <file>` is the only thing in the tree that produces
/// the retrieval numbers. If it stops being a command, every comparison in the
/// roadmap is being made by hand and not recorded.
#[test]
fn the_measurement_loop_is_reachable() {
    let cli = read("src/cli/search.rs");
    assert!(
        cli.contains("search-eval"),
        "the `search-eval` command is gone from src/cli/search.rs; the retrieval numbers \
         would have to be produced by hand, and by hand they are not recorded."
    );
    assert!(
        cli.contains("--queries"),
        "the `search-eval` command no longer takes --queries; it cannot be pointed at a \
         labelled set."
    );
    assert!(
        exists("tests/data/search-eval-queries.json"),
        "the labelled query set is gone from tests/data/"
    );
}

/// The search stack stays ours.
///
/// A self-hosted webfold cannot depend on somebody else's search service. If one of
/// these appears in the manifest, the self-host story is false.
#[test]
fn the_search_stack_stays_ours() {
    // Only dependency declarations are inspected: a comment that says "not meilisearch"
    // is not a dependency and must not trip the guard.
    let deps: Vec<String> = read("Cargo.toml")
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with('#') && !l.starts_with('[') && l.contains('='))
        .map(str::to_lowercase)
        .collect();
    for service in [
        "meilisearch",
        "tantivy",
        "elasticsearch",
        "qdrant",
        "pinecone",
        "weaviate",
        "typesense",
    ] {
        assert!(
            !deps
                .iter()
                .any(|l| l.starts_with(&format!("{service} "))
                    || l.starts_with(&format!("{service}="))),
            "the manifest declares a dependency on `{service}`. The search and vector stack \
             is iotaDB's (the BM25 face, the vector face, the meili-compatible surface); a \
             hosted search service would break the self-host story."
        );
    }
}

/// The capture surface stays present.
///
/// "Collect it all" needs somewhere to collect into, and replay needs something to
/// replay from. The WARC writer/reader is the capture; the Parquet sink is the
/// result-table surface.
#[test]
fn the_capture_surface_is_present() {
    for path in [
        "src/warc/mod.rs",
        "src/warc/records.rs",
        "src/warc/reader.rs",
        "src/sink/parquet.rs",
        "src/sink/jsonl.rs",
    ] {
        assert!(
            exists(path),
            "{path} is gone. The capture surface is where a corpus snapshot and a replayed \
             provider response live; without it the retrieval stages cannot be frozen."
        );
    }
}

/// The roadmap stays written down.
///
/// The roadmap is the thing that stops the next agent from re-deciding which engine,
/// which index and which provider. If it is deleted, the decision is lost.
#[test]
fn the_roadmap_is_written_down_in_the_repository() {
    let doc = read("docs/SEARCH-ROADMAP.md");
    for needle in [
        "iotadb::experiment",
        "statfold",
        "0.277",
        "Brave",
        "Common Crawl",
    ] {
        assert!(
            doc.contains(needle),
            "docs/SEARCH-ROADMAP.md must mention {needle}: the plan names the pieces it is \
             built from, the measured baseline it starts from, and the providers it uses."
        );
    }
}
