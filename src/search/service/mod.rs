//! Self-hostable search machinery. Callers supply scope after authenticating; this module
//! knows nothing about cloud accounts, billing, provisioning, or credential approval.
pub mod index;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SearchResult {
    pub url: String,
    pub title: String,
    pub snippet: String,
    pub engine: String,
    pub score: f64,
    pub freshness_secs: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct SearchResponse {
    pub results: Vec<SearchResult>,
    pub engine: String,
}
