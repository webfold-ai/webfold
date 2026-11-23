//! The search and crawl indexes, stored in iotaDB's durable posting face (`webfold-ai/iotadb`, server binary `iotadb-server`).
//!
//! A document is one posting record: the indexed text plus a JSON payload (url, title, snippet, score). Nothing is
//! kept in this process: a query reads BM25 hits back from the server, so results survive a restart of the API
//! and of the server. When the server cannot be reached a call returns an error; there is no empty-result
//! fallback.

use std::sync::Arc;

use super::SearchResult;
use crate::iotadb::{io_err, IoResult, PostingClient, PostingDoc};
use sha2::{Digest, Sha256};

/// Operator search results (the shared web-search index).
pub const SEARCH_TABLE: &str = "search";
/// Pages the crawler fetched.
pub const CRAWL_TABLE: &str = "crawl";

/// Longest indexed text per document; the server refuses more than 1 MiB.
const MAX_TEXT: usize = 512 * 1024;

pub struct SearchIndex {
    posting: Arc<PostingClient>,
    table: String,
    engine: String,
}

impl SearchIndex {
    pub fn new(posting: Arc<PostingClient>, table: &'static str, engine: &'static str) -> Self {
        Self {
            posting,
            table: table.to_string(),
            engine: engine.to_string(),
        }
    }

    /// Durable per-tenant index table. Tenant ids never appear in the table name.
    pub fn for_tenant(posting: Arc<PostingClient>, base: &str, engine: &str, tenant: &str) -> Self {
        let mut scoped = b"webfold/index-scope/v1\\0".to_vec();
        scoped.extend_from_slice(tenant.as_bytes());
        let digest = Sha256::digest(&scoped);
        let suffix: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
        Self {
            posting,
            table: format!("{base}-t-{suffix}"),
            engine: engine.to_string(),
        }
    }

    /// Index results in one request (all or none). The latest score for a url replaces the earlier one.
    pub async fn index_many(&self, results: &[SearchResult]) -> IoResult<()> {
        if results.is_empty() {
            return Ok(());
        }
        let docs: Vec<PostingDoc> = results
            .iter()
            .map(|r| doc_for(&r.url, &r.title, &r.snippet, &r.snippet, r.score))
            .collect();
        self.posting.ingest(&self.table, &docs).await.map(|_| ())
    }

    pub async fn index(&self, result: &SearchResult) -> IoResult<()> {
        self.index_many(std::slice::from_ref(result)).await
    }

    /// Index crawled pages: the whole markdown is searchable, the snippet kept is its first 240 characters.
    pub async fn index_pages(&self, pages: &[(String, String, String)]) -> IoResult<()> {
        if pages.is_empty() {
            return Ok(());
        }
        let docs: Vec<PostingDoc> = pages
            .iter()
            .map(|(url, title, md)| {
                doc_for(
                    url,
                    title,
                    &md.chars().take(240).collect::<String>(),
                    md,
                    0.0,
                )
            })
            .collect();
        self.posting.ingest(&self.table, &docs).await.map(|_| ())
    }

    pub async fn search(&self, query: &str, n: usize) -> IoResult<Vec<SearchResult>> {
        if tokens(query).is_empty() {
            return Ok(vec![]);
        }
        let hits = self.posting.bm25(&self.table, query, n, false).await?;
        let mut out = Vec::with_capacity(hits.len());
        for h in hits {
            let p: serde_json::Value = serde_json::from_str(&h.payload)
                .map_err(|e| io_err(format!("damaged index payload: {e}")))?;
            let url = p["url"]
                .as_str()
                .ok_or_else(|| io_err("index payload has no url"))?
                .to_string();
            // The id is a hash of the url: a payload that does not match its id is damage, not a result.
            if doc_id(&url) != h.id {
                return Err(io_err("index payload does not match its document id"));
            }
            out.push(SearchResult {
                url,
                title: p["title"].as_str().unwrap_or("").to_string(),
                snippet: p["snippet"].as_str().unwrap_or("").to_string(),
                engine: self.engine.clone(),
                score: if self.engine == "webfold-index" {
                    h.score
                } else {
                    p["score"].as_f64().unwrap_or(h.score)
                },
                freshness_secs: None,
            });
        }
        Ok(out)
    }

    /// How many documents are stored.
    pub async fn count(&self) -> IoResult<u64> {
        self.posting.count(&self.table).await
    }
}

fn doc_for(url: &str, title: &str, snippet: &str, body: &str, score: f64) -> PostingDoc {
    let mut text = format!("{title} {body}");
    if text.len() > MAX_TEXT {
        let mut cut = MAX_TEXT;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
    }
    PostingDoc {
        id: doc_id(url),
        text,
        payload:
            serde_json::json!({"url": url, "title": title, "snippet": snippet, "score": score})
                .to_string(),
    }
}

/// A stable id for a url: FNV-1a, 64 bits cut to 53 so it survives any JSON reader. Two urls colliding would
/// replace each other's document (about N^2 / 2^54 for N urls); `search` refuses a payload whose url does not
/// hash to its id.
pub fn doc_id(url: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in url.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h & ((1u64 << 53) - 1)
}

/// How many distinct query words appear in `text` (the `matches` the crawl search reports).
pub fn matches_in(query: &str, text: &str) -> u32 {
    let hay = text.to_lowercase();
    let mut seen: Vec<String> = Vec::new();
    for t in tokens(query) {
        if !seen.contains(&t) && hay.contains(&t) {
            seen.push(t);
        }
    }
    seen.len() as u32
}

fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2)
        .map(|w| w.to_lowercase())
        .collect()
}

#[cfg(test)]
mod tenant_table_tests {
    use super::*;

    #[test]
    fn tenant_indexes_are_stable_isolated_and_do_not_expose_tenant_ids() {
        let posting = Arc::new(PostingClient::new("127.0.0.1:1"));
        let a = SearchIndex::for_tenant(posting.clone(), CRAWL_TABLE, "webfold-index", "tenant-a");
        let a_again =
            SearchIndex::for_tenant(posting.clone(), CRAWL_TABLE, "webfold-index", "tenant-a");
        let b = SearchIndex::for_tenant(posting, CRAWL_TABLE, "webfold-index", "tenant-b");
        assert_eq!(a.table, a_again.table);
        assert_ne!(a.table, b.table);
        assert!(!a.table.contains("tenant-a"));
        assert!(!b.table.contains("tenant-b"));
        // The server only accepts [a-z0-9-]{1,64}; a name it refuses turns every crawl into a 503.
        assert!(crate::iotadb::valid_table(&a.table), "{}", a.table);
        assert!(crate::iotadb::valid_table(&b.table));
    }
}
