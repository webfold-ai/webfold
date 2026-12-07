//! Ranking dump for every BM25 call site in webfold over a fixed corpus and query set.
//!
//! The point of this file is that a scoring change is VISIBLE rather than suspected. Run it on
//! the old tree and on the new tree over the same corpus and the same queries, and diff the two
//! dumps: every row is a rank, an item and the exact bits of a score.
//!
//!   cargo run --release --example bm25_parity_webfold -- <corpus_dir> <queries_file>
//!
//! Pipelines covered (each one is a BM25-family scorer in this repository):
//!   `folder`      — `folder::Index` (src/folder.rs): BM25 over line-window passages of a folder.
//!   `folder_ix`   — `folder_ix::Engine` (src/folder_ix/rank.rs): BM25 over the saved index, plus
//!                   the positional/proximity boost on top.
//!   `doctree`     — `doctree::DocTree` (src/doctree/mod.rs): BM25 over the document tree, with
//!                   title·3 + summary·2 + body field weights.
//!   `corpus_tree` — `corpus::doctree::NodeIndex` (src/corpus/doctree.rs): BM25 over node
//!                   summaries, with the compressed postings.
//!   `answer`      — `search::answer::rank` (src/search/answer.rs): BM25 over passages, then the
//!                   family weight and MMR re-selection.
//!   `arxiv`       — `arxiv::PaperIndex` (src/arxiv/index.rs): BM25 over papers, with the title
//!                   field weight.
//!
//! The corpus is this repository's own documentation (frozen under `tests/data/bm25-corpus/`),
//! because a parity row measured on synthetic text proves nothing about the text we rank.
//!
//! Output: `<pipeline>\t<query#>\t<rank>\t<item>\t<score_bits_hex>`.
//!
//! NOTE for anyone changing this file: the tokeniser used to BUILD the corpus-tree summaries
//! (`toks` below) is part of the fixture, not part of the code under test. It must not change
//! between the two runs, or the corpus changes and every row moves for the wrong reason.
use std::path::{Path, PathBuf};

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

/// Fixture tokeniser: alphanumeric runs of two or more CHARACTERS, lowercased. Frozen with the
/// corpus; not the code under test.
fn toks(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.chars().count() >= 2)
        .map(str::to_lowercase)
        .collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(&args[1]);
    let queries: Vec<String> = std::fs::read_to_string(&args[2])
        .expect("read queries")
        .lines()
        .map(str::to_string)
        .filter(|l| !l.trim().is_empty())
        .collect();
    let rel = |p: &Path| p.strip_prefix(&root).unwrap_or(p).display().to_string();

    let folder = webfold::folder::Index::build(&root).expect("folder index");
    let engine = webfold::folder_ix::Engine::open(&root, false).expect("folder_ix engine");
    let files = md_files(&root);
    let texts: Vec<String> = files
        .iter()
        .map(|p| std::fs::read_to_string(p).expect("read md"))
        .collect();
    let trees: Vec<webfold::doctree::DocTree> = texts
        .iter()
        .map(|t| webfold::doctree::DocTree::from_markdown(t))
        .collect();
    let mut nodes = webfold::corpus::doctree::NodeIndex::new();
    for (fi, t) in texts.iter().enumerate() {
        let paras: Vec<&str> = t
            .split("\n\n")
            .map(str::trim)
            .filter(|p| p.len() >= 40)
            .collect();
        let tree = webfold::corpus::doctree::DocTree {
            source_id: format!("f{fi}"),
            nodes: paras
                .iter()
                .enumerate()
                .map(|(i, p)| webfold::corpus::doctree::Node {
                    id: i as u32,
                    parent: None,
                    summary: toks(p),
                    byte_range: (0, 0),
                    heading_path: Vec::new(),
                    children: Vec::new(),
                })
                .collect(),
        };
        nodes.add_tree(&tree, fi);
    }

    // The answer pipeline: one source per corpus file, the file's own Markdown as the page.
    let sources: Vec<webfold::search::answer::Source> = files
        .iter()
        .zip(texts.iter())
        .map(|(p, t)| webfold::search::answer::Source {
            url: format!("file://{}", p.display()),
            title: t.lines().next().unwrap_or_default().trim_start_matches('#').trim().to_string(),
            markdown: t.clone(),
            agree: 1,
        })
        .collect();

    // The arXiv pipeline: one paper per corpus file (its title as the title, its opening prose as
    // the abstract). The paper index weights the title field; the corpus is ours either way.
    let mut papers = webfold::arxiv::index::PaperIndex::new();
    for (fi, t) in texts.iter().enumerate() {
        let mut paper = webfold::arxiv::atom::Paper::bare(&format!("2601.{fi:05}"));
        paper.title = t.lines().next().unwrap_or_default().trim_start_matches('#').trim().to_string();
        paper.abstract_text = t.clone();
        paper.authors = vec![webfold::arxiv::atom::Author {
            name: "Webfold Corpus".to_string(),
            affiliations: Vec::new(),
        }];
        paper.categories = vec!["cs.IR".to_string()];
        papers.add(paper);
    }

    eprintln!("webfold: {} files, {} queries", files.len(), queries.len());

    for (qi, q) in queries.iter().enumerate() {
        for (rank, h) in folder
            .query(q, 10)
            .expect("folder query")
            .iter()
            .enumerate()
        {
            println!(
                "folder\t{qi}\t{rank}\t{}:{}-{}\t{:08x}",
                rel(&h.path),
                h.first_line,
                h.last_line,
                h.score.to_bits()
            );
        }
        for (rank, h) in engine
            .query(q, 10)
            .expect("engine query")
            .iter()
            .enumerate()
        {
            println!(
                "folder_ix\t{qi}\t{rank}\t{}:{}-{}\t{:08x}",
                rel(&h.path),
                h.first_line,
                h.last_line,
                h.score.to_bits()
            );
        }
        let mut th: Vec<(usize, usize, f64)> = Vec::new();
        for (fi, t) in trees.iter().enumerate() {
            for h in t.search(q, webfold::doctree::WalkParams::default()) {
                th.push((fi, h.node_id, h.score));
            }
        }
        th.sort_by(|a, b| b.2.total_cmp(&a.2).then(a.0.cmp(&b.0)).then(a.1.cmp(&b.1)));
        for (rank, (fi, node, s)) in th.iter().take(10).enumerate() {
            println!("doctree\t{qi}\t{rank}\t{fi}:{node}\t{:016x}", s.to_bits());
        }
        let mut nh = nodes.search(&toks(q));
        nh.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        for (rank, (gid, s)) in nh.iter().take(10).enumerate() {
            println!("corpus_tree\t{qi}\t{rank}\t{gid}\t{:08x}", s.to_bits());
        }
        for (rank, p) in webfold::search::answer::rank(q, &sources, 10, 120)
            .iter()
            .enumerate()
        {
            println!(
                "answer\t{qi}\t{rank}\t{}:{}\t{:016x}",
                rel(&files[p.source]),
                p.byte_range.0,
                p.score.to_bits()
            );
        }
        for (rank, h) in papers.search(q, 10).iter().enumerate() {
            println!(
                "arxiv\t{qi}\t{rank}\t{}\t{:08x}",
                h.paper.id,
                h.score.to_bits()
            );
        }
    }
}
