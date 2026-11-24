//! Ranking dump for webfold's BM25 call sites over a fixed corpus and query set, used to show that
//! moving the BM25 formula into `iotadb-bm25` changed no ranking. Run the same file on the old and
//! the new tree and diff the output.
//!
//!   cargo run --release --example bm25_parity_webfold -- <corpus_dir> <queries_file>
//!
//! Paths covered: `folder::Index` (folder.rs), `folder_ix::Engine` (folder_ix/rank.rs),
//! `doctree::DocTree` (doctree/mod.rs), `corpus::doctree::NodeIndex` (corpus/doctree.rs).
//! Output: `<path>\t<query#>\t<rank>\t<item>\t<score_bits_hex>`.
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
    }
}
