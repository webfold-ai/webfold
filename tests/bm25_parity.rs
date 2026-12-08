//! The BM25 parity gate: every BM25 call site in webfold, ranked over a fixed corpus, compared to a recorded dump.
//!
//! # What this is for
//!
//! A scoring change must be **visible** rather than suspected. This test ranks six BM25 pipelines over the frozen
//! corpus in `tests/data/bm25-corpus/` with the fixed query set in `tests/data/bm25_queries.txt`, and compares the
//! result, bit for bit, with the recorded dump in `tests/data/bm25_parity_expected.tsv`.
//!
//! The corpus is the repository's own documentation as published on 2026-12-08 (the ten files were re-frozen from
//! `docs/` after the publication scrub, Orca item 59), and `bm25_parity_expected.tsv` was recorded over it with the
//! current scorers (`cargo run --locked --example bm25_parity_webfold -- tests/data/bm25-corpus
//! tests/data/bm25_queries.txt`).
//!
//! The pair `bm25_parity_pre.tsv` / `bm25_parity_post.tsv` is the record of the tokeniser consolidation that came
//! before that re-freeze (PR #279), over the corpus as it was then: `pre` is what the scorers produced with the old
//! byte-counting tokeniser and `post` with the one tokeniser. The second test pins the difference between those two
//! recorded files: it is confined to the two pipelines that indexed with the old tokeniser, and inside those it is
//! the score bits alone -- the items and their ranks are the same. It reads files only; the live comparison is the
//! first test.
//!
//! # The negative control
//!
//! Change the tokeniser rule in `src/lexical.rs` and the first comparison goes red: the dump no longer matches the
//! recorded one. There is no rounding in the comparison, so a one-ULP move is enough.

use std::collections::BTreeMap;
use std::path::Path;

/// The pipeline -> rows map of a dump.
fn rows(dump: &str) -> BTreeMap<String, Vec<Vec<String>>> {
    let mut out: BTreeMap<String, Vec<Vec<String>>> = BTreeMap::new();
    for line in dump.lines() {
        let f: Vec<String> = line.split('\t').map(str::to_string).collect();
        out.entry(f[0].clone()).or_default().push(f);
    }
    out
}

/// The recorded dump, before the tokeniser was consolidated.
fn pre() -> String {
    std::fs::read_to_string(fixture("bm25_parity_pre.tsv"))
        .expect("the pre-move dump must be present")
}

/// The recorded dump after the tokeniser was consolidated, over the corpus as it was before the 2026-12-08 re-freeze.
fn post() -> String {
    std::fs::read_to_string(fixture("bm25_parity_post.tsv"))
        .expect("the post-consolidation dump must be present")
}

/// The recorded dump over the re-frozen corpus: what the live scorers must produce today.
fn expected() -> String {
    std::fs::read_to_string(fixture("bm25_parity_expected.tsv"))
        .expect("the expected dump must be present")
}

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

/// The live dump over the frozen corpus.
fn live() -> String {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/bm25-corpus");
    let queries = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/bm25_queries.txt");
    webfold::bm25_parity::dump(&corpus, &queries)
}

#[test]
fn every_bm25_scorer_still_ranks_the_same() {
    let live = live();
    let want = expected();
    assert_eq!(
        live.lines().count(),
        want.lines().count(),
        "the dump has a different number of rows than the recorded one"
    );
    let got = rows(&live);
    let exp = rows(&want);
    let mut diffs: Vec<String> = Vec::new();
    for (pipeline, exp_rows) in &exp {
        let Some(got_rows) = got.get(pipeline) else {
            diffs.push(format!("{pipeline}: missing from the live dump"));
            continue;
        };
        for (i, (g, e)) in got_rows.iter().zip(exp_rows.iter()).enumerate() {
            if g != e {
                diffs.push(format!("{pipeline} row {i}: {e:?} -> {g:?}"));
            }
        }
    }
    assert!(
        diffs.is_empty(),
        "a BM25 scorer changed its ranking or its scores:\n{}",
        diffs.join("\n")
    );
}

/// The recorded delta of the tokeniser consolidation: the two pipelines that indexed with the old byte-counting
/// tokeniser, and nothing else.
///
/// This is the row that makes the change VISIBLE. The old tokeniser admitted a one-character non-ASCII run as a
/// term; the one rule counts characters, so it does not. The corpus carried such a run, so the documents that hold
/// it changed length, the length normalisation moved every score a little, and the ranking did not move at all.
#[test]
fn the_recorded_delta_is_confined_to_the_two_pipelines_that_changed() {
    let pre = rows(&pre());
    let post = rows(&post());

    let mut changed: Vec<&str> = Vec::new();
    for (pipeline, pre_rows) in &pre {
        let Some(post_rows) = post.get(pipeline) else {
            changed.push(pipeline.as_str());
            continue;
        };
        assert_eq!(
            pre_rows.len(),
            post_rows.len(),
            "{pipeline}: the number of rows changed"
        );
        if pre_rows != post_rows {
            changed.push(pipeline.as_str());
        }
    }
    changed.sort_unstable();
    assert_eq!(
        changed,
        vec!["answer", "doctree"],
        "the set of pipelines whose rows changed since the recorded pre-move dump"
    );

    // Inside those two, the items and their ranks are the same: only the score bits moved.
    for pipeline in ["answer", "doctree"] {
        let pre_rows = &pre[pipeline];
        let post_rows = &post[pipeline];
        for (i, (p, q)) in pre_rows.iter().zip(post_rows.iter()).enumerate() {
            assert_eq!(
                (p[1].as_str(), p[3].as_str()),
                (q[1].as_str(), q[3].as_str()),
                "{pipeline} row {i}: the ranking moved ({}:{} -> {}:{})",
                p[3],
                p[1],
                q[3],
                q[1]
            );
        }
    }
}

/// The dump is deterministic: the same corpus and the same queries give the same rows, run for run.
///
/// The answer pipeline ranks on a worker pool, so this is the assertion that says the pool's schedule does not
/// reach the result.
#[test]
fn the_dump_is_deterministic() {
    assert_eq!(live(), live());
}
