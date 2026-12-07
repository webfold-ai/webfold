//! The BM25 parity dump: every BM25 call site in webfold, ranked over a fixed corpus and a fixed query set.
//!
//! The point of this module is that a scoring change is **visible** rather than suspected. Run it on the old tree
//! and on the new tree over the same corpus and the same queries, and diff the two dumps: every row is a rank, an
//! item and the exact bits of a score.
//!
//! ```text
//! cargo run --release --example bm25_parity_webfold -- <corpus_dir> <queries_file>
//! ```
//!
//! Pipelines covered (each one is a BM25-family scorer in this repository):
//!
//! | pipeline | the scorer | what is different about it |
//! |---|---|---|
//! | `folder` | `folder::Index` (src/folder.rs) | BM25 over line-window passages of a folder |
//! | `folder_ix` | `folder_ix::Engine` (src/folder_ix/rank.rs) | BM25 over the saved index, plus the positional boost |
//! | `doctree` | `doctree::DocTree` (src/doctree/mod.rs) | BM25 over the document tree, with title·3 + summary·2 + body weights |
//! | `corpus_tree` | `corpus::doctree::NodeIndex` (src/corpus/doctree.rs) | BM25 over node summaries, with the compressed postings |
//! | `answer` | `search::answer::rank` (src/search/answer.rs) | BM25 over passages, then the family weight and MMR re-selection |
//! | `arxiv` | `arxiv::PaperIndex` (src/arxiv/index.rs) | BM25 over papers, with the title field weight |
//!
//! The corpus is this repository's own documentation, frozen under `tests/data/bm25-corpus/`, because a parity row
//! measured on synthetic text proves nothing about the text we rank.
//!
//! # The fixture's tokeniser
//!
//! The corpus-tree summaries are built with the tokeniser below. It is part of the FIXTURE, not part of the code under
//! test: it must not change between the two runs, or the corpus changes and every row moves for the wrong reason. The
//! scorers' own tokenisers are the code under test and are not used here.
//!
//! # Reading a row
//!
//! `<pipeline>\t<query#>\t<rank>\t<item>\t<score_bits_hex>`. The score bits are the score's own bit pattern, so a
//! difference of one ULP is visible and not rounded away.

use std::path::{Path, PathBuf};

/// The fixture tokeniser: alphanumeric runs of two or more CHARACTERS, lowercased.
///
/// Frozen with the corpus; not the code under test.
fn fixture_tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.chars().count() >= 2)
        .map(str::to_lowercase)
        .collect()
}

fn md_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).expect("read corpus dir") {
            let p = e.expect("dir entry").path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "md") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// The corpus, read once: the files, their text, and the document-tree index over their paragraphs.
fn corpus_tree(corpus: &Path) -> (Vec<PathBuf>, Vec<String>, crate::corpus::doctree::NodeIndex) {
    let files = md_files(corpus);
    let texts: Vec<String> = files
        .iter()
        .map(|p| std::fs::read_to_string(p).expect("read md"))
        .collect();
    let mut nodes = crate::corpus::doctree::NodeIndex::new();
    for (fi, t) in texts.iter().enumerate() {
        let paras: Vec<&str> = t
            .split("\n\n")
            .map(str::trim)
            .filter(|p| p.len() >= 40)
            .collect();
        let tree = crate::corpus::doctree::DocTree {
            source_id: format!("f{fi}"),
            nodes: paras
                .iter()
                .enumerate()
                .map(|(i, p)| crate::corpus::doctree::Node {
                    id: i as u32,
                    parent: None,
                    summary: fixture_tokens(p),
                    byte_range: (0, 0),
                    heading_path: Vec::new(),
                    children: Vec::new(),
                })
                .collect(),
        };
        nodes.add_tree(&tree, fi);
    }
    (files, texts, nodes)
}

/// The postings sizes of the corpus-tree index over `corpus`: the naive `(doc_id, freq)` shape and the encoded one.
///
/// This is the measurement behind the compression question: what the index costs in the shape it is built in, and
/// what the encoded shape costs for the same postings.
///
/// # Panics
///
/// Panics when the corpus cannot be read.
#[must_use]
pub fn index_sizes(corpus: &Path) -> (usize, usize) {
    let (_, _, nodes) = corpus_tree(corpus);
    (nodes.naive_bytes(), nodes.encoded_bytes())
}

/// The ranking dump over `corpus` and `queries`, as the TSV the example prints and the test compares.
///
/// # Panics
///
/// Panics when the corpus directory or the queries file cannot be read: a parity row that silently covered
/// nothing would be worse than a loud failure.
#[must_use]
pub fn dump(corpus: &Path, queries: &Path) -> String {
    let queries: Vec<String> = std::fs::read_to_string(queries)
        .expect("read queries")
        .lines()
        .map(str::to_string)
        .filter(|l| !l.trim().is_empty())
        .collect();
    let rel = |p: &Path| p.strip_prefix(corpus).unwrap_or(p).display().to_string();

    let folder = crate::folder::Index::build(corpus).expect("folder index");
    let engine = crate::folder_ix::Engine::open(corpus, false).expect("folder_ix engine");
    let (files, texts, nodes) = corpus_tree(corpus);

    let trees: Vec<crate::doctree::DocTree> = texts
        .iter()
        .map(|t| crate::doctree::DocTree::from_markdown(t))
        .collect();

    // The answer pipeline: one source per corpus file, the file's own Markdown as the page.
    let sources: Vec<crate::search::answer::Source> = files
        .iter()
        .zip(texts.iter())
        .map(|(p, t)| crate::search::answer::Source {
            url: format!("file://{}", p.display()),
            title: t
                .lines()
                .next()
                .unwrap_or_default()
                .trim_start_matches('#')
                .trim()
                .to_string(),
            markdown: t.clone(),
            agree: 1,
        })
        .collect();

    // The arXiv pipeline: one paper per corpus file (its title as the title, its body as the abstract). The paper
    // index weights the title field; the corpus is ours either way.
    let mut papers = crate::arxiv::index::PaperIndex::new();
    for (fi, t) in texts.iter().enumerate() {
        let mut paper = crate::arxiv::atom::Paper::bare(&format!("2601.{fi:05}"));
        paper.title = t
            .lines()
            .next()
            .unwrap_or_default()
            .trim_start_matches('#')
            .trim()
            .to_string();
        paper.abstract_text = t.clone();
        paper.authors = vec![crate::arxiv::atom::Author {
            name: "Webfold Corpus".to_string(),
            affiliations: Vec::new(),
        }];
        paper.categories = vec!["cs.IR".to_string()];
        papers.add(paper);
    }

    let mut out = String::new();
    for (qi, q) in queries.iter().enumerate() {
        for (rank, h) in folder
            .query(q, 10)
            .expect("folder query")
            .iter()
            .enumerate()
        {
            out.push_str(&format!(
                "folder\t{qi}\t{rank}\t{}:{}-{}\t{:08x}\n",
                rel(&h.path),
                h.first_line,
                h.last_line,
                h.score.to_bits()
            ));
        }
        for (rank, h) in engine
            .query(q, 10)
            .expect("engine query")
            .iter()
            .enumerate()
        {
            out.push_str(&format!(
                "folder_ix\t{qi}\t{rank}\t{}:{}-{}\t{:08x}\n",
                rel(&h.path),
                h.first_line,
                h.last_line,
                h.score.to_bits()
            ));
        }
        let mut th: Vec<(usize, usize, f64)> = Vec::new();
        for (fi, t) in trees.iter().enumerate() {
            for h in t.search(q, crate::doctree::WalkParams::default()) {
                th.push((fi, h.node_id, h.score));
            }
        }
        th.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)).then(a.1.cmp(&b.1)));
        for (rank, (fi, node, s)) in th.iter().take(10).enumerate() {
            out.push_str(&format!(
                "doctree\t{qi}\t{rank}\t{fi}:{node}\t{:016x}\n",
                s.to_bits()
            ));
        }
        let mut nh = nodes.search(&fixture_tokens(q));
        nh.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        for (rank, (gid, s)) in nh.iter().take(10).enumerate() {
            out.push_str(&format!(
                "corpus_tree\t{qi}\t{rank}\t{gid}\t{:08x}\n",
                s.to_bits()
            ));
        }
        for (rank, p) in crate::search::answer::rank(q, &sources, 10, 120)
            .iter()
            .enumerate()
        {
            out.push_str(&format!(
                "answer\t{qi}\t{rank}\t{}:{}\t{:016x}\n",
                rel(&files[p.source]),
                p.byte_range.0,
                p.score.to_bits()
            ));
        }
        for (rank, h) in papers.search(q, 10).iter().enumerate() {
            out.push_str(&format!(
                "arxiv\t{qi}\t{rank}\t{}\t{:08x}\n",
                h.paper.id,
                h.score.to_bits()
            ));
        }
    }
    out
}
