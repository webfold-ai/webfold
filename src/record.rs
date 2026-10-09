//! The unified ingestion **Record** + the **Source** trait — the α of every ingest.
//!
//! extract4llm had **23 connectors and no trait**: a hand-written `match` per subcommand, each source
//! its own struct with an inconsistently-named driver (`harvest`/`fetch`/`pull`/`tap`/`extract`/`run`)
//! emitting bare `serde_json::Value`. The merge gives them **one operation and one envelope** —
//! Axiom XX: one encoder, the source kind the only freedom. webfold's own HTML→markdown scrape is the
//! first `Source` (`WebSource`); the remaining connectors (RSS · arXiv · GitHub · ArcGIS/WFS · GTFS ·
//! XLSX · NEMWEB · ACMA · OAI-PMH · OpenAlex · …) become **mechanical `Source` impls** — the named
//! next wave, one each, no new mechanism. pademelon's own extractor is a clean drop (its HTML
//! body-strip is strictly weaker than `to_blocks`); its value, the PII pass, lives in `pii.rs`.
//!
//! Zero-dep: `Record` is std-only (metadata is `Vec<(String,String)>`, not `serde_json::Value`), and
//! `Source` is generic over the platform-agnostic `FetchBackend`, so a source runs native / Workers /
//! WASM alike — the same reach webfold's core already has.

use std::pin::Pin;

use crate::fetch::{FetchBackend, FetchOptions};
use transcode::doc::html::{render, to_blocks};

/// The unified record every source produces — the envelope extract4llm never had. `text` is the clean
/// content (markdown for a web page, the row/record text for a data source); `metadata` carries the
/// per-source extras the connectors used to bury in ad-hoc JSON.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Record {
    pub id: String,
    pub url: String,
    pub title: String,
    pub text: String,
    pub source: String,
    pub timestamp: String,
    pub metadata: Vec<(String, String)>,
}

impl Record {
    /// Redact PII in place (the `pii.rs` pass) — returns the findings. The ingest→PII adjacency
    /// pademelon wired only at answer-time; here it's a first-class record pass.
    pub fn redact(&mut self) -> Vec<crate::pii::PiiFinding> {
        let (clean, findings) = crate::pii::redact(&self.text);
        self.text = clean;
        findings
    }
}

/// THE α — one source kind. One operation (`fetch` → records), the kind the only freedom. Generic
/// over `FetchBackend` so the source is platform-agnostic, exactly like webfold's core.
pub trait Source {
    /// The source kind tag (`"web"`, `"rss"`, `"arxiv"`, …) — what lands in `Record::source`.
    fn kind(&self) -> &str;

    /// Fetch and lift this source into unified records.
    fn fetch<B: FetchBackend>(
        &self,
        backend: &B,
    ) -> impl std::future::Future<Output = Result<Vec<Record>, String>> + Send;
}

/// The **web** source — webfold's HTML→markdown scrape as a `Source`. The reference impl the other
/// connectors mirror.
pub struct WebSource {
    pub url: String,
}

impl WebSource {
    pub fn new(url: impl Into<String>) -> Self {
        Self { url: url.into() }
    }
}

impl Source for WebSource {
    fn kind(&self) -> &str {
        "web"
    }

    async fn fetch<B: FetchBackend>(&self, backend: &B) -> Result<Vec<Record>, String> {
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 10,
            timeout_ms: 30000,
            ..Default::default()
        };
        let resp = backend.fetch(&self.url, &opts).await?;
        let html = String::from_utf8_lossy(&resp.body).into_owned();
        let blocks = to_blocks(&html, &self.url);
        let title = blocks
            .iter()
            .find_map(|b| b.md.strip_prefix("# ").map(str::to_string))
            .unwrap_or_default();
        let (md, _, _) = render(&blocks, None, 1);
        Ok(vec![Record {
            id: self.url.clone(),
            url: self.url.clone(),
            title,
            text: md,
            source: "web".to_string(),
            ..Default::default()
        }])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_redacts_text() {
        let mut r = Record {
            text: "contact alice@example.com or 192.168.1.1".to_string(),
            ..Default::default()
        };
        let findings = r.redact();
        assert_eq!(findings.len(), 2);
        assert!(r.text.contains("[EMAIL]"));
        assert!(r.text.contains("[IP]"));
        assert!(!r.text.contains("alice@example.com"));
    }

    // A trivial in-memory backend proves the Source trait fetches without a network.
    // The trait method is `Pin<Box<dyn Future>>`-returning (fetch.rs), not `async fn` —
    // desugar by hand so the impl matches the declared signature.
    struct StaticBackend(&'static str);
    impl FetchBackend for StaticBackend {
        fn fetch<'a>(
            &'a self,
            _url: &'a str,
            _o: &'a FetchOptions,
        ) -> Pin<
            Box<
                dyn std::future::Future<Output = Result<crate::fetch::FetchResponse, String>>
                    + Send
                    + 'a,
            >,
        > {
            Box::pin(async move {
                Ok(crate::fetch::FetchResponse {
                    status: 200,
                    headers: vec![],
                    body: self.0.as_bytes().to_vec(),
                })
            })
        }
    }

    #[test]
    fn web_source_lifts_to_a_record() {
        let html = "<html><body><h1>Title</h1><p>Hello world.</p><nav>chrome</nav></body></html>";
        let src = WebSource::new("https://example.com/");
        let recs = futures_lite_block_on(src.fetch(&StaticBackend(html)));
        let recs = recs.expect("fetch ok");
        assert_eq!(recs.len(), 1);
        assert_eq!(recs[0].source, "web");
        assert_eq!(recs[0].title, "Title");
        assert!(recs[0].text.contains("Hello world."));
        assert!(!recs[0].text.contains("chrome"), "nav dropped as chrome");
    }

    /// Minimal executor — poll the future to completion on this thread (no tokio dep in the test).
    fn futures_lite_block_on<F: std::future::Future>(mut fut: F) -> F::Output {
        use std::task::{Context, Poll};
        let mut fut = unsafe { std::pin::Pin::new_unchecked(&mut fut) };
        let waker = noop_waker();
        let mut cx = Context::from_waker(&waker);
        loop {
            if let Poll::Ready(v) = fut.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    fn noop_waker() -> std::task::Waker {
        use std::task::{RawWaker, RawWakerVTable, Waker};
        fn no_op(_: *const ()) {}
        fn clone(_: *const ()) -> RawWaker {
            RawWaker::new(std::ptr::null(), &VTABLE)
        }
        static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, no_op, no_op, no_op);
        unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) }
    }
}
