//! Standalone data plane: fixed operator scope, durable cache/index, native search, and crawl.
//! SaaS policy is deliberately absent. Public deployments must authenticate at their boundary.
use super::{
    family_weights,
    index::{SearchIndex, CRAWL_TABLE},
    meta::{MetaPolicy, MetaSearch},
    search_tiers, SearchResult,
};
use crate::{
    fetch::FetchBackend,
    iotadb::{io_err, IoResult, IotadbClient, PostingClient},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

pub struct HostService<F: FetchBackend> {
    pub fetcher: Arc<F>,
    pub corpus: SearchIndex,
    row: Arc<IotadbClient>,
    scope: String,
    pub engines: Vec<String>,
    weights: BTreeMap<String, f64>,
    /// The meta search, with the engines' state: the breaker's cooldown
    /// survives from one search to the next.
    meta: MetaSearch,
}
#[derive(serde::Serialize)]
pub struct SearchAnswer {
    pub results: Vec<SearchResult>,
    pub engines: Vec<super::EngineReport>,
    pub tiers: Vec<&'static str>,
    pub cached: bool,
    pub warnings: Vec<String>,
    /// What the fusion did: how many arm positions were read, and how many were
    /// pruned.
    pub fusion: super::fusion::FusionSummary,
}
#[derive(serde::Serialize, serde::Deserialize)]
struct CacheRecord {
    expires: u64,
    rows: Vec<SearchResult>,
}
/// Crawl-only adapter: enable NativeFetcher's robots gate and enforce a deadline
/// even for embedding backends that ignore FetchOptions.
struct CrawlBackend<F>(Arc<F>);
impl<F: FetchBackend> FetchBackend for CrawlBackend<F> {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        options: &'a crate::fetch::FetchOptions,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<crate::fetch::FetchResponse, String>>
                + Send
                + 'a,
        >,
    > {
        Box::pin(async move {
            let mut options = options.clone();
            options.rate_limit_ms = options.rate_limit_ms.max(250);
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            tokio::time::timeout(
                std::time::Duration::from_millis(options.timeout_ms.max(1)),
                self.0.fetch(url, &options),
            )
            .await
            .map_err(|_| "crawl page deadline exceeded".to_string())?
        })
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn hex(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
impl<F: FetchBackend + 'static> HostService<F> {
    pub fn new(
        fetcher: Arc<F>,
        posting: Arc<PostingClient>,
        row: Arc<IotadbClient>,
        scope: String,
        engines: Vec<String>,
        weights: &str,
    ) -> IoResult<Self> {
        if scope.trim().is_empty() || scope.len() > 512 {
            return Err(io_err("scope must be 1 to 512 bytes"));
        }
        let weights = family_weights(weights);
        Ok(Self {
            fetcher,
            corpus: SearchIndex::for_tenant(posting, CRAWL_TABLE, "webfold-index", &scope),
            row,
            scope,
            engines,
            meta: MetaSearch::new(MetaPolicy::default(), &weights),
            weights,
        })
    }
    pub async fn ready(&self) -> IoResult<()> {
        self.row.ping().await?;
        self.corpus.count().await.map(|_| ())
    }
    pub async fn search(&self, query: &str, n: usize) -> IoResult<SearchAnswer> {
        let query = query.trim();
        if query.is_empty() || query.len() > 512 {
            return Err(io_err("q must be 1 to 512 bytes"));
        }
        let n = n.clamp(1, 50);
        let key = format!(
            "webfold:search:rank-v2:{}",
            hex(
                &serde_json::to_vec(&(&self.scope, query, n, &self.engines, &self.weights))
                    .map_err(|_| io_err("cache key encoding failed"))?
            )
        );
        let mut warnings = Vec::new();
        let cached = match self.row.get(&key).await {
            Ok(Some(bytes)) => match serde_json::from_slice::<CacheRecord>(&bytes) {
                Ok(c) if c.expires > now() => Some(c.rows),
                Ok(_) => None,
                Err(_) => {
                    warnings.push("damaged cache entry ignored".into());
                    None
                }
            },
            Ok(None) => None,
            Err(_) => {
                warnings.push("durable cache unavailable".into());
                None
            }
        };
        let out = search_tiers(
            self.fetcher.clone(),
            &self.meta,
            &self.engines,
            &self.weights,
            query,
            n,
            &self.corpus,
            cached,
            None,
            async { Vec::new() },
        )
        .await?;
        if !out.operator_results.is_empty() {
            let bytes = serde_json::to_vec(&CacheRecord {
                expires: now() + 21600,
                rows: out.operator_results.clone(),
            })
            .map_err(|_| io_err("cache encoding failed"))?;
            if self.row.set(&key, &bytes).await.is_err() {
                warnings.push("results were not cached: durable cache unavailable".into());
            }
        }
        let fused = out.fused(query, n);
        let fusion = fused.summary();
        Ok(SearchAnswer {
            results: fused.results,
            engines: out.reports,
            tiers: out.tiers,
            cached: out.cached,
            warnings,
            fusion,
        })
    }
    /// Bounded same-origin crawl using core's existing crawler and guarded backend.
    /// Only a successful posting acknowledgement counts as indexed; failed pages remain diagnostic.
    pub async fn crawl(
        &self,
        url: &str,
        max_pages: usize,
        depth: usize,
    ) -> Result<serde_json::Value, String> {
        let parsed = url::Url::parse(url).map_err(|_| "invalid URL")?;
        if !matches!(parsed.scheme(), "http" | "https")
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
        {
            return Err("crawl requires an HTTP(S) URL without credentials".into());
        }
        let mut crawler =
            crate::crawl_index::CrawlIndex::new(Arc::new(CrawlBackend(self.fetcher.clone())))
                .with_fetch_timeout_ms(10000);
        let report = tokio::time::timeout(
            std::time::Duration::from_secs(120),
            crawler.crawl_report(url, Some(max_pages.clamp(1, 100)), depth.min(4)),
        )
        .await
        .map_err(|_| "crawl deadline exceeded; no pages indexed")?;
        let pages: Vec<_> = crawler
            .iter_pages()
            .map(|(url, p)| (url.clone(), p.title.clone(), p.markdown.clone()))
            .collect();
        self.corpus
            .index_pages(&pages)
            .await
            .map_err(|_| "durable index unavailable; pages were not acknowledged")?;
        Ok(
            serde_json::json!({"indexed":pages.len(), "fetched":report.fetched, "failed":report.failed.iter().map(|f| serde_json::json!({"url":f.url,"error":f.message})).collect::<Vec<_>>() }),
        )
    }
}
