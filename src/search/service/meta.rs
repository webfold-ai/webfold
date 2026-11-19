//! Webfold's own meta search: ask several independent indexes at once and rank by agreement.
//!
//! This is the `webfold` crate's search (`search::api` for the engines with a stable JSON or Atom
//! answer, `serp` for the HTML result pages, `search::consensus` to fuse them), driven here over the
//! guarded `NativeFetcher` so every request passes the same destination check as a scrape. No tenant
//! supplies an engine or a key. An engine that is blocked, soft-blocked, rotted or unreachable does
//! not vote; `engines` in the answer says which engines did and why the others did not.
use std::sync::Arc;

use crate::fetch::{FetchBackend, FetchOptions};
use crate::search::api;
use crate::search::consensus::{self, ConsensusHit, Verdict};
use crate::serp::{self, SerpResponse};

/// Independent indexes (each its own consensus family): three with documented JSON or Atom answers
/// and no bot evasion, two HTML result pages.
pub const DEFAULT_ENGINES: &str = "wikipedia,hn,crossref,openalex,arxiv,duckduckgo,bing";

const HTML_ENGINES: &[&str] = &["duckduckgo", "bing"];

#[derive(Debug, Clone, serde::Serialize)]
pub struct EngineReport {
    pub engine: String,
    pub family: String,
    pub verdict: String,
    pub rows: usize,
}

#[derive(Debug, Default)]
pub struct Meta {
    pub hits: Vec<ConsensusHit>,
    pub engines: Vec<EngineReport>,
}

struct Attempt {
    engine: String,
    resp: Option<SerpResponse>,
    bytes: Option<usize>,
}

/// Engines from `WEBFOLD_SEARCH_ENGINES` (comma separated), else the default set; unknown names are
/// dropped, not guessed at.
pub fn configured_engines() -> Vec<String> {
    let raw =
        std::env::var("WEBFOLD_SEARCH_ENGINES").unwrap_or_else(|_| DEFAULT_ENGINES.to_string());
    raw.split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|e| api::is_api(e) || HTML_ENGINES.contains(&e.as_str()))
        .collect()
}

fn html_url(engine: &str, q: &str) -> Option<String> {
    match engine {
        "duckduckgo" => Some(format!("https://html.duckduckgo.com/html/?q={q}")),
        "bing" => Some(format!("https://www.bing.com/search?q={q}")),
        _ => None,
    }
}

async fn attempt<F: FetchBackend>(fetcher: &F, engine: &str, q: &str, count: usize) -> Attempt {
    let opts = FetchOptions {
        timeout_ms: 8_000,
        ..FetchOptions::default()
    };
    let miss = || Attempt {
        engine: engine.to_string(),
        resp: None,
        bytes: None,
    };
    if api::is_api(engine) {
        let Some(url) = api::api_url(engine, q, count) else {
            return miss();
        };
        return match fetcher.fetch(&url, &opts).await {
            Ok(r) => {
                let body = String::from_utf8_lossy(&r.body).into_owned();
                Attempt {
                    engine: engine.to_string(),
                    resp: Some(api::normalize_api(engine, r.status, &body)),
                    bytes: Some(body.len()),
                }
            }
            Err(_) => miss(),
        };
    }
    let Some(url) = html_url(engine, q) else {
        return miss();
    };
    match fetcher.fetch(&url, &opts).await {
        Ok(r) => {
            let html = String::from_utf8_lossy(&r.body).into_owned();
            Attempt {
                engine: engine.to_string(),
                resp: serp::normalize(engine, &html, &url).ok(),
                bytes: Some(html.len()),
            }
        }
        Err(_) => miss(),
    }
}

/// API engines answer in JSON and do not soft-block, so only HTML engines get the relevance screen.
fn verdict_of(query: &str, a: &Attempt) -> Verdict {
    let q = (!api::is_api(&a.engine)).then_some(query);
    consensus::verdict(a.resp.as_ref(), a.bytes, q)
}

/// Query every engine concurrently; only engines whose verdict is healthy vote.
pub async fn search<F: FetchBackend + 'static>(
    fetcher: Arc<F>,
    query: &str,
    engines: &[String],
    count: usize,
) -> Meta {
    let q: String = query
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    let mut tasks = tokio::task::JoinSet::new();
    for e in engines {
        let (f, e, q) = (fetcher.clone(), e.clone(), q.clone());
        tasks.spawn(async move { attempt(&*f, &e, &q, count).await });
    }
    let mut attempts = Vec::new();
    while let Some(done) = tasks.join_next().await {
        if let Ok(a) = done {
            attempts.push(a);
        }
    }
    attempts.sort_by(|a, b| a.engine.cmp(&b.engine));

    let mut reports = Vec::new();
    let mut voters = Vec::new();
    for a in &attempts {
        let v = verdict_of(query, a);
        reports.push(EngineReport {
            engine: a.engine.clone(),
            family: consensus::family(&a.engine),
            verdict: format!("{v:?}").to_ascii_lowercase(),
            rows: a.resp.as_ref().map_or(0, |r| r.results.len()),
        });
        if v == Verdict::Healthy {
            if let Some(r) = a.resp.clone() {
                voters.push(r);
            }
        }
    }
    let mut hits = consensus::consensus(&voters);
    hits.truncate(count);
    Meta {
        hits,
        engines: reports,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::FetchResponse;
    use std::pin::Pin;

    /// A fetcher that answers each URL from a fixed table, so the test asserts on what was asked.
    struct Table(
        Vec<(&'static str, u16, &'static str)>,
        std::sync::Mutex<Vec<String>>,
    );

    impl FetchBackend for Table {
        fn fetch<'a>(
            &'a self,
            url: &'a str,
            _o: &'a FetchOptions,
        ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>>
        {
            self.1.lock().unwrap().push(url.to_string());
            let hit = self.0.iter().find(|(p, _, _)| url.contains(p)).copied();
            Box::pin(async move {
                match hit {
                    Some((_, status, body)) => Ok(FetchResponse {
                        status,
                        headers: vec![],
                        body: body.as_bytes().to_vec(),
                    }),
                    None => Err("no route".to_string()),
                }
            })
        }
    }

    const WIKI: &str = r#"{"query":{"search":[{"title":"Rust (programming language)","snippet":"Rust is a language","pageid":1},{"title":"Rust","snippet":"iron oxide","pageid":2}]}}"#;

    #[test]
    fn unknown_engines_are_dropped() {
        std::env::set_var("WEBFOLD_SEARCH_ENGINES", "wikipedia, EVIL, bing,../x");
        assert_eq!(configured_engines(), vec!["wikipedia", "bing"]);
        std::env::remove_var("WEBFOLD_SEARCH_ENGINES");
        assert_eq!(
            configured_engines().len(),
            DEFAULT_ENGINES.split(',').count()
        );
    }

    #[tokio::test]
    async fn a_healthy_engine_votes_and_a_dead_one_is_reported_not_hidden() {
        let f = Arc::new(Table(
            vec![("wikipedia.org", 200, WIKI)],
            Default::default(),
        ));
        let engines = vec!["wikipedia".to_string(), "hn".to_string()];
        let m = search(f.clone(), "rust language", &engines, 5).await;
        let wiki = m.engines.iter().find(|e| e.engine == "wikipedia").unwrap();
        assert_eq!(wiki.verdict, "healthy");
        assert!(wiki.rows >= 1);
        let hn = m.engines.iter().find(|e| e.engine == "hn").unwrap();
        assert_ne!(hn.verdict, "healthy", "an unreachable engine must not vote");
        assert!(!m.hits.is_empty());
        assert!(m
            .hits
            .iter()
            .all(|h| h.engines.iter().all(|e| e == "wikipedia")));
        // the query was percent-encoded into the request
        assert!(f
            .1
            .lock()
            .unwrap()
            .iter()
            .any(|u| u.contains("rust%20language")));
    }

    #[tokio::test]
    async fn a_blocked_html_engine_does_not_poison_the_result() {
        let f = Arc::new(Table(
            vec![
                ("wikipedia.org", 200, WIKI),
                (
                    "duckduckgo.com",
                    200,
                    "<html><body>Unusual traffic. Are you a robot? captcha</body></html>",
                ),
            ],
            Default::default(),
        ));
        let engines = vec!["wikipedia".to_string(), "duckduckgo".to_string()];
        let m = search(f, "rust language", &engines, 5).await;
        let ddg = m.engines.iter().find(|e| e.engine == "duckduckgo").unwrap();
        assert_ne!(ddg.verdict, "healthy");
        assert!(m
            .hits
            .iter()
            .all(|h| !h.engines.contains(&"duckduckgo".to_string())));
    }
}
