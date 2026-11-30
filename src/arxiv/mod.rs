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
pub mod bibtex;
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

    /// Runs a search with an expression that was compiled elsewhere.
    ///
    /// The expression goes to the API as written. It is not AND-joined, not
    /// escaped and not re-interpreted, because a compiler has already decided
    /// what the query means.
    ///
    /// # Errors
    ///
    /// `Query` for a refused expression, `Status`/`Transport` for the network,
    /// `Feed` for a bad page.
    pub async fn search_compiled(
        &self,
        expr: &str,
        categories: &[String],
        date_from: Option<&str>,
        date_to: Option<&str>,
        start: u32,
        max_results: u32,
        sort: query::SortBy,
    ) -> Result<SearchPage, ArxivError> {
        let api = query::build_compiled(
            expr,
            categories,
            date_from,
            date_to,
            start,
            max_results,
            sort,
        )?;
        let feed = self.feed(&api.url()).await?;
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
    /// The id may carry a version (`2301.12345v2`, `hep-th/9901001v3`); the HTML and PDF requests
    /// then ask for exactly that version, otherwise arXiv serves the latest. Order: arXiv HTML
    /// (`/html/<id>`), then the PDF (`/pdf/<id>`). Any failure of the HTML step moves on to the
    /// PDF, not only a 404, and each skipped step is recorded in `fallbacks` with its reason.
    /// Metadata costs one extra request.
    ///
    /// # Errors
    ///
    /// `Query` for an invalid id. `NoContent`, listing every attempt, when no representation yields
    /// readable text. The metadata request's own error if that fails.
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
        let mut fallbacks: Vec<String> = Vec::new();
        let mut found: Option<(&'static str, String)> = None;
        for source in [Representation::Html, Representation::Pdf] {
            match self.fetch_text(source, &id).await {
                Ok(md) if readable(&md) => {
                    found = Some((source.label(), md));
                    break;
                }
                Ok(_) => fallbacks.push(format!("{}: no readable text", source.label())),
                Err(e) => fallbacks.push(format!("{}: {e}", source.label())),
            }
        }
        let Some((source, markdown)) = found else {
            return Err(ArxivError::NoContent(format!(
                "{}: {}",
                id.versioned(),
                fallbacks.join("; ")
            )));
        };
        let mut prepared = content::prepare(meta, source, &markdown, opts);
        prepared.version = id.version;
        prepared.bibtex = bibtex::entry(&prepared.paper, id.version);
        prepared.fallbacks = fallbacks;
        Ok(prepared)
    }

    /// Markdown from one representation of one paper.
    async fn fetch_text(&self, source: Representation, id: &ArxivId) -> Result<String, ArxivError> {
        match source {
            Representation::Html => {
                let bytes = self.get(&id.html_url()).await?;
                Ok(html_to_markdown(&bytes, id))
            }
            Representation::Pdf => {
                let bytes = self.get(&id.pdf_url()).await?;
                pdf_to_markdown(&bytes).map_err(ArxivError::NoContent)
            }
        }
    }

    /// Paper metadata as BibTeX entries, one per id, in the order given. One metadata request per
    /// batch of ids; no full text is fetched.
    ///
    /// # Errors
    ///
    /// `Query` for an invalid id, and the metadata request's error. An id arXiv does not know is
    /// an error rather than an empty entry.
    pub async fn bibtex(&self, raw_ids: &[String]) -> Result<Vec<String>, ArxivError> {
        let ids: Vec<ArxivId> = raw_ids
            .iter()
            .map(|r| query::normalize_id(r))
            .collect::<Result<_, _>>()?;
        let canonical: Vec<String> = ids.iter().map(|i| i.id.clone()).collect();
        let papers = self.lookup(&canonical).await?;
        ids.iter()
            .map(|id| {
                papers
                    .iter()
                    .find(|p| p.id == id.id)
                    .map(|p| bibtex::entry(p, id.version))
                    .ok_or_else(|| {
                        ArxivError::NoContent(format!("{}: arXiv returned no record", id.id))
                    })
            })
            .collect()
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

/// A form of a paper that carries its text.
#[derive(Clone, Copy)]
enum Representation {
    Html,
    Pdf,
}

impl Representation {
    fn label(self) -> &'static str {
        match self {
            Self::Html => "html",
            Self::Pdf => "pdf",
        }
    }
}

/// Fewer alphanumeric characters than this is an error page or an empty extraction, not a paper.
const MIN_TEXT_CHARS: usize = 200;

fn readable(markdown: &str) -> bool {
    markdown
        .chars()
        .filter(|c| c.is_alphanumeric())
        .take(MIN_TEXT_CHARS)
        .count()
        >= MIN_TEXT_CHARS
}

/// PDF bytes to markdown, the way `webfold pdf` reads a file: compressed object streams are
/// expanded for the pinned parser first, and an adapter failure falls back to the plain parse.
fn pdf_to_markdown(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > superdocuments::pdf::MAX_PDF_BYTES {
        return Err("PDF exceeds the size limit".to_owned());
    }
    let expanded =
        crate::pdf_objstm::expand_object_streams(bytes).unwrap_or_else(|_| bytes.to_vec());
    superdocuments::pdf::extract_markdown(&expanded).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::pin::Pin;

    const FEED: &[u8] = include_bytes!("../../tests/fixtures/arxiv/search_multi.xml");
    const FIXTURE_PDF: &[u8] = include_bytes!("../../examples/fixtures/cli-examples/doc.pdf");

    /// Canned responses by URL substring, in order; records every URL asked for.
    struct Mock {
        routes: Vec<(&'static str, u16, Vec<u8>)>,
        seen: std::sync::Mutex<Vec<String>>,
    }

    impl Mock {
        fn new(routes: Vec<(&'static str, u16, Vec<u8>)>) -> Arc<Self> {
            Arc::new(Self {
                routes,
                seen: std::sync::Mutex::new(Vec::new()),
            })
        }
        fn seen(&self) -> Vec<String> {
            self.seen.lock().expect("lock").clone()
        }
    }

    impl FetchBackend for Mock {
        fn fetch<'a>(
            &'a self,
            url: &'a str,
            _options: &'a FetchOptions,
        ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
            Box::pin(async move {
                self.seen.lock().expect("lock").push(url.to_owned());
                for (needle, status, body) in &self.routes {
                    if url.contains(needle) {
                        return Ok(FetchResponse {
                            status: *status,
                            headers: Vec::new(),
                            body: body.clone(),
                        });
                    }
                }
                Err(format!("no route for {url}"))
            })
        }
    }

    fn client(mock: &Arc<Mock>) -> ArxivClient<Mock> {
        ArxivClient::new(
            Arc::clone(mock),
            ClientConfig {
                min_interval: Duration::ZERO,
                ..ClientConfig::default()
            },
        )
    }

    fn run<T>(f: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime")
            .block_on(f)
    }

    /// An arXiv-style HTML page with enough prose to count as a paper.
    fn html_page() -> Vec<u8> {
        let para = "Retrieval systems index documents and answer queries over them. ".repeat(8);
        format!(
            "<html><body><article><h1>Synthetic Multi-Author Study</h1><p>{para}</p><p>{para}</p></article></body></html>"
        )
        .into_bytes()
    }

    /// A small valid single-page PDF whose text is `lines`, one `Tj` each.
    fn tiny_pdf(lines: &[String]) -> Vec<u8> {
        let mut content = String::from("BT /F1 12 Tf 14 TL 72 740 Td\n");
        for l in lines {
            content.push_str(&format!("({l}) Tj T*\n"));
        }
        content.push_str("ET");
        let objs = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        ];
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes(),
        );
        for off in offsets {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objs.len() + 1
            )
            .as_bytes(),
        );
        out
    }

    fn paper_pdf() -> Vec<u8> {
        let lines: Vec<String> = (0..12)
            .map(|i| format!("Line {i} of a synthetic paper about retrieval systems and indexing"))
            .collect();
        tiny_pdf(&lines)
    }

    #[test]
    fn the_pdf_converter_reads_text_from_a_pdf() {
        let md = pdf_to_markdown(&paper_pdf()).expect("converts");
        assert!(md.contains("synthetic paper about retrieval"), "{md}");
        assert!(readable(&md));
        assert!(pdf_to_markdown(b"not a pdf").is_err());
        // the shipped example PDF converts too
        assert!(!pdf_to_markdown(FIXTURE_PDF)
            .expect("fixture")
            .trim()
            .is_empty());
    }

    #[test]
    fn html_is_used_when_it_exists_and_the_requested_version_is_asked_for() {
        let mock = Mock::new(vec![
            ("api/query", 200, FEED.to_vec()),
            ("/html/", 200, html_page()),
        ]);
        let got = run(client(&mock).retrieve("2611.00001v2", PrepOptions::default())).expect("ok");
        assert_eq!(got.source, "html");
        assert_eq!(got.version, Some(2));
        assert!(got.fallbacks.is_empty());
        assert!(
            got.bibtex.contains("eprint = {2611.00001v2}"),
            "{}",
            got.bibtex
        );
        let seen = mock.seen();
        assert!(
            seen.iter()
                .any(|u| u == "https://arxiv.org/html/2611.00001v2"),
            "{seen:?}"
        );
        assert!(
            !seen.iter().any(|u| u.contains("/pdf/")),
            "no PDF fetched: {seen:?}"
        );
    }

    #[test]
    fn a_bare_id_asks_for_the_latest_version() {
        let mock = Mock::new(vec![
            ("api/query", 200, FEED.to_vec()),
            ("/html/", 200, html_page()),
        ]);
        let got = run(client(&mock).retrieve("2611.00001", PrepOptions::default())).expect("ok");
        assert_eq!(got.version, None);
        assert!(mock
            .seen()
            .iter()
            .any(|u| u == "https://arxiv.org/html/2611.00001"));
    }

    #[test]
    fn missing_html_falls_back_to_the_pdf_of_the_same_version() {
        let mock = Mock::new(vec![
            ("api/query", 200, FEED.to_vec()),
            ("/html/", 404, Vec::new()),
            ("/pdf/", 200, paper_pdf()),
        ]);
        let got = run(client(&mock).retrieve("2611.00001v1", PrepOptions::default())).expect("ok");
        assert_eq!(got.source, "pdf");
        assert_eq!(
            got.fallbacks,
            vec!["html: arXiv returned HTTP 404".to_owned()]
        );
        assert!(got
            .pruned_markdown
            .contains("synthetic paper about retrieval"));
        assert!(mock
            .seen()
            .iter()
            .any(|u| u == "https://arxiv.org/pdf/2611.00001v1"));
    }

    #[test]
    fn any_html_failure_falls_back_not_only_a_404() {
        for (status, label) in [(500, "HTTP 500"), (403, "HTTP 403"), (429, "HTTP 429")] {
            let mock = Mock::new(vec![
                ("api/query", 200, FEED.to_vec()),
                ("/html/", status, Vec::new()),
                ("/pdf/", 200, paper_pdf()),
            ]);
            let got =
                run(client(&mock).retrieve("2611.00001", PrepOptions::default())).expect("ok");
            assert_eq!(got.source, "pdf", "{label}");
            assert!(got.fallbacks[0].contains(label), "{:?}", got.fallbacks);
        }
    }

    #[test]
    fn an_html_page_with_no_text_falls_back() {
        let mock = Mock::new(vec![
            ("api/query", 200, FEED.to_vec()),
            (
                "/html/",
                200,
                b"<html><body><p>Not available.</p></body></html>".to_vec(),
            ),
            ("/pdf/", 200, paper_pdf()),
        ]);
        let got = run(client(&mock).retrieve("2611.00001", PrepOptions::default())).expect("ok");
        assert_eq!(got.source, "pdf");
        assert_eq!(got.fallbacks, vec!["html: no readable text".to_owned()]);
    }

    #[test]
    fn when_nothing_yields_text_every_attempt_is_reported() {
        let mock = Mock::new(vec![
            ("api/query", 200, FEED.to_vec()),
            ("/html/", 404, Vec::new()),
            ("/pdf/", 200, b"%PDF-1.4 garbage".to_vec()),
        ]);
        let err = run(client(&mock).retrieve("2611.00001v2", PrepOptions::default()))
            .expect_err("no text");
        let msg = err.to_string();
        assert!(msg.contains("2611.00001v2"), "{msg}");
        assert!(msg.contains("html: arXiv returned HTTP 404"), "{msg}");
        assert!(msg.contains("pdf: "), "{msg}");
    }

    #[test]
    fn bibtex_entries_come_back_in_request_order_without_fetching_text() {
        let mock = Mock::new(vec![("api/query", 200, FEED.to_vec())]);
        let ids = vec!["2611.00002".to_owned(), "2611.00001v2".to_owned()];
        let entries = run(client(&mock).bibtex(&ids)).expect("ok");
        assert_eq!(entries.len(), 2);
        assert!(
            entries[0].contains("eprint = {2611.00002}"),
            "{}",
            entries[0]
        );
        assert!(
            entries[1].contains("eprint = {2611.00001v2}"),
            "{}",
            entries[1]
        );
        assert!(!mock
            .seen()
            .iter()
            .any(|u| u.contains("/html/") || u.contains("/pdf/")));
        let missing =
            run(client(&mock).bibtex(&["2611.99999".to_owned()])).expect_err("unknown id");
        assert!(missing.to_string().contains("2611.99999"), "{missing}");
    }
}
