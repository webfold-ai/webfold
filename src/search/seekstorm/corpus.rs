//! The reference corpus: one JSON document per line.
//!
//! The reference's corpus is the English Wikipedia dump, normalised by
//! `corpus_transform.py` (`[^a-zA-Z]+` → a space, lowercased) and written as JSON lines:
//!
//! ```json
//! {"id": "https://en.wikipedia.org/wiki?curid=48687903", "text": " jeon hye jin actress ...", "sort_field": 2746317213}
//! ```
//!
//! `id` is the document's identity and `text` its normalised body. The `sort_field` and the
//! upstream `title` are not part of the retrieval surface: the reference's engines index
//! `text` and nothing else, so the harness indexes `text` and nothing else.

use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::Path;

use serde::Deserialize;

/// One document of the corpus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorpusDoc {
    /// The document's identity (the reference corpus uses the Wikipedia URL).
    pub id: String,
    /// The document's normalised body — the text the index sees.
    pub text: String,
}

/// The on-disk shape of a corpus line. Fields the harness does not index are ignored.
#[derive(Debug, Deserialize)]
struct RawDoc {
    /// The document's identity.
    #[serde(default)]
    id: String,
    /// The document's body.
    #[serde(default)]
    text: String,
}

/// Read a corpus file: one JSON document per line.
///
/// A line that is not a JSON document is an error, not an empty document: the reference
/// counts documents, and a corpus that silently loses documents would make every count a
/// lie.
pub fn read_corpus(path: &Path) -> io::Result<Vec<CorpusDoc>> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut docs = Vec::new();
    for (n, line) in reader.lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let raw: RawDoc = serde_json::from_str(&line).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}:{}: not a corpus document: {e}", path.display(), n + 1),
            )
        })?;
        docs.push(CorpusDoc {
            id: raw.id,
            text: raw.text,
        });
    }
    Ok(docs)
}
