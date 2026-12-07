//! The BM25 parity dump over a fixed corpus and a fixed query set, for every BM25 call site in webfold.
//!
//! Run it on the old tree and on the new tree and diff the two dumps: a scoring change becomes visible rather than
//! suspected.
//!
//!   cargo run --release --example bm25_parity_webfold -- <corpus_dir> <queries_file>
//!
//! The dump itself lives in `webfold::bm25_parity`, so the example and the test that pins it read the SAME code.
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let corpus = PathBuf::from(&args[1]);
    let queries = PathBuf::from(&args[2]);
    print!("{}", webfold::bm25_parity::dump(&corpus, &queries));
}
