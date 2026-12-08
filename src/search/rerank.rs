//! The reranker: a query-aware second pass over the candidates a search
//! returned.
//!
//! What it is: a TF-IDF cosine reranker, ported from `webfold-ai/arxiv-search`
//! (`crates/core/src/tfidf.rs`), applied to the fetched text of the candidate
//! documents. The port keeps the behaviour and the two tests that pinned it;
//! what is new here is the part that belongs to webfold: the documents are
//! webfold's own candidates, and the reranker is one arm of the fusion rather
//! than the ranking itself.
//!
//! What it guarantees: the ordering is deterministic, an empty document
//! scores zero rather than dividing by zero, and a document in a language
//! whose terms do not appear in the corpus still gets a score rather than
//! being dropped.
//!
//! What it deliberately does not do: it does not replace the agreement-weighted
//! consensus. With fewer than about twenty candidates the inverse document
//! frequency is noisy, so the rerank is fused as one arm with the rest. It
//! does not fetch anything: the caller hands it the text it already has.
//!
//! The dense-vector form is the reference implementation's: a term-frequency
//! weighted IDF vector per document, compared by cosine. Webfold's own
//! posting face (BM25) is the other arm.

use std::collections::{HashMap, HashSet};

/// A document the reranker can score.
#[derive(Debug, Clone)]
pub struct RerankDoc {
    /// The document's text: title and body, whatever the caller has.
    pub text: String,
    /// The document's URL, carried through so a caller can match a score back
    /// to the candidate it came from.
    pub url: String,
}

impl RerankDoc {
    /// A document with its text and its URL.
    pub fn new(text: impl Into<String>, url: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            url: url.into(),
        }
    }
}

/// Which text the rerank compares the query against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RerankQuery {
    /// The question as the user asked it.
    Question,
    /// The compiled query text, which is the plan's own wording.
    Plan,
}

/// Split a text into lowercase alphanumeric terms.
fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

/// A TF-IDF vectorizer over a corpus.
pub struct TfidfVectorizer {
    vocabulary: Vec<String>,
    term_index: HashMap<String, usize>,
    idf: Vec<f32>,
}

impl TfidfVectorizer {
    /// Build a vectorizer over a corpus of documents.
    #[must_use]
    #[expect(clippy::cast_precision_loss)]
    pub fn new(corpus: &[&str]) -> Self {
        let mut df: HashMap<String, usize> = HashMap::new();
        let n_docs = corpus.len();

        let tokenized: Vec<Vec<String>> = corpus.iter().map(|d| tokenize(d)).collect();
        for tokens in &tokenized {
            let unique: HashSet<&String> = tokens.iter().collect();
            for term in unique {
                *df.entry(term.clone()).or_insert(0) += 1;
            }
        }

        let vocabulary: Vec<String> = df.keys().cloned().collect();
        let term_index: HashMap<String, usize> = vocabulary
            .iter()
            .enumerate()
            .map(|(i, t)| (t.clone(), i))
            .collect();

        let idf: Vec<f32> = vocabulary
            .iter()
            .map(|term| {
                let df_t = *df.get(term).unwrap_or(&0) as f32;
                ((1.0 + n_docs as f32) / (1.0 + df_t)).ln() + 1.0
            })
            .collect();

        Self {
            vocabulary,
            term_index,
            idf,
        }
    }

    /// Vectorize a text into a dense TF-IDF vector.
    #[must_use]
    #[expect(clippy::cast_precision_loss)]
    pub fn vectorize(&self, text: &str) -> Vec<f32> {
        let tokens = tokenize(text);
        let total = tokens.len() as f32;
        let mut tf: HashMap<usize, f32> = HashMap::new();
        for term in &tokens {
            if let Some(&idx) = self.term_index.get(term) {
                *tf.entry(idx).or_insert(0.0) += 1.0;
            }
        }
        let mut vec = vec![0.0f32; self.vocabulary.len()];
        if total > 0.0 {
            for (idx, count) in &tf {
                vec[*idx] = (count / total) * self.idf[*idx];
            }
        }
        vec
    }

    /// The cosine similarity of two vectors.
    #[must_use]
    pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
        let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
        let na: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
        let nb: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
        if na == 0.0 || nb == 0.0 {
            0.0
        } else {
            dot / (na * nb)
        }
    }
}

/// Rank `docs` against `query`, returning the index of each document and its
/// score, best first.
///
/// The scores are the cosine similarity of the query vector and the document
/// vector over the corpus of the documents themselves.
#[must_use]
pub fn rerank(query: &str, docs: &[RerankDoc], limit: usize) -> Vec<(usize, f32)> {
    if docs.is_empty() || limit == 0 {
        return Vec::new();
    }
    let corpus: Vec<&str> = docs.iter().map(|d| d.text.as_str()).collect();
    let vectorizer = TfidfVectorizer::new(&corpus);
    let query_vector = vectorizer.vectorize(query);
    let mut scored: Vec<(usize, f32)> = docs
        .iter()
        .enumerate()
        .map(|(index, doc)| {
            let similarity =
                TfidfVectorizer::cosine_similarity(&query_vector, &vectorizer.vectorize(&doc.text));
            (index, similarity)
        })
        .collect();
    // A stable order: better score first, and the earlier document first on a
    // tie, so two runs over the same candidates give the same answer.
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scored.truncate(limit);
    scored
}

/// The second stage of the reference implementation: chunks of one document,
/// scored against the query.
///
/// This is the scoped part of the two-stage retrieval — the first stage routes
/// documents, the second searches within the routed ones.
#[must_use]
pub fn rerank_chunks(query: &str, chunks: &[String], limit: usize) -> Vec<(usize, f32)> {
    let docs: Vec<RerankDoc> = chunks
        .iter()
        .enumerate()
        .map(|(i, c)| RerankDoc::new(c.clone(), i.to_string()))
        .collect();
    rerank(query, &docs, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vectorizer_basic() {
        let corpus = ["the cat sat", "the dog ran", "physics of stars"];
        let v = TfidfVectorizer::new(&corpus);
        let q = v.vectorize("physics stars");
        let d = v.vectorize("physics of stars");
        assert!(TfidfVectorizer::cosine_similarity(&q, &d) > 0.5);
    }

    #[test]
    fn vectorizer_distinguishes_topics() {
        let corpus = [
            "quantum mechanics stellar cores",
            "cell biology dna replication",
            "cooking fusion cuisine",
        ];
        let v = TfidfVectorizer::new(&corpus);
        let q = v.vectorize("stellar quantum mechanics");
        let sim_physics =
            TfidfVectorizer::cosine_similarity(&q, &v.vectorize("quantum mechanics stellar cores"));
        let sim_cooking =
            TfidfVectorizer::cosine_similarity(&q, &v.vectorize("cooking fusion cuisine"));
        assert!(
            sim_physics > sim_cooking,
            "physics should rank higher than cooking"
        );
    }

    #[test]
    fn empty_text_returns_zero_vector() {
        let v = TfidfVectorizer::new(&["hello world"]);
        let vec = v.vectorize("");
        assert!(vec.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn the_rerank_puts_the_relevant_document_first() {
        let docs = vec![
            RerankDoc::new("cooking fusion cuisine", "https://a.test"),
            RerankDoc::new("quantum mechanics stellar cores", "https://b.test"),
            RerankDoc::new("cell biology dna replication", "https://c.test"),
        ];
        let ranked = rerank("stellar quantum mechanics", &docs, 3);
        assert_eq!(ranked[0].0, 1);
        assert!(ranked[0].1 > ranked[1].1);
    }

    #[test]
    fn the_rerank_is_deterministic() {
        let docs = vec![
            RerankDoc::new("alpha beta", "https://a.test"),
            RerankDoc::new("alpha gamma", "https://b.test"),
            RerankDoc::new("beta gamma", "https://c.test"),
        ];
        assert_eq!(rerank("alpha", &docs, 3), rerank("alpha", &docs, 3));
    }

    #[test]
    fn an_empty_document_scores_zero_rather_than_failing() {
        let docs = vec![
            RerankDoc::new("", "https://a.test"),
            RerankDoc::new("quantum mechanics", "https://b.test"),
        ];
        let ranked = rerank("quantum mechanics", &docs, 2);
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].0, 1);
    }

    #[test]
    fn a_document_in_another_language_still_scores() {
        let docs = vec![
            RerankDoc::new("kuantum mekanik yıldız çekirdekleri", "https://a.test"),
            RerankDoc::new("cooking fusion cuisine", "https://b.test"),
        ];
        let ranked = rerank("kuantum mekanik", &docs, 2);
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].0, 0);
    }

    #[test]
    fn the_chunk_stage_scores_the_chunks_of_one_document() {
        let chunks = vec![
            "the introduction".to_owned(),
            "quantum mechanics and stellar cores".to_owned(),
            "the conclusion".to_owned(),
        ];
        let ranked = rerank_chunks("stellar quantum mechanics", &chunks, 3);
        assert_eq!(ranked[0].0, 1);
    }
}
