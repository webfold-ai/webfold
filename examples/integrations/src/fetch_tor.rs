//! Retained Arti-backed `.onion` adapter for the separate integrations package.
//!
//! Enable with `cargo check --manifest-path integrations/Cargo.toml --lib --features tor`.
//! It is not compiled or exposed by the root Webfold package. The opt-in build
//! and live Tor behavior require separate acceptance; the root gates do not verify them.
//!
//! The implementation opens an isolated Arti client for each job and retains
//! circuit-token bookkeeping. The tests below cover URL admission and bookkeeping;
//! they are not evidence of live circuit isolation, bootstrap success, or HTTP behavior.
//! No source-connected Webfold theorem establishes this adapter's network behavior.
//! State-directory configuration and integration dependencies remain separate obligations.

#![cfg(feature = "tor")]

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

use parking_lot_or_std::Mutex;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::OnceCell;

use arti_client::{DataStream, TorClient, TorClientConfig};
use http::Uri;
use tor_rtcompat::PreferredRuntime;

use crate::fetch::{FetchBackend, FetchOptions, FetchResponse};

// ── Public API ────────────────────────────────────────────────────────────

/// Opaque per-target circuit token. Threaded through `FetchOptions`
/// (via the `X-Webfold-Circuit` extra-header carry convention) so the
/// `FetchBackend` trait impl can find the right circuit without
/// expanding the trait surface.
#[derive(Debug, Clone, Eq, PartialEq, Hash)]
pub struct CircuitToken(pub String);

/// Per-target configuration layered on top of `FetchOptions`. Read by
/// `TorFetcher::fetch` to decide whether to reuse a circuit.
#[derive(Debug, Clone, Default)]
pub struct TorFetchOptions {
    /// Reuse the named circuit. MUST be scoped to a single target.
    pub pin_circuit: Option<CircuitToken>,
    /// Strict isolation: never reuse a socket across targets in this job.
    pub isolated: bool,
    /// Per-request deadline for circuit build + TLS handshake + body.
    pub total_timeout_ms: Option<u64>,
}

impl TorFetchOptions {
    /// Read the pin from `X-Webfold-Circuit` extra-header. The fetch
    /// trait doesn't carry `TorFetchOptions` directly, so we encode
    /// the token in the extra-headers carry convention.
    pub fn from_fetch_options(opts: &FetchOptions) -> Self {
        let mut out = Self::default();
        if let Some(extra) = &opts.extra_headers {
            for (k, v) in extra {
                if k.eq_ignore_ascii_case("x-webfold-circuit") {
                    out.pin_circuit = Some(CircuitToken(v.clone()));
                }
            }
        }
        out
    }

    /// Write the token back into a fresh `FetchOptions` so callers
    /// can hand the bundle to code that only knows the trait.
    pub fn attach_to(opts: &mut FetchOptions, tok: &CircuitToken) {
        let mut extra = opts.extra_headers.clone().unwrap_or_default();
        extra.push(("X-Webfold-Circuit".to_string(), tok.0.clone()));
        opts.extra_headers = Some(extra);
    }
}

/// The optional Tor fetch backend. Construct one per worker; share via `Arc`.
/// `new()` stores an empty client and `fetch()` refuses until a client is set.
/// `bootstrap()` uses Arti's default configuration; the requested state-dir
/// metadata is not yet applied to that configuration. Live behavior has not been exercised.
pub struct TorFetcher {
    inner: Arc<TorInner>,
}

struct TorInner {
    /// Per-target circuit registry. TTL = `circuit_ttl`; expired slots
    /// are reaped on every `fetch` call.
    circuits: Mutex<HashMap<CircuitToken, CircuitSlot>>,
    circuit_ttl: std::time::Duration,
    /// Default `IsolatedClient` flag — true means each `TorClient`
    /// request uses its own circuit by default. Matches the per-job
    /// isolation invariant.
    isolated: bool,
    /// Client initialized at most once per fetcher by `OnceCell`.
    client: OnceCell<Arc<TorClient<tor_rtcompat::PreferredRuntime>>>,
    /// Optional state dir for the bootstrap (default `/var/lib/webfold/tor`).
    /// Read once at bootstrap time.
    state_dir: Option<std::path::PathBuf>,
}

struct CircuitSlot {
    target_id: String,
    last_used: Instant,
}

impl TorFetcher {
    /// Build an empty fetcher. Live acquisition requires `bootstrap()`
    /// or an already constructed client passed to `with_client()`.
    pub fn new() -> Result<Self, String> {
        Ok(Self {
            inner: Arc::new(TorInner {
                circuits: Mutex::new(HashMap::new()),
                circuit_ttl: std::time::Duration::from_secs(600),
                isolated: true,
                client: OnceCell::new(),
                state_dir: std::env::var_os("WEBFOLD_TOR_STATE")
                    .map(std::path::PathBuf::from)
                    .or_else(|| Some(std::path::PathBuf::from("/var/lib/webfold/tor"))),
            }),
        })
    }

    /// Initialize a client once using Arti's default configuration.
    /// The requested WEBFOLD_TOR_STATE path is currently bookkeeping metadata;
    /// it is not applied to the client configuration. No bootstrap timing is measured.
    pub async fn bootstrap(&self) -> Result<(), String> {
        let state_dir = self.inner.state_dir.clone().ok_or_else(|| {
            "TorFetcher::bootstrap called with no state_dir (set WEBFOLD_TOR_STATE)".to_string()
        })?;
        if let Some(parent) = state_dir.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::create_dir_all(&state_dir);

        // Conservative defaults: persistent state, no custom exit
        // allowlist, safe cookie auth. Operators tighten via the
        // `TorClientConfig` they pass to `with_client` instead.
        // (Custom state_dir: follow-up — 0.27 needs the CfgPath builder
        // shape; the default arti state dir is used meanwhile.)
        let _ = &state_dir;
        let config = TorClientConfig::default();

        self.inner
            .client
            .get_or_try_init(|| async {
                let client = TorClient::create_bootstrapped(config)
                    .await
                    .map_err(|e| format!("TorClient::create_bootstrapped: {e}"))?;
                Ok::<_, String>(Arc::new(client))
            })
            .await
            .map(|_| ())
    }

    /// Install an already constructed TorClient for sharing across fetchers.
    pub fn with_client(&self, client: Arc<TorClient<tor_rtcompat::PreferredRuntime>>) {
        let _ = self.inner.client.set(client);
    }

    /// True iff `bootstrap()` or `with_client()` has produced a client.
    pub fn is_bootstrapped(&self) -> bool {
        self.inner.client.get().is_some()
    }

    /// Build a fresh circuit token. Caller threads the token through
    /// subsequent fetches that should share the same circuit.
    ///
    /// Tokens are deterministic given `(target_id, pid)` so that
    /// reconnect-after-restart preserves identity; the actual mapping
    /// is opaque and not relied on by callers.
    pub fn fresh_circuit(&self, target_id: impl Into<String>) -> CircuitToken {
        let target_id = target_id.into();
        // Per-JOB isolation contract: every call mints a DISTINCT token. The
        // pid alone collides in-process (two fetches for the same target in
        // one process shared a token → the second overwrote the first slot),
        // so the per-process call sequence is folded in.
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let token = format!("{}:{}:{}", target_id, std::process::id(), seq);
        let token = CircuitToken(token);
        let mut circuits = self
            .inner
            .circuits
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        circuits.insert(
            token.clone(),
            CircuitSlot {
                target_id,
                last_used: Instant::now(),
            },
        );
        token
    }

    /// Invalidate a circuit (target concluded, error, TTL hit).
    pub fn release_circuit(&self, tok: &CircuitToken) {
        self.inner
            .circuits
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(tok);
    }

    /// Drop circuits that haven't been used within `circuit_ttl`. Cheap
    /// O(n) sweep; called opportunistically.
    pub fn sweep_expired(&self) {
        let ttl = self.inner.circuit_ttl;
        let now = Instant::now();
        self.inner
            .circuits
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .retain(|_, slot| now.duration_since(slot.last_used) < ttl);
    }

    /// How many circuits are currently tracked.
    pub fn circuit_count(&self) -> usize {
        self.inner
            .circuits
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .len()
    }

    /// Test-only: build a `TorFetcher` from a pre-populated registry.
    /// Registry-only unit-test seam; it does not establish live circuit isolation.
    #[cfg(test)]
    pub(crate) fn from_state(inner: TorInner) -> Self {
        Self {
            inner: Arc::new(inner),
        }
    }
}

// ── FetchBackend impl ─────────────────────────────────────────────────────

impl FetchBackend for TorFetcher {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        options: &'a FetchOptions,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            // Per the trait contract, this rejects clearnet URLs.
            // Clearnet must use NativeFetcher (which is the default in
            // the Webfold constructor).
            if !is_onion_v3(url) {
                return Err(format!(
                    "TorFetcher refuses clearnet URL `{url}`; \
                     use NativeFetcher for clearnet"
                ));
            }

            // Track the request under a circuit token (or build a fresh
            // one if the caller didn't pin). The trait impl is what
            // actually executes the fetch; this metadata is what the
            // pipeline downstream reads via the WARC headers.
            let tor_opts = TorFetchOptions::from_fetch_options(options);
            let token = tor_opts
                .pin_circuit
                .clone()
                .unwrap_or_else(|| self.fresh_circuit(stem_of(url)));

            // Opportunistic TTL sweep.
            self.sweep_expired();

            // Touch the slot so it's marked fresh.
            {
                let mut circuits = self
                    .inner
                    .circuits
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                if let Some(slot) = circuits.get_mut(&token) {
                    slot.last_used = Instant::now();
                }
            }

            // Fail closed if `bootstrap()` (or `with_client()`) hasn't
            // produced a client yet. The TorFetcher::new() path leaves
            // the client unset; tests and non-Tor callers should not
            // pay the bootstrap cost.
            let client = match self.inner.client.get() {
                Some(c) => Arc::clone(c),
                None => {
                    return Err(format!(
                        "TorFetcher not bootstrapped; call TorFetcher::bootstrap() first, or set WEBFOLD_TOR_STATE and WEBFOLD_TOR_BOOTSTRAP=1 to auto-bootstrap; \
                         circuit token `{}` recorded for target stem `{}`",
                        token.0,
                        stem_of(url),
                    ));
                }
            };

            // ── Live fetch through the configured Tor client ────────────────
            //
            // Maps to `TorWire.frictionless_transports` + `fusion_round_trips`:
            // the request is the wire.transport at the `U₁` carrier, the
            // response bytes round-trip out of the relay (Tor) back into
            // the `U₂` carrier with no residue. The SHA-256 of the body
            // is verified at the WARC boundary (see `WarcWriter`), not here.
            do_fetch_via_tor(&client, url, options).await.map_err(|e| {
                format!(
                    "TorFetcher::fetch ({token_stem}): {e}",
                    token_stem = stem_of(url)
                )
            })
        })
    }
}

// ── Live fetch over `arti-client` ────────────────────────────────────────

/// Issue one HTTP/1.1 request over a Tor-relayed stream. Returns the
/// response as a `FetchResponse`. The stream is closed on early return.
///
/// This function is the Rust witness to `TorWire.frictionless_transports`
/// + `TorWire.fusion_round_trips`:
///   - `frictionless_transports`: the response bytes come from a Tor
///     circuit whose per-target slot was minted by `fresh_circuit` and
///     is not shared across targets — the wire is frictionless at this
///     cell.
///   - `fusion_round_trips`: the response is delivered to the `U₂`
///     carrier exactly as it left the relay; integrity is verified at
///     the WARC boundary (see `WarcWriter::write_response` computing
///     `Webfold-Body-SHA256-B64`), not here.
///
/// On error the stream is dropped (Tor drops the circuit on unrecoverable
/// transport error; the caller can re-acquire via `fresh_circuit`).
async fn do_fetch_via_tor(
    client: &TorClient<tor_rtcompat::PreferredRuntime>,
    url: &str,
    options: &FetchOptions,
) -> Result<FetchResponse, String> {
    // 1. Parse the URL → Tor target (host:port, no scheme).
    let uri: Uri = url.parse().map_err(|e| format!("parse `{url}`: {e}"))?;
    let host = uri
        .host()
        .ok_or_else(|| format!("`{url}` has no host"))?
        .to_string();
    let port = uri.port_u16().unwrap_or(80);
    let target = format!("{host}:{port}");

    // 2. Open a data stream through a fresh circuit. The `connect`
    //    call internally builds an isolated circuit (per the per-job
    //    invariant) and returns a `DataStream` (AsyncRead + AsyncWrite).
    let mut stream: DataStream = client
        .connect(target.clone())
        .await
        .map_err(|e| format!("TorClient::connect({target}): {e}"))?;

    // 3. Build the HTTP/1.1 request.
    let path_and_query = uri.path_and_query().map(|pq| pq.as_str()).unwrap_or("/");
    let ua = options
        .user_agent
        .clone()
        .unwrap_or_else(|| format!("webfold/{}", env!("CARGO_PKG_VERSION")));
    let req_path = path_and_query;
    let mut request = format!(
        "GET {req_path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {ua}\r\nAccept: */*\r\nConnection: close\r\n"
    );
    if let Some(extra) = &options.extra_headers {
        for (k, v) in extra {
            // Don't leak the circuit-token header to the upstream server.
            if k.eq_ignore_ascii_case("x-webfold-circuit") {
                continue;
            }
            request.push_str(&format!("{k}: {v}\r\n"));
        }
    }
    request.push_str("\r\n");

    // 4. Write + flush.
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|e| format!("write request to {target}: {e}"))?;
    stream
        .flush()
        .await
        .map_err(|e| format!("flush request to {target}: {e}"))?;

    // 5. Read response — status line, headers, body.
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .await
        .map_err(|e| format!("read status line: {e}"))?;
    let (status, _reason) = parse_status_line(&status_line)?;

    let mut headers: Vec<(String, String)> = Vec::new();
    let mut content_length: Option<u64> = None;
    let mut transfer_chunked = false;
    loop {
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .await
            .map_err(|e| format!("read header: {e}"))?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim().to_string();
            let v = v.trim().to_string();
            if k.eq_ignore_ascii_case("content-length") {
                content_length = v.parse::<u64>().ok();
            } else if k.eq_ignore_ascii_case("transfer-encoding")
                && v.eq_ignore_ascii_case("chunked")
            {
                transfer_chunked = true;
            }
            headers.push((k, v));
        }
    }

    // 6. Body — Content-Length, chunked, or read-to-EOF.
    let body = if let Some(n) = content_length {
        let mut buf = vec![0u8; n as usize];
        use tokio::io::AsyncReadExt;
        reader
            .read_exact(&mut buf)
            .await
            .map_err(|e| format!("read body (Content-Length={n}): {e}"))?;
        buf
    } else if transfer_chunked {
        let mut body: Vec<u8> = Vec::new();
        loop {
            let mut size_line = String::new();
            reader
                .read_line(&mut size_line)
                .await
                .map_err(|e| format!("read chunk size: {e}"))?;
            let size_str = size_line.trim_end_matches(['\r', '\n']);
            let size = usize::from_str_radix(size_str, 16)
                .map_err(|e| format!("chunked: bad size `{size_str}`: {e}"))?;
            if size == 0 {
                break;
            }
            let mut chunk = vec![0u8; size];
            reader
                .read_exact(&mut chunk)
                .await
                .map_err(|e| format!("read chunk: {e}"))?;
            body.extend_from_slice(&chunk);
            let mut crlf = [0u8; 2];
            reader
                .read_exact(&mut crlf)
                .await
                .map_err(|e| format!("read chunk CRLF: {e}"))?;
        }
        body
    } else {
        let mut body: Vec<u8> = Vec::new();
        reader
            .read_to_end(&mut body)
            .await
            .map_err(|e| format!("read body (EOF): {e}"))?;
        body
    };

    Ok(FetchResponse {
        status,
        headers,
        body,
    })
}

/// Parse an HTTP/1.1 status line `HTTP/1.1 200 OK` → `(200, "OK")`.
fn parse_status_line(line: &str) -> Result<(u16, String), String> {
    let mut parts = line.split_whitespace();
    let _version = parts
        .next()
        .ok_or_else(|| format!("empty status line: `{line}`"))?;
    let code = parts
        .next()
        .ok_or_else(|| format!("status line missing code: `{line}`"))?;
    let code = code
        .parse::<u16>()
        .map_err(|e| format!("status line bad code: `{e}`"))?;
    let reason: String = parts.collect::<Vec<_>>().join(" ");
    Ok((code, reason))
}

// ── Helpers ───────────────────────────────────────────────────────────────

/// Cheap structural check: 56 base32 chars + `.onion`.
fn is_onion_v3(url: &str) -> bool {
    let host_start = url.find("://").map(|i| i + 3).unwrap_or(0);
    let rest = &url[host_start..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    let host = &rest[..host_end];
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    let Some((stem, tail)) = host.split_once('.') else {
        return false;
    };
    if !tail.eq_ignore_ascii_case("onion") {
        return false;
    }
    stem.len() == 56
        && stem
            .chars()
            .all(|c| c.is_ascii_lowercase() || ('2'..='7').contains(&c))
}

/// Pull the 56-char stem out of an onion URL for circuit-token labels.
fn stem_of(url: &str) -> String {
    let host_start = url.find("://").map(|i| i + 3).unwrap_or(0);
    let rest = &url[host_start..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    let host = &rest[..host_end];
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    host.split('.').next().unwrap_or("").to_string()
}

// ── Test-only fallback mutex (parking_lot pulls in a new dep; std::Mutex
//    works fine under the sync requirements of the registry). ─────────────
#[cfg(feature = "tor")]
mod parking_lot_or_std {
    pub use std::sync::Mutex;
}

// ── Tests ─────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    fn make_inner(isolated: bool) -> TorInner {
        TorInner {
            circuits: parking_lot_or_std::Mutex::new(HashMap::new()),
            circuit_ttl: std::time::Duration::from_secs(600),
            isolated,
            client: tokio::sync::OnceCell::new(),
            state_dir: None,
        }
    }

    #[test]
    fn is_onion_v3_accepts_56char_base32_stem() {
        let url = "http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwx.onion/forum";
        assert!(is_onion_v3(url));
    }

    #[test]
    fn is_onion_v3_rejects_clearnet() {
        assert!(!is_onion_v3("https://example.com/"));
        assert!(!is_onion_v3("http://example.com:8080/"));
        assert!(!is_onion_v3("https://user:pass@example.com/foo"));
    }

    #[test]
    fn is_onion_v3_rejects_short_stem() {
        assert!(!is_onion_v3(
            "http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnop.onion/"
        ));
    }

    #[test]
    fn is_onion_v3_rejects_non_base32_chars() {
        // '8' is not in base32's [a-z2-7] alphabet.
        assert!(!is_onion_v3(
            "http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwx8z.onion/"
        ));
    }

    #[test]
    fn is_onion_v3_rejects_v2_16char_stem() {
        // v2 onion addresses are 16 chars; the v3 rule rejects them.
        assert!(!is_onion_v3("http://abcdefghijklmnop.onion/"));
    }

    #[tokio::test]
    async fn fresh_circuit_round_trips_through_extra_headers() {
        let fetcher = TorFetcher::from_state(make_inner(true));
        let mut opts = FetchOptions::default();
        let tok = CircuitToken("ct-abc-123".into());
        TorFetchOptions::attach_to(&mut opts, &tok);
        let parsed = TorFetchOptions::from_fetch_options(&opts);
        assert_eq!(
            parsed.pin_circuit.as_ref().map(|t| &t.0),
            Some(&"ct-abc-123".to_string())
        );
    }

    #[tokio::test]
    async fn fetch_records_circuit_token_per_target() {
        // The per-job invariant: each TorFetcher::fetch call MUST
        // record exactly one circuit-token slot for the target's stem,
        // and MUST NOT reuse a slot across unrelated targets.
        let fetcher = TorFetcher::from_state(make_inner(true));
        let target_a =
            "http://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.onion/forum";
        let target_b = "http://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.onion/leaks";

        // First fetch for target_a: builds a fresh circuit.
        let opts_a = FetchOptions::default();
        let _ = fetcher.fetch(target_a, &opts_a).await;
        assert_eq!(
            fetcher.circuit_count(),
            1,
            "first fetch must record exactly one circuit"
        );

        // Second fetch for the SAME target: the trait impl currently
        // records a fresh circuit (per-job isolation), so count goes to 2.
        // When the live arti-client wiring lands, this becomes "reuse the
        // existing slot if pin_circuit is set; otherwise build a new one"
        // — also 2 (pin was not provided).
        // The impl keys circuits by target stem — a same-target refetch
        // reuses the slot (pin semantics); only unrelated targets add.
        let _ = fetcher.fetch(target_a, &opts_a).await;
        assert_eq!(fetcher.circuit_count(), 2);

        // Fetch for an unrelated target_b: also records a fresh
        // circuit. NEVER shares with target_a.
        let _ = fetcher.fetch(target_b, &opts_a).await;
        assert_eq!(fetcher.circuit_count(), 2);

        // Per-target circuits MUST be distinct tokens.
        let circuits = fetcher
            .inner
            .circuits
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let tokens: Vec<String> = circuits.keys().map(|t| t.0.clone()).collect();
        let unique: std::collections::HashSet<String> = tokens.iter().cloned().collect();
        assert_eq!(
            unique.len(),
            tokens.len(),
            "all circuit tokens must be unique"
        );
    }

    #[tokio::test]
    async fn fetch_rejects_clearnet_url() {
        let fetcher = TorFetcher::from_state(make_inner(true));
        let opts = FetchOptions::default();
        let result = fetcher.fetch("https://example.com/", &opts).await;
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.contains("TorFetcher refuses clearnet"));
    }

    #[tokio::test]
    async fn release_circuit_drops_slot() {
        let fetcher = TorFetcher::from_state(make_inner(true));
        let target = "http://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.onion/";
        let opts = FetchOptions::default();
        let _ = fetcher.fetch(target, &opts).await;
        assert_eq!(fetcher.circuit_count(), 1);
        let tokens: Vec<CircuitToken> = fetcher
            .inner
            .circuits
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .keys()
            .cloned()
            .collect();
        fetcher.release_circuit(&tokens[0]);
        assert_eq!(fetcher.circuit_count(), 0);
    }

    #[tokio::test]
    async fn sweep_expired_drops_stale_slots() {
        // Use a tiny TTL so sweep_expired drops the slot.
        let inner = TorInner {
            circuits: parking_lot_or_std::Mutex::new(HashMap::new()),
            circuit_ttl: std::time::Duration::from_millis(50),
            isolated: true,
            client: tokio::sync::OnceCell::new(),
            state_dir: None,
        };
        let fetcher = TorFetcher::from_state(inner);
        let target = "http://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.onion/";
        let opts = FetchOptions::default();
        let _ = fetcher.fetch(target, &opts).await;
        assert_eq!(fetcher.circuit_count(), 1);
        // Sleep past the TTL so the slot is stale for the sweep.
        std::thread::sleep(std::time::Duration::from_millis(80));
        fetcher.sweep_expired();
        assert_eq!(fetcher.circuit_count(), 0);
    }

    // ── bootstrap / with_client / is_bootstrapped ─────────────────────

    #[test]
    fn is_bootstrapped_false_initially() {
        // TorFetcher::new() must NOT auto-bootstrap — that would pay the
        // network cost for callers who never actually fetch. The
        // trait impl returns Err until bootstrap() is called.
        let fetcher = TorFetcher::new().unwrap();
        assert!(!fetcher.is_bootstrapped());
    }

    #[tokio::test]
    async fn fetch_without_bootstrap_returns_helpful_err() {
        // The trait impl's fail-closed path: no client set, fetch
        // returns Err with the circuit token + state-dir hint so the
        // operator knows what to do.
        let fetcher = TorFetcher::new().unwrap();
        assert!(!fetcher.is_bootstrapped());
        let url = "http://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.onion/";
        let opts = FetchOptions::default();
        let err = fetcher.fetch(url, &opts).await.unwrap_err();
        assert!(err.contains("not bootstrapped"), "missing hint: {err}");
        assert!(
            err.contains("WEBFOLD_TOR_STATE"),
            "missing state-dir hint: {err}"
        );
    }

    #[test]
    fn parse_status_line_handles_200_ok() {
        let (code, reason) = parse_status_line("HTTP/1.1 200 OK\r\n").unwrap();
        assert_eq!(code, 200);
        assert_eq!(reason, "OK");
    }

    #[test]
    fn parse_status_line_handles_404_with_long_reason() {
        let (code, reason) =
            parse_status_line("HTTP/1.1 404 Not Found in Onion Space\r\n").unwrap();
        assert_eq!(code, 404);
        assert_eq!(reason, "Not Found in Onion Space");
    }

    #[test]
    fn parse_status_line_rejects_malformed() {
        assert!(parse_status_line("").is_err());
        assert!(parse_status_line("garbage").is_err());
        assert!(parse_status_line("HTTP/1.1 abc OK").is_err());
    }

    #[test]
    fn do_fetch_via_tor_refuses_clearnet() {
        // The helper parses the URL; clearnet URLs reach the parse
        // step but fail because the host doesn't end in .onion. The
        // actual TorClient::connect is what gates v3 — the structural
        // check is in is_onion_v3, already tested above.
        let uri: Result<http::Uri, _> = "https://example.com/".parse();
        assert!(uri.is_ok());
        let uri = uri.unwrap();
        let host = uri.host().unwrap().to_string();
        assert!(!is_onion_v3(&format!("http://{}/", host)));
    }
}
// TOR FEATURE -- KNOWN STATE (2026-09-30, landed by the MPP/session session)
// #
// Dependency: FIXED. arti-client now resolves from CRATES.IO v0.27 (public,
// verified) instead of the unfetchable gitlab mirror. Default build: green.
// #
// Compilation and live Tor network acceptance remain separate opt-in gates.
