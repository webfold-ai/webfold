//! **verify** — batch URL liveness probe (status, content type, length, latency, redirects).
//!
//! Moved out of the CLI (`webfold verify`) into the library so a server can run the same probe
//! without a second implementation. The CLI still renders the same JSON from [`VerifyResult`].

use crate::fetch::native::NativeFetcher;
use crate::fetch::{AcquisitionLimits, FetchOptions};
use std::sync::Arc;

/// The outcome of probing one URL. `error` is empty on success, otherwise a short class
/// (`tls`, `timeout`, `dns`, `forbidden`, `not-found`, `bad-request`, `unauthorized`, `connect`)
/// or the first 80 characters of the fetcher's message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyResult {
    pub url: String,
    pub status: u16,
    pub content_type: String,
    pub content_length: u64,
    pub latency_ms: u64,
    pub redirect_count: usize,
    pub error: String,
}

impl VerifyResult {
    fn failed(url: String, latency_ms: u64, error: String) -> Self {
        Self {
            url,
            status: 0,
            content_type: String::new(),
            content_length: 0,
            latency_ms,
            redirect_count: 0,
            error,
        }
    }
}

/// Map a fetcher error message to a short class.
pub fn classify_error(msg: &str) -> String {
    let lower = msg.to_ascii_lowercase();
    if lower.contains("tls") || lower.contains("handshake") || lower.contains("certificate") {
        "tls".into()
    } else if lower.contains("timeout") || lower.contains("timed out") {
        "timeout".into()
    } else if lower.contains("dns") || lower.contains("name resolve") || lower.contains("no route")
    {
        "dns".into()
    } else if lower.contains("403") {
        "forbidden".into()
    } else if lower.contains("404") {
        "not-found".into()
    } else if lower.contains("400") {
        "bad-request".into()
    } else if lower.contains("401") {
        "unauthorized".into()
    } else if lower.contains("connect") {
        "connect".into()
    } else {
        msg.chars().take(80).collect()
    }
}

/// Probe every URL, at most `parallel` at once, each bounded by `timeout_ms`. Results keep the
/// input order. The body is capped at 1 MiB and not streamed (a liveness probe, not a read).
pub async fn probe(
    fetcher: Arc<NativeFetcher>,
    urls: Vec<String>,
    parallel: usize,
    timeout_ms: u64,
) -> Vec<VerifyResult> {
    let parallel = parallel.max(1);
    let timeout = std::time::Duration::from_millis(timeout_ms);
    let limits = AcquisitionLimits {
        max_body_bytes: 1_048_576,
        deadline_ms: timeout_ms,
        stream_body: false,
    };
    let sem = Arc::new(tokio::sync::Semaphore::new(parallel));
    let mut joins = Vec::with_capacity(urls.len());
    for url in urls {
        let permit = sem.clone().acquire_owned().await;
        let fetcher = fetcher.clone();
        joins.push(tokio::spawn(async move {
            let _permit = permit;
            let t0 = std::time::Instant::now();
            let opts = FetchOptions {
                follow_redirects: true,
                max_redirects: 5,
                timeout_ms,
                ..Default::default()
            };
            let outcome =
                tokio::time::timeout(timeout, fetcher.acquire(&url, &opts, &limits)).await;
            let ms = t0.elapsed().as_millis() as u64;
            match outcome {
                Ok(Ok(env)) => {
                    let header = |name: &str| {
                        env.response
                            .headers
                            .iter()
                            .find(|(k, _)| k.eq_ignore_ascii_case(name))
                            .map(|(_, v)| v.clone())
                    };
                    VerifyResult {
                        url: env.final_url.clone(),
                        status: env.response.status,
                        content_type: header("content-type").unwrap_or_default(),
                        content_length: header("content-length")
                            .and_then(|v| v.parse::<u64>().ok())
                            .unwrap_or(0),
                        latency_ms: ms,
                        redirect_count: env.hops.len(),
                        error: String::new(),
                    }
                }
                Ok(Err(e)) => VerifyResult::failed(url, ms, classify_error(&e)),
                Err(_) => VerifyResult::failed(url, ms, "timeout".into()),
            }
        }));
    }
    let mut out = Vec::with_capacity(joins.len());
    for j in joins {
        match j.await {
            Ok(v) => out.push(v),
            Err(e) => out.push(VerifyResult::failed(String::new(), 0, format!("join: {e}"))),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::classify_error;

    #[test]
    fn errors_are_classified_into_short_classes() {
        assert_eq!(classify_error("TLS handshake failed"), "tls");
        assert_eq!(classify_error("request timed out"), "timeout");
        assert_eq!(classify_error("dns lookup failed"), "dns");
        assert_eq!(classify_error("HTTP 404"), "not-found");
        assert_eq!(classify_error("connect refused"), "connect");
        let long = "x".repeat(200);
        assert_eq!(classify_error(&long).len(), 80);
    }
}
