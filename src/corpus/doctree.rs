//! The document-level index: a PageIndex tree, where the DOCUMENT is the unit
//! and BM25 runs over the nodes' summaries.
//!
//! The correction this module encodes: PageIndex belongs at DOCUMENT level,
//! not vector level. We do not embed a document and we do not index one flat
//! row per document. The index IS the tree — each node carries its own summary
//! terms, its own byte range and its own citation — and a query scores NODES,
//! then walks down. That is what makes the answer citable at section
//! granularity for free, because the winning node already knows where it lives.
//!
//! What the measurement already fixed, and this module must not relitigate:
//! the LLM-free tree arm FAILED its registered criterion (recall@5 0.589 vs
//! PageIndex 0.642, paired -0.147, CI [-0.287, -0.007]) and the flat BM25 floor
//! (0.632 / 0.779) beat it. So the tree is for citation granularity and
//! navigation, and the SCORE is BM25 over node summaries — the part that
//! measured well — with the walk deciding WHICH node gets read.
//!
//! `Pyramid::view(k)` is nested by construction (view(k) is a subsequence of
//! view(k+1)), which is what makes the walk budgetable: expansion from a
//! summary level to full text costs a declared number of terms, not an
//! unbounded descent.

use std::collections::HashMap;

/// BM25 parameters. Named, not buried: k1 and b are the two numbers a reader
/// will want to argue with, so they are constants with names.
pub const K1: f32 = iotadb_bm25::K1 as f32;
pub const B: f32 = iotadb_bm25::B as f32;

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: u32,
    pub parent: Option<u32>,
    /// The node's summary terms. A flat, scored, order-preserving selection —
    /// the pyramid's finest view, and nested as the pyramid nests.
    pub summary: Vec<String>,
    /// Inclusive byte range into the extracted text of THIS document.
    pub byte_range: (usize, usize),
    /// Heading path from the document root down to (but excluding) this node.
    pub heading_path: Vec<String>,
    pub children: Vec<u32>,
}

/// One document's tree. The document is the index; this is it.
#[derive(Clone, Debug, PartialEq)]
pub struct DocTree {
    pub source_id: String,
    pub nodes: Vec<Node>,
}

impl DocTree {
    pub fn root(&self) -> Option<&Node> {
        self.nodes.first()
    }

    /// Every node, plus its heading path, flattened — the order a reader walks.
    pub fn walk(&self) -> Vec<(&Node, Vec<String>)> {
        let mut out = Vec::new();
        let mut stack: Vec<(&Node, Vec<String>)> = self
            .root()
            .map(|n| (n, n.heading_path.clone()))
            .into_iter()
            .collect();
        while let Some((node, path)) = stack.pop() {
            out.push((node, path.clone()));
            for &c in node.children.iter().rev() {
                if let Some(child) = self.nodes.get(c as usize) {
                    let mut p = path.clone();
                    p.extend(child.heading_path.iter().cloned());
                    stack.push((child, p));
                }
            }
        }
        out
    }
}

/// A tiny BM25 index over the nodes of many documents. Posting lists are
/// [`crate::corpus::postings::Postings`], so this is the same scoring that
/// measured 0.632 recall@5 — with the representation work that costs 1.3 bytes
/// a doc id instead of 4.
#[derive(Clone, Debug, Default)]
pub struct NodeIndex {
    /// term -> postings of (node_global_id, frequency)
    postings: HashMap<String, crate::corpus::postings::Postings>,
    /// doc (node) -> its length in summary terms, for BM25's length norm.
    lengths: HashMap<u32, usize>,
    /// Global id -> which tree and which node, so a hit resolves to a citation.
    origin: HashMap<u32, (usize, u32)>,
    total_len: usize,
    /// The next global id. A monotonic counter, NOT the posting count: ids
    /// address NODES, and the number of distinct terms has nothing to do with
    /// how many nodes exist.
    next_gid: u32,
}

impl NodeIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// Add one document's tree. `tree_idx` is its slot in the caller's list.
    pub fn add_tree(&mut self, tree: &DocTree, tree_idx: usize) {
        let base = self.next_gid;
        let mut local: HashMap<String, Vec<(u32, u16)>> = HashMap::new();
        for (i, node) in tree.nodes.iter().enumerate() {
            let gid = base + i as u32;
            let mut seen: HashMap<&str, u16> = HashMap::new();
            for term in &node.summary {
                *seen.entry(term.as_str()).or_insert(0) += 1;
            }
            self.lengths.insert(gid, node.summary.len());
            self.total_len += node.summary.len();
            self.origin.insert(gid, (tree_idx, node.id));
            for (term, freq) in seen {
                local
                    .entry(term.to_string())
                    .or_default()
                    .push((gid, freq.min(crate::corpus::postings::MAX_FREQUENCY)));
            }
        }
        for (term, mut entries) in local {
            // MERGE, never replace: two documents can both contain a term, and
            // an index that keeps only the last document added is a worse bug
            // than a slow one — it is silent, and it looks like a recall miss.
            match self.postings.get_mut(&term) {
                Some(existing) => existing.entries.append(&mut entries),
                None => {
                    self.postings
                        .insert(term, crate::corpus::postings::Postings::new(entries));
                }
            }
        }
        for (term, p) in self.postings.iter_mut() {
            let _ = term;
            p.entries.sort_unstable_by_key(|(d, _)| *d);
        }
        self.next_gid = base + tree.nodes.len() as u32;
    }

    fn avg_len(&self) -> f32 {
        if self.lengths.is_empty() {
            1.0
        } else {
            (self.total_len as f32) / (self.lengths.len() as f32)
        }
    }

    /// Score a query against NODES. Returns (global_id, score) sorted best
    /// first. This is the document-level answer: a hit is a section, not a
    /// document and never a vector.
    pub fn search(&self, query: &[String]) -> Vec<(u32, f32)> {
        let n_docs = self.lengths.len().max(1) as f32;
        let avg = self.avg_len();
        let mut scores: HashMap<u32, f32> = HashMap::new();
        for term in query {
            let Some(post) = self.postings.get(term) else {
                continue;
            };
            let df = post.entries.len() as f32;
            // The one BM25 formula (iotadb-bm25); this index only gathers tf, df and lengths.
            let idf = iotadb_bm25::idf(df, n_docs);
            let params = iotadb_bm25::Params {
                k1: f64::from(K1),
                b: f64::from(B),
            };
            for (gid, freq) in &post.entries {
                let tf = *freq as f32;
                let dl = *self.lengths.get(gid).unwrap_or(&1) as f32;
                let s = idf * iotadb_bm25::tf_norm(tf, dl, avg, params);
                *scores.entry(*gid).or_insert(0.0) += s;
            }
        }
        let mut out: Vec<(u32, f32)> = scores.into_iter().collect();
        out.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        out
    }

    /// Resolve a global hit to the tree and node that produced it.
    pub fn origin(&self, gid: u32) -> Option<(usize, u32)> {
        self.origin.get(&gid).copied()
    }

    /// Encoded size of every posting list, for the memory measurement that is
    /// the whole point of the codec.
    pub fn encoded_bytes(&self) -> usize {
        self.postings.values().map(|p| p.encode().len()).sum()
    }

    /// What the same index costs in the naive `(doc_id: u32, freq: u16)` shape.
    pub fn naive_bytes(&self) -> usize {
        self.postings.values().map(|p| p.naive_bytes()).sum()
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)] // test assertions: a failed expect is the failure report
mod tests {
    use super::*;

    fn tree(id: &str, sections: &[(&str, &[&str])]) -> DocTree {
        let mut nodes = vec![Node {
            id: 0,
            parent: None,
            summary: vec!["root".into()],
            byte_range: (0, 1000),
            heading_path: vec![],
            children: (1..=sections.len() as u32).collect(),
        }];
        for (i, (head, terms)) in sections.iter().enumerate() {
            nodes.push(Node {
                id: i as u32 + 1,
                parent: Some(0),
                summary: terms.iter().map(|s| s.to_string()).collect(),
                byte_range: (i * 100, i * 100 + 100),
                heading_path: vec![head.to_string()],
                children: vec![],
            });
        }
        DocTree {
            source_id: id.into(),
            nodes,
        }
    }

    #[test]
    fn the_hit_is_a_section_not_a_document() {
        let t = tree(
            "s1",
            &[
                ("Alpha", &["rust", "borrow"]),
                ("Beta", &["cooking", "pasta"]),
            ],
        );
        let mut idx = NodeIndex::new();
        idx.add_tree(&t, 0);
        let hits = idx.search(&["pasta".to_string()]);
        assert!(!hits.is_empty(), "a term in one section must hit");
        let (tree_idx, node_id) = idx.origin(hits[0].0).expect("a hit resolves to an origin");
        assert_eq!(tree_idx, 0);
        assert_eq!(
            node_id, 2,
            "the hit must be the Beta NODE, not the document"
        );
    }

    #[test]
    fn a_missing_term_scores_nothing() {
        let t = tree("s1", &[("Alpha", &["rust"])]);
        let mut idx = NodeIndex::new();
        idx.add_tree(&t, 0);
        assert!(idx.search(&["helicopter".to_string()]).is_empty());
    }

    #[test]
    fn a_rare_term_outranks_a_common_one() {
        // The one signal BM25 is for, and the reason idf is in the score at all.
        let mut idx = NodeIndex::new();
        let t1 = tree("s1", &[("A", &["common"]), ("B", &["common"])]);
        let t2 = tree("s2", &[("C", &["common"]), ("D", &["rare", "term"])]);
        idx.add_tree(&t1, 0);
        idx.add_tree(&t2, 1);
        let hits = idx.search(&["common".to_string(), "rare".to_string()]);
        assert!(!hits.is_empty());
        let (tree_idx, top) = idx.origin(hits[0].0).expect("origin");
        assert_eq!(
            (tree_idx, top),
            (1, 2),
            "the section carrying the rare term (s2 node 2) must rank first"
        );
    }

    #[test]
    fn the_walk_is_preorder_and_carries_heading_paths() {
        let t = tree("s1", &[("Alpha", &[]), ("Beta", &[])]);
        let walked = t.walk();
        assert_eq!(walked.len(), 3);
        assert_eq!(walked[1].1, vec!["Alpha".to_string()]);
        assert_eq!(walked[2].1, vec!["Beta".to_string()]);
    }

    #[test]
    fn the_codec_beats_the_naive_representation() {
        let mut idx = NodeIndex::new();
        for d in 0..40 {
            let t = DocTree {
                source_id: format!("s{d}"),
                nodes: vec![
                    Node {
                        id: 0,
                        parent: None,
                        summary: (0..8).map(|i| format!("term{i}")).collect(),
                        byte_range: (0, 100),
                        heading_path: vec![],
                        children: vec![1, 2],
                    },
                    Node {
                        id: 1,
                        parent: Some(0),
                        summary: vec!["shared".into(), "unique1".into()],
                        byte_range: (0, 50),
                        heading_path: vec!["A".into()],
                        children: vec![],
                    },
                    Node {
                        id: 2,
                        parent: Some(0),
                        summary: vec!["shared".into(), format!("unique{d}")],
                        byte_range: (50, 100),
                        heading_path: vec!["B".into()],
                        children: vec![],
                    },
                ],
            };
            idx.add_tree(&t, d);
        }
        assert!(
            idx.encoded_bytes() < idx.naive_bytes(),
            "encoded {} vs naive {} — the codec must be smaller",
            idx.encoded_bytes(),
            idx.naive_bytes()
        );
    }

    // MUTATION CONTROL: set K1/B so the length norm is dropped (B = 0.0) and
    // `a_rare_term_outranks_a_common_one` still passes (it tests idf), which
    // is why the length norm needs its own case — see the next test.
    #[test]
    fn the_length_norm_is_load_bearing() {
        let mut idx = NodeIndex::new();
        let short = DocTree {
            source_id: "short".into(),
            nodes: vec![Node {
                id: 0,
                parent: None,
                summary: vec!["hit".into()],
                byte_range: (0, 10),
                heading_path: vec![],
                children: vec![],
            }],
        };
        let long = DocTree {
            source_id: "long".into(),
            nodes: vec![Node {
                id: 0,
                parent: None,
                summary: (0..40)
                    .map(|i| {
                        if i == 0 {
                            "hit".into()
                        } else {
                            format!("filler{i}")
                        }
                    })
                    .collect(),
                byte_range: (0, 400),
                heading_path: vec![],
                children: vec![],
            }],
        };
        idx.add_tree(&short, 0);
        idx.add_tree(&long, 1);
        let hits = idx.search(&["hit".to_string()]);
        assert!(hits.len() >= 2);
        let first = idx.origin(hits[0].0).expect("origin");
        assert_eq!(
            first.0, 0,
            "a one-term node must beat a 40-term node for that term"
        );
    }
}
