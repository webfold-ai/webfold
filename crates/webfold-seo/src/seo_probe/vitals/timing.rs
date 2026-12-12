//! Timed requests for the resources the model needs, with a per-page and a per-run budget, and the
//! modelled duration used when a request cannot be timed.

use crate::fetch::FetchOptions;
use crate::seo_probe::ProbeCx;
use std::collections::HashMap;
use std::time::Instant;

/// Timed requests per crawled page.
pub(super) const PER_PAGE_TIMED: usize = 12;
/// Timed requests per run.
pub(super) const TOTAL_TIMED: usize = 150;
/// Timeout of one timed request, in milliseconds.
pub(super) const TIMEOUT_MS: u64 = 15_000;
/// Throughput of the estimate: 1.6 Mbit/s, which is 200 bytes per millisecond.
pub(super) const THROUGHPUT_BYTES_PER_MS: u64 = 200;
/// First-byte time used by estimates when the start page's TTFB was not measured.
pub(super) const TTFB_FALLBACK_MS: u64 = 600;

/// The result of one timed request.
#[derive(Debug, Clone)]
pub(super) enum Timing {
    /// A 2xx response: wall-clock milliseconds from send to the whole body.
    Measured { ms: u64 },
    /// The request errored or returned a non-2xx status.
    Failed(String),
}

/// Where a duration came from.
#[derive(Debug, Clone)]
pub(super) enum Source {
    Measured,
    /// Modelled as `ttfb + bytes / throughput`; the text says why and which constants were used.
    Estimated(String),
}

/// A duration for one resource.
#[derive(Debug, Clone)]
pub(super) struct Duration {
    pub ms: u64,
    pub source: Source,
}

/// Times requests through `cx.backend`, caching by URL for the whole run.
pub(super) struct Timer<'a, 'b> {
    cx: &'a ProbeCx<'b>,
    cache: HashMap<String, Timing>,
    total: usize,
}

impl<'a, 'b> Timer<'a, 'b> {
    pub(super) fn new(cx: &'a ProbeCx<'b>) -> Self {
        Self {
            cx,
            cache: HashMap::new(),
            total: 0,
        }
    }

    /// The timing of `url`. A cached URL costs nothing. `None` when the page budget (`page_used`)
    /// or the run budget is spent and the URL is not cached; nothing is requested in that case.
    pub(super) fn time(&mut self, url: &str, page_used: &mut usize) -> Option<Timing> {
        if let Some(hit) = self.cache.get(url) {
            return Some(hit.clone());
        }
        if *page_used >= PER_PAGE_TIMED || self.total >= TOTAL_TIMED {
            return None;
        }
        *page_used += 1;
        self.total += 1;
        let opts = FetchOptions {
            follow_redirects: true,
            max_redirects: 5,
            timeout_ms: TIMEOUT_MS,
            cache_disabled: true,
            ..Default::default()
        };
        let started = Instant::now();
        let result = self.cx.rt.block_on(self.cx.backend.fetch(url, &opts));
        let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let timing = match result {
            Ok(resp) if (200..300).contains(&resp.status) => Timing::Measured { ms },
            Ok(resp) => Timing::Failed(format!("status {}", resp.status)),
            Err(e) => Timing::Failed(e),
        };
        self.cache.insert(url.to_string(), timing.clone());
        Some(timing)
    }
}

/// `ttfb + bytes / throughput`, in milliseconds.
pub(super) fn modelled_ms(ttfb_ms: u64, bytes: u64) -> u64 {
    ttfb_ms.saturating_add(bytes / THROUGHPUT_BYTES_PER_MS)
}

/// The duration of one resource: measured when its timing succeeded, otherwise modelled from
/// `fact_bytes` when a byte count is known. `Err` names the resource when neither is possible.
pub(super) fn duration_of(
    timer: &mut Timer<'_, '_>,
    page_used: &mut usize,
    url: &str,
    ttfb_est: u64,
    fact_bytes: Option<u64>,
) -> Result<Duration, String> {
    let reason = match timer.time(url, page_used) {
        Some(Timing::Measured { ms }) => {
            return Ok(Duration {
                ms,
                source: Source::Measured,
            })
        }
        Some(Timing::Failed(e)) => format!("request failed ({e})"),
        None => "request budget spent".to_string(),
    };
    match fact_bytes {
        Some(bytes) => Ok(Duration {
            ms: modelled_ms(ttfb_est, bytes),
            source: Source::Estimated(format!(
                "{url}: {reason}; duration modelled as ttfb {ttfb_est} ms + {bytes} bytes / {THROUGHPUT_BYTES_PER_MS} bytes per ms"
            )),
        }),
        None => Err(format!(
            "{url}: {reason} and no byte count is known, so it has no duration"
        )),
    }
}

/// `scheme://host[:port]` of an http or https URL, `None` for anything else.
pub(super) fn origin_of(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    match parsed.scheme() {
        "http" | "https" => Some(parsed.origin().ascii_serialization()),
        _ => None,
    }
}
