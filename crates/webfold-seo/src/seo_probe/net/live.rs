//! Live-network facts that cannot go through `FetchBackend`: the TLS handshake (via
//! `crate::ssl_chain`) and the time to the response head (via the `transport` client). Both
//! open their own sockets, so each one passes `net_policy::authorize` for the hop before any
//! socket opens, and only runs when `live_network` is set.

use crate::fetch::hop_guard::destination_policy;
use crate::net_policy::authorize;
use std::time::{Duration, Instant};

/// Milliseconds from sending a GET for `url` until its response head arrives. The transport
/// exposes no separate connect or TLS timing, so the figure includes TCP connect and the TLS
/// handshake for a new socket. The body is not read; the connection is dropped after the head.
/// Redirects are not followed: the head of the first response is what is timed.
pub(super) fn time_to_head(
    rt: &tokio::runtime::Handle,
    url: &str,
    timeout_ms: u64,
) -> Result<u64, String> {
    let hop = authorize(url, destination_policy())?;
    let client = transport::http_client::Client::builder()
        .redirect(false)
        .resolve(hop.origin.host.clone(), hop.pin)
        .build();
    let mut headers = transport::http_types::HeaderMap::new();
    headers.insert(
        "Accept",
        webfold::http_header::header_value("text/html,*/*;q=0.8"),
    );
    headers.insert(
        "Accept-Encoding",
        webfold::http_header::header_value("identity"),
    );
    headers.insert(
        "User-Agent",
        webfold::http_header::header_value(concat!("webfold/", env!("CARGO_PKG_VERSION"))),
    );
    let started = Instant::now();
    let request = client.get(url).headers(&headers).send_streaming();
    // The timer is created inside the runtime's context, so it is built in the async block.
    let head = rt
        .block_on(async { tokio::time::timeout(Duration::from_millis(timeout_ms), request).await });
    match head {
        Err(_) => Err(format!("time to head timed out after {timeout_ms} ms")),
        Ok(Err(e)) => Err(format!("time to head request failed: {e}")),
        Ok(Ok(_response)) => Ok(started.elapsed().as_millis() as u64),
    }
}

/// The TLS report for `host` on port 443, from `crate::ssl_chain::inspect`.
pub(super) fn tls_report(
    rt: &tokio::runtime::Handle,
    host: &str,
) -> Result<crate::ssl_chain::SslChainReport, String> {
    rt.block_on(crate::ssl_chain::inspect(host))
}
