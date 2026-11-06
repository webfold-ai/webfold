//! arXiv search, retrieval and warming, native to the webfold engine.
//!
//! The pure pieces (`query`, `atom`, `content`, `html`, `index`, `cache`, `gate`) use only std and
//! serde. This file is the async client over webfold's [`FetchBackend`]. It is the part that
//! needs webfold internals, and it is the only part not compiled outside the repository.
//!
//! Politeness: every request goes through one gate that spaces requests by `min_interval`
//! (default 3 s, the interval arXiv asks API clients to keep). `concurrency` bounds requests in
//! flight; with the default of 1, requests are strictly sequential.

pub mod atom;
pub mod cache;
pub mod content;
pub mod gate;
pub mod html;
pub mod index;
pub mod query;

use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::{Mutex, Semaphore};

use crate::fetch::{FetchBackend, FetchOptions, FetchResponse};
use atom::{AtomError, Feed, Paper};
use cache::{CachedBody, MemoryCache, Outcome, ResponseCache};
use content::{PrepOptions, PreparedPaper};
use index::PaperIndex;
use query::{ArxivId, QueryError, SearchSpec};

/// The pause arXiv asks API clients to keep between requests.
pub const DEFAULT_MIN_INTERVAL: Duration = Duration::from_secs(3);
/// Ids per `id_list` request. The API serves at most 50.
pub const WARM_BATCH: usize = query::MAX_PAGE as usize;

/// Client settings.
#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub min_interval: Duration,
    pub concurrency: usize,
    pub timeout_ms: u64,
    pub user_agent: String,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            min_interval: DEFAULT_MIN_INTERVAL,
            concurrency: 1,
            timeout_ms: 30_000,
            user_agent: format!("webfold/{} (arxiv client)", env!("CARGO_PKG_VERSION")),
        }
    }
}

/// Why an arXiv call failed.
#[derive(Debug)]
pub enum ArxivError {
    /// The caller's query or identifier was refused before any request.
    Query(QueryError),
    /// arXiv answered, but not with a readable feed (includes arXiv's own error entries).
    Feed(AtomError),
    /// A non-success HTTP status.
    Status(u16),
    /// The transport failed or the backend returned an error string.
    Transport(String),
    /// The text could not be extracted from the HTML or PDF.
    NoContent(String),
}

impl fmt::Display for ArxivError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Query(e) => write!(f, "{e}"),
            Self::Feed(e) => write!(f, "{e}"),
            Self::Status(s) => write!(f, "arXiv returned HTTP {s}"),
            Self::Transport(m) => write!(f, "arXiv request failed: {m}"),
            Self::NoContent(m) => write!(f, "no readable text: {m}"),
        }
    }
}

impl std::error::Error for ArxivError {}

impl From<QueryError> for ArxivError {
    fn from(e: QueryError) -> Self {
        Self::Query(e)
    }
}

impl From<AtomError> for ArxivError {
    fn from(e: AtomError) -> Self {
        Self::Feed(e)
    }
}

/// One search page.
#[derive(Debug, Clone)]
pub struct SearchPage {
    pub papers: Vec<Paper>,
    pub total_results: u32,
    pub start_index: u32,
    pub skipped_entries: usize,
}

/// Outcome of [`ArxivClient::warm`].
#[derive(Debug, Default)]
pub struct WarmReport {
    pub requested: usize,
    /// Inputs that do not normalise to an arXiv id.
    pub rejected: Vec<String>,
    /// Papers added to the index.
    pub indexed: usize,
    /// Valid ids the API did not return.
    pub missing: Vec<String>,
    /// Batches that failed, as (ids joined by commas, error).
    pub failed: Vec<(String, String)>,
}

/// Spaces requests. The mutex is held across the sleep on purpose: it serialises the gate.
struct Gate {
    last: Mutex<Option<Instant>>,
    min_interval: Duration,
    slots: Semaphore,
}

impl Gate {
    async fn pace(&self) {
        let mut last = self.last.lock().await;
        let wait = gate::wait_for(*last, Instant::now(), self.min_interval);
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        *last = Some(Instant::now());
    }
}

/// arXiv client over a webfold fetch backend.
pub struct ArxivClient<B: FetchBackend + ?Sized> {
    backend: Arc<B>,
    cfg: ClientConfig,
    gate: Gate,
    cache: Arc<dyn ResponseCache>,
}

impl<B: FetchBackend + ?Sized> ArxivClient<B> {
    #[must_use]
    pub fn new(backend: Arc<B>, cfg: ClientConfig) -> Self {
        let gate = Gate {
            last: Mutex::new(None),
            min_interval: cfg.min_interval,
            slots: Semaphore::new(cfg.concurrency.max(1)),
        };
        Self {
            backend,
            cfg,
            gate,
            cache: Arc::new(MemoryCache::default()),
        }
    }

    /// Replaces the default in-memory ETag cache, for example with a persistent one.
    #[must_use]
    pub fn with_cache(mut self, cache: Arc<dyn ResponseCache>) -> Self {
        self.cache = cache;
        self
    }

    async fn request(
        &self,
        url: &str,
        extra_headers: Vec<(String, String)>,
    ) -> Result<FetchResponse, ArxivError> {
        let _slot = self
            .gate
            .slots
            .acquire()
            .await
            .map_err(|e| ArxivError::Transport(e.to_string()))?;
        self.gate.pace().await;
        let opts = FetchOptions {
            user_agent: Some(self.cfg.user_agent.clone()),
            follow_redirects: true,
            max_redirects: 3,
            timeout_ms: self.cfg.timeout_ms,
            extra_headers: (!extra_headers.is_empty()).then_some(extra_headers),
            ..Default::default()
        };
        self.backend
            .fetch(url, &opts)
            .await
            .map_err(ArxivError::Transport)
    }

    /// GET with ETag revalidation through the cache hook. Returns the body.
    async fn get(&self, url: &str) -> Result<Vec<u8>, ArxivError> {
        let cached = self.cache.get(url);
        let headers = cache::conditional_headers(cached.as_ref());
        let resp = self.request(url, headers).await?;
        match cache::interpret(resp.status, &resp.headers, resp.body, cached) {
            Ok(Outcome::Fresh { body, etag }) => {
                if let Some(etag) = etag {
                    self.cache.put(
                        url,
                        CachedBody {
                            etag,
                            body: body.clone(),
                        },
                    );
                }
                Ok(body)
            }
            Ok(Outcome::Revalidated { body }) => Ok(body),
            Err(status) => Err(ArxivError::Status(status)),
        }
    }

    async fn feed(&self, url: &str) -> Result<Feed, ArxivError> {
        let body = self.get(url).await?;
        Ok(atom::parse_feed(&String::from_utf8_lossy(&body))?)
    }

    /// Runs a search. The query is validated before any request is made.
    ///
    /// # Errors
    ///
    /// `Query` for a refused query, `Status`/`Transport` for the network, `Feed` for a bad page.
    pub async fn search(&self, spec: &SearchSpec) -> Result<SearchPage, ArxivError> {
        let url = query::build_query(spec)?.url();
        let feed = self.feed(&url).await?;
        Ok(SearchPage {
            papers: feed.papers,
            total_results: feed.total_results,
            start_index: feed.start_index,
            skipped_entries: feed.skipped_entries,
        })
    }

    /// Metadata for canonical ids, in requests of up to [`WARM_BATCH`].
    ///
    /// # Errors
    ///
    /// The first failing request's error.
    pub async fn lookup(&self, ids: &[String]) -> Result<Vec<Paper>, ArxivError> {
        let mut out = Vec::with_capacity(ids.len());
        for batch in ids.chunks(WARM_BATCH) {
            let feed = self.feed(&query::id_list_url(batch)).await?;
            out.extend(feed.papers);
        }
        Ok(out)
    }

    /// Full text for one paper, then pruning and chunking.
    ///
    /// Order: arXiv HTML (`/html/<id>`), then the PDF when the HTML is a 404, then metadata from
    /// the API. Metadata costs one extra request, so a paper is two gated requests at least.
    ///
    /// # Errors
    ///
    /// `Query` for an invalid id, `Status`/`Transport` for the network, `NoContent` when neither
    /// format yields text.
    pub async fn retrieve(
        &self,
        raw_id: &str,
        opts: PrepOptions,
    ) -> Result<PreparedPaper, ArxivError> {
        let id = query::normalize_id(raw_id)?;
        let meta = self
            .lookup(std::slice::from_ref(&id.id))
            .await?
            .into_iter()
            .next()
            .unwrap_or_else(|| Paper::bare(&id.id));
        let (source, markdown) = match self.get(&id.html_url()).await {
            Ok(bytes) => ("html", html_to_markdown(&bytes, &id)),
            Err(ArxivError::Status(404)) => {
                let bytes = self.get(&id.pdf_url()).await?;
                let md = crate::document::convert_bytes("pdf", &bytes)
                    .map_err(|e| ArxivError::NoContent(format!("{}: {e}", id.id)))?;
                ("pdf", md)
            }
            Err(e) => return Err(e),
        };
        if markdown.trim().is_empty() {
            return Err(ArxivError::NoContent(id.id));
        }
        Ok(content::prepare(meta, source, &markdown, opts))
    }

    /// Adds metadata for many ids to `index`. Duplicates and invalid inputs are reported, not
    /// fetched. Full text is not fetched here; call [`retrieve`](Self::retrieve) for that.
    pub async fn warm(&self, raw_ids: &[String], index: &mut PaperIndex) -> WarmReport {
        let (batches, rejected) = query::id_batches(raw_ids, WARM_BATCH);
        let mut report = WarmReport {
            requested: raw_ids.len(),
            rejected,
            ..Default::default()
        };
        for batch in batches {
            match self.lookup(&batch).await {
                Ok(papers) => {
                    let found: HashSet<&str> = papers.iter().map(|p| p.id.as_str()).collect();
                    report.missing.extend(
                        batch
                            .iter()
                            .filter(|id| !found.contains(id.as_str()))
                            .cloned(),
                    );
                    for p in papers {
                        index.add(p);
                        report.indexed += 1;
                    }
                }
                Err(e) => report.failed.push((batch.join(","), e.to_string())),
            }
        }
        report
    }
}

/// arXiv HTML to markdown with webfold's renderer, keeping formulas as TeX.
fn html_to_markdown(bytes: &[u8], id: &ArxivId) -> String {
    let raw = String::from_utf8_lossy(bytes);
    let prepared = html::prepare(&raw);
    let blocks = crate::html_extract::to_blocks(&prepared.html, &id.html_url());
    let (md, _, _) = crate::html_extract::render(&blocks, None, 1);
    html::finish(&md, &prepared.formulas)
}
