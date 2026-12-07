//! Local paper index: ranked search over title, authors, abstract and categories.
//!
//! Terms go into the crate's own `postings::Postings` (term -> sorted `(doc, tf)`), and scoring
//! uses `iotadb_bm25::term`, the one BM25 formula (iotaDB owns it). The index
//! stores papers and rebuilds postings on load: the file holds only metadata, so its format
//! cannot drift from the scorer. Std plus serde, so the scratch harness compiles it unchanged.

use std::collections::{BTreeSet, HashMap};
use std::io::{self, BufReader, Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::atom::Paper;
use crate::postings::Postings;

/// Version written to, and required from, a snapshot file.
pub const SNAPSHOT_VERSION: u32 = 1;

/// Title tokens count this many times, so a title hit outranks the same word in an abstract.
const TITLE_WEIGHT: u32 = 2;

const STOPWORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "for", "from", "in", "is", "it", "of", "on",
    "or", "the", "to", "with",
];

/// One ranked result.
#[derive(Debug, Clone, Copy)]
pub struct Hit<'a> {
    pub paper: &'a Paper,
    pub score: f32,
}

/// Why a snapshot could not be read or written.
#[derive(Debug)]
pub enum IndexError {
    Io(io::Error),
    Json(serde_json::Error),
    /// The file was written by a different snapshot version.
    Version(u32),
}

impl std::fmt::Display for IndexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "index I/O error: {e}"),
            Self::Json(e) => write!(f, "index format error: {e}"),
            Self::Version(v) => write!(f, "index snapshot version {v} is not {SNAPSHOT_VERSION}"),
        }
    }
}

impl std::error::Error for IndexError {}

impl From<io::Error> for IndexError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<serde_json::Error> for IndexError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

/// Papers plus an inverted index over them.
#[derive(Debug, Default)]
pub struct PaperIndex {
    papers: Vec<Paper>,
    by_id: HashMap<String, usize>,
    doc_len: Vec<u32>,
    total_len: u64,
    postings: Postings,
    params: iotadb_bm25::Params,
}

/// Whether `add` inserted a new paper or replaced one with the same id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddOutcome {
    Inserted,
    Replaced,
}

impl PaperIndex {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.papers.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.papers.is_empty()
    }

    /// The paper with this canonical id (no version).
    #[must_use]
    pub fn get(&self, canonical_id: &str) -> Option<&Paper> {
        self.by_id.get(canonical_id).map(|&i| &self.papers[i])
    }

    /// Adds a paper. A paper with an existing id replaces it, and postings are rebuilt (rare,
    /// and O(index) only in that case).
    pub fn add(&mut self, paper: Paper) -> AddOutcome {
        if let Some(&idx) = self.by_id.get(&paper.id) {
            self.papers[idx] = paper;
            self.rebuild();
            return AddOutcome::Replaced;
        }
        let idx = self.papers.len();
        let (tf, len) = doc_terms(&paper);
        for (term, f) in &tf {
            self.postings.insert(term, idx as u64, *f);
        }
        self.doc_len.push(len);
        self.total_len += u64::from(len);
        self.by_id.insert(paper.id.clone(), idx);
        self.papers.push(paper);
        AddOutcome::Inserted
    }

    fn rebuild(&mut self) {
        self.postings = Postings::new();
        self.doc_len.clear();
        self.total_len = 0;
        self.by_id.clear();
        let papers = std::mem::take(&mut self.papers);
        for p in papers {
            self.add(p);
        }
    }

    /// Ranked search. Terms are AND-ed by nothing: every query term adds BM25 evidence, so a
    /// paper matching more terms scores higher. Zero-score papers are omitted. Ties break by
    /// index insertion order, so results are deterministic.
    #[must_use]
    pub fn search(&self, query: &str, n: usize) -> Vec<Hit<'_>> {
        let n_docs = self.papers.len();
        if n_docs == 0 || n == 0 {
            return Vec::new();
        }
        let terms = query_terms(query);
        let n_docs_u32 = u32::try_from(n_docs).unwrap_or(u32::MAX);
        let avgdl = (self.total_len as f32 / n_docs as f32).max(1.0);
        let mut acc: HashMap<u64, f32> = HashMap::new();
        for term in &terms {
            let plist = self.postings.get(term);
            if plist.is_empty() {
                continue;
            }
            let df = plist.len() as f32;
            for p in plist {
                let len = self.doc_len.get(p.doc_id as usize).copied().unwrap_or(0);
                let s = iotadb_bm25::term(
                    p.term_freq as f32,
                    df,
                    n_docs_u32 as f32,
                    len as f32,
                    avgdl,
                    self.params,
                );
                *acc.entry(p.doc_id).or_insert(0.0) += s;
            }
        }
        let mut ranked: Vec<(u64, f32)> = acc.into_iter().filter(|(_, s)| *s > 0.0).collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        ranked
            .into_iter()
            .take(n)
            .filter_map(|(doc, score)| {
                self.papers
                    .get(doc as usize)
                    .map(|paper| Hit { paper, score })
            })
            .collect()
    }

    /// Writes the snapshot as compact JSON.
    ///
    /// # Errors
    ///
    /// I/O or serialisation failure.
    pub fn write_to<W: Write>(&self, w: W) -> Result<(), IndexError> {
        #[derive(Serialize)]
        struct Snapshot<'a> {
            version: u32,
            papers: &'a [Paper],
        }
        serde_json::to_writer(
            w,
            &Snapshot {
                version: SNAPSHOT_VERSION,
                papers: &self.papers,
            },
        )?;
        Ok(())
    }

    /// Reads a snapshot written by [`write_to`](Self::write_to) and rebuilds postings.
    ///
    /// # Errors
    ///
    /// I/O, JSON, or a version other than [`SNAPSHOT_VERSION`].
    pub fn read_from<R: Read>(r: R) -> Result<Self, IndexError> {
        #[derive(Deserialize)]
        struct Snapshot {
            version: u32,
            papers: Vec<Paper>,
        }
        let snap: Snapshot = serde_json::from_reader(BufReader::new(r))?;
        if snap.version != SNAPSHOT_VERSION {
            return Err(IndexError::Version(snap.version));
        }
        let mut idx = Self::new();
        for p in snap.papers {
            idx.add(p);
        }
        Ok(idx)
    }

    /// Saves to `path` through a temporary file and a rename, so a crash never leaves a
    /// truncated snapshot behind.
    ///
    /// # Errors
    ///
    /// I/O failure.
    pub fn save(&self, path: &Path) -> Result<(), IndexError> {
        let tmp = path.with_extension("tmp");
        {
            let file = std::fs::File::create(&tmp)?;
            let mut w = io::BufWriter::new(file);
            self.write_to(&mut w)?;
            w.flush()?;
        }
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    /// Loads a snapshot from `path`.
    ///
    /// # Errors
    ///
    /// Missing file, bad JSON, or a version mismatch.
    pub fn load(path: &Path) -> Result<Self, IndexError> {
        Self::read_from(std::fs::File::open(path)?)
    }
}

/// Term frequencies and token count for one paper.
fn doc_terms(p: &Paper) -> (HashMap<String, u32>, u32) {
    let mut tf: HashMap<String, u32> = HashMap::new();
    let mut len = 0u32;
    let mut add = |term: String, weight: u32| {
        *tf.entry(term).or_insert(0) += weight;
        len += weight;
    };
    for t in tokens(&p.title) {
        add(t, TITLE_WEIGHT);
    }
    for t in tokens(&p.abstract_text) {
        add(t, 1);
    }
    for a in &p.authors {
        for t in tokens(&a.name) {
            add(t, 1);
        }
    }
    for c in &p.categories {
        add(c.to_ascii_lowercase(), 1);
    }
    (tf, len)
}

/// Query terms: the word tokens, plus each dotted word whole, so `cs.AI` also matches the
/// indexed category token `cs.ai`.
fn query_terms(query: &str) -> BTreeSet<String> {
    let mut terms: BTreeSet<String> = tokens(query).collect();
    for word in query.split_whitespace() {
        if word.contains('.') {
            terms.insert(word.to_lowercase());
        }
    }
    terms
}

/// Lowercased words of two or more characters, minus stopwords. Splits on anything that is not
/// alphanumeric, so `cs.AI` yields `cs` and `ai`.
///
/// The term set is the ONE tokeniser (`crate::lexical`); the stopword list is this index's own choice, about which
/// words are too common to carry information in a paper title.
fn tokens(text: &str) -> impl Iterator<Item = String> {
    crate::lexical::tokenize(text)
        .into_iter()
        .filter(|w| !STOPWORDS.contains(&w.as_str()))
}

#[cfg(test)]
mod tests {
    use super::super::atom::Author;
    use super::*;

    fn paper(id: &str, title: &str, abs: &str, cats: &[&str]) -> Paper {
        let mut p = Paper::bare(id);
        p.title = title.to_owned();
        p.abstract_text = abs.to_owned();
        p.categories = cats.iter().map(|c| (*c).to_owned()).collect();
        p
    }

    fn corpus() -> PaperIndex {
        let mut idx = PaperIndex::new();
        idx.add(paper(
            "2611.00001",
            "Sparse Retrieval for Toy Corpora",
            "We study sparse lexical retrieval.",
            &["cs.IR"],
        ));
        idx.add(paper(
            "2611.00002",
            "Dense Embeddings",
            "Dense vectors and retrieval baselines.",
            &["cs.LG"],
        ));
        idx.add(paper(
            "2611.00003",
            "Protein Folding Dynamics",
            "Molecular simulation of folding.",
            &["q-bio.BM"],
        ));
        idx
    }

    #[test]
    fn title_match_outranks_abstract_match() {
        let mut idx = PaperIndex::new();
        idx.add(paper(
            "1",
            "Unrelated title",
            "sparse appears only in the abstract",
            &[],
        ));
        idx.add(paper("2", "Sparse methods", "nothing relevant", &[]));
        let hits = idx.search("sparse", 10);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].paper.id, "2");
    }

    #[test]
    fn title_weight_decides_a_tie_in_raw_frequency() {
        // Same total length and same term frequency (1) for both papers, but the title copy is
        // weighted. The abstract-only paper is inserted first, so only weighting puts the title
        // paper ahead.
        let mut idx = PaperIndex::new();
        idx.add(paper("abstract-only", "Delta epsilon", "zebra beta", &[]));
        idx.add(paper("title-hit", "Zebra alpha", "beta gamma", &[]));
        let hits = idx.search("zebra", 2);
        assert_eq!(hits.first().map(|h| h.paper.id.as_str()), Some("title-hit"));
    }

    #[test]
    fn bm25_prefers_the_shorter_document_at_equal_frequency() {
        // Equal term frequency, different lengths. The long paper is inserted first, so the
        // ranking must come from length normalisation, not insertion order.
        let filler = "filler ".repeat(60);
        let mut idx = PaperIndex::new();
        idx.add(paper("long", "Long", &format!("zebra {filler}"), &[]));
        idx.add(paper("short", "Short", "zebra", &[]));
        let hits = idx.search("zebra", 2);
        assert_eq!(hits.first().map(|h| h.paper.id.as_str()), Some("short"));
    }

    #[test]
    fn more_matching_terms_rank_higher() {
        let idx = corpus();
        let hits = idx.search("sparse retrieval", 10);
        assert_eq!(hits[0].paper.id, "2611.00001");
        assert!(hits.iter().all(|h| h.score > 0.0));
    }

    #[test]
    fn unknown_terms_and_empty_queries_return_nothing() {
        let idx = corpus();
        assert!(idx.search("zyzzyva", 5).is_empty());
        assert!(idx.search("the of and", 5).is_empty(), "stopwords only");
        assert!(idx.search("", 5).is_empty());
        assert!(PaperIndex::new().search("retrieval", 5).is_empty());
        assert!(idx.search("retrieval", 0).is_empty());
    }

    #[test]
    fn results_are_capped_and_deterministic() {
        let idx = corpus();
        let a = idx.search("retrieval folding", 2);
        let b = idx.search("retrieval folding", 2);
        assert_eq!(a.len(), 2);
        let ids = |v: &[Hit<'_>]| v.iter().map(|h| h.paper.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&a), ids(&b));
    }

    #[test]
    fn category_tokens_and_author_names_are_indexed() {
        let mut idx = PaperIndex::new();
        let mut p = paper("1", "Something", "else", &["cs.AI"]);
        p.authors = vec![Author {
            name: "Ada Lovelace".into(),
            affiliations: vec![],
        }];
        idx.add(p);
        assert_eq!(idx.search("lovelace", 1).len(), 1);
        assert_eq!(
            idx.search("cs.ai", 1).len(),
            1,
            "category token is kept whole"
        );
    }

    #[test]
    fn add_replaces_by_id_and_keeps_postings_consistent() {
        let mut idx = corpus();
        assert_eq!(idx.len(), 3);
        let out = idx.add(paper(
            "2611.00001",
            "Replacement Title About Octopuses",
            "",
            &[],
        ));
        assert_eq!(out, AddOutcome::Replaced);
        assert_eq!(idx.len(), 3);
        assert!(idx.search("sparse", 5).is_empty(), "old terms must be gone");
        assert_eq!(
            idx.search("octopuses", 5)
                .first()
                .map(|h| h.paper.id.as_str()),
            Some("2611.00001")
        );
        assert_eq!(
            idx.get("2611.00001").map(|p| p.title.as_str()),
            Some("Replacement Title About Octopuses")
        );
    }

    #[test]
    fn get_and_len() {
        let idx = corpus();
        assert!(idx.get("2611.00002").is_some());
        assert!(idx.get("9999.99999").is_none());
        assert!(!idx.is_empty());
        assert!(PaperIndex::new().is_empty());
    }

    #[test]
    fn snapshot_round_trips_and_search_still_works() {
        let idx = corpus();
        let mut buf = Vec::new();
        idx.write_to(&mut buf).expect("write");
        let text = String::from_utf8(buf.clone()).expect("utf8");
        assert!(!text.contains('\n'), "snapshot is compact, one line");
        let back = PaperIndex::read_from(buf.as_slice()).expect("read");
        assert_eq!(back.len(), idx.len());
        let a: Vec<String> = idx
            .search("retrieval", 10)
            .iter()
            .map(|h| h.paper.id.clone())
            .collect();
        let b: Vec<String> = back
            .search("retrieval", 10)
            .iter()
            .map(|h| h.paper.id.clone())
            .collect();
        assert_eq!(a, b);
    }

    #[test]
    fn wrong_version_and_bad_json_are_errors() {
        let bad_version = br#"{"version":7,"papers":[]}"#;
        assert!(matches!(
            PaperIndex::read_from(&bad_version[..]),
            Err(IndexError::Version(7))
        ));
        assert!(matches!(
            PaperIndex::read_from(&b"{not json"[..]),
            Err(IndexError::Json(_))
        ));
    }

    #[test]
    fn save_and_load_through_a_file() {
        let dir = std::env::temp_dir().join(format!("arxiv-index-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("index.json");
        corpus().save(&path).expect("save");
        assert!(!dir.join("index.tmp").exists(), "temp file renamed away");
        let back = PaperIndex::load(&path).expect("load");
        assert_eq!(back.len(), 3);
        std::fs::remove_dir_all(&dir).expect("cleanup");
    }

    #[test]
    fn tokenizer_drops_short_and_stop_words_and_handles_unicode() {
        let t: Vec<String> = tokens("A cat, the Ünïcode test: in x").collect();
        assert_eq!(t, vec!["cat", "ünïcode", "test"]);
    }
}
