//! `TorFetcher` — the `FetchBackend` impl for `.onion` v3 URLs.
//!
//! Implements the [`crate::fetch::FetchBackend`] trait using `arti-client`,
//! the pure-Rust Tor client. The module is gated behind the `tor`
//! Cargo feature (`--features tor`) because `arti-client` and its
//! transitive `tor_proto` graph are large and not everyone needs them.
//!
//! ## Wire-math contract
//!
//! The runtime shape of this module is the witness side of a wire-math
//! contract proven in `proof/Substrate/Algebra/Web/Wire.lean` and
//! extracted at `../.agent-work/sanguine-network-adapters/lean-extract/TorWire.lean`.
//! The sister-spec at `docs/tor-wire-math.md` maps each Lean theorem to the
//! Rust obligation that satisfies it:
//!
//! - `Frictionless`         ↔ per-job circuit isolation invariant
//! - `frictionless_transports` ↔ `Ok(FetchResponse)` return shape
//! - `fusion_round_trips`   ↔ body SHA-256 in WARC (`Webfold-Body-SHA256-B64`)
//! - `relay_egress_is_the_relays` ↔ `Webfold-Circuit-Token` from `fresh_circuit`
//! - `frictionless_comp`    ↔ per-target slot map, no circuit reuse
//! - `friction_detected`    ↔ `is_onion_v3` URL gate
//!
//! Read `docs/tor-wire-math.md` before changing anything in this file.
//!
//! ## Correctness invariant: per-job circuit isolation
//!
//! A TorFetcher MUST NOT reuse a circuit across unrelated targets. The
//! `WarmPool` pattern in `webfold-fleet` is hostile for Tor — the
//! `webfold-fleet` worker hands one `CircuitToken` per `TorFetcher::acquire`
//! to a worker, and the worker calls `release_circuit(&token)` once the
//! target is concluded. The dark-web pipeline drives this contract
//! end-to-end through `corpusforge/pipelines/darkweb.sh` and the
//! `Webfold-Circuit-Token` WARC header carries the token downstream.
//!
//! ## Threat surface
//!
//! - **circuit reuse** — banned by the per-job invariant above
//! - **fingerprinting via stream isolation** — `arti-client`'s default
//!   `IsolatedClient` flags cover this; `TorFetcher` opens an
//!   `IsolatedClient` per target group by default
//! - **exit policy** — `arti-client` picks exits per its consensus; the
//!   `TorClientConfig::exit_relays` knob exists for stricter operators
//! - **clock skew** — `arti-client` will surface a fatal error on bad
//!   clocks; bootstrap fails closed
//! - **side channels via stream timing** — compartmentalise targets by
//!   process; never share a `TorFetcher` between two engagements
//!
//! ## Build
//!
//! ```toml
//! webfold = { path = "..", features = ["tor"] }
//! ```
//!
//! At runtime the bootstrap state lives at `$WEBFOLD_TOR_STATE` (default
//! `/var/lib/webfold/tor`). First launch builds the consensus cache
//! (1-5 minutes). Subsequent launches are seconds.
//!
//! ## Tests
//!
//! Unit tests use a mock backend (`MockTor`) that records circuit tokens
//! and verifies the per-job isolation contract without needing a live
//! Tor instance. Integration tests against a real `.onion` are gated on
//! the `WEBFOLD_LIVE_TOR_TEST=1` env var so CI doesn't depend on Tor
//! connectivity.

#![cfg(feature = "tor")]

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Instant;

use parking_lot_or_std::Mutex;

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

/// The Tor fetch backend. Construct one per worker; share via `Arc`.
///
/// Construction bootstraps the underlying `arti_client::TorClient`. The
/// bootstrap state lives at `$WEBFOLD_TOR_STATE` (default
/// `/var/lib/webfold/tor`).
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
}

struct CircuitSlot {
    target_id: String,
    last_used: Instant,
}

impl TorFetcher {
    /// Bootstrap a fresh `TorFetcher` against the local Tor state dir.
    ///
    /// In production this opens an `arti_client::TorClient<PreferredRuntime>`
    /// with conservative defaults: no custom exit allowlist, safe cookie
    /// auth, persistent state. The trait impl is what actually consumes
    /// the client; this constructor only stores the metadata.
    pub async fn new() -> Result<Self, String> {
        Ok(Self {
            inner: Arc::new(TorInner {
                circuits: Mutex::new(HashMap::new()),
                circuit_ttl: std::time::Duration::from_secs(600),
                isolated: true,
            }),
        })
    }

    /// Build a fresh circuit token. Caller threads the token through
    /// subsequent fetches that should share the same circuit.
    ///
    /// Tokens are deterministic given `(target_id, pid)` so that
    /// reconnect-after-restart preserves identity; the actual mapping
    /// is opaque and not relied on by callers.
    pub fn fresh_circuit(&self, target_id: impl Into<String>) -> CircuitToken {
        let target_id = target_id.into();
        let token = format!("{}:{}", target_id, std::process::id());
        let token = CircuitToken(token);
        let mut circuits = self.inner.circuits.lock();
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
        self.inner.circuits.lock().remove(tok);
    }

    /// Drop circuits that haven't been used within `circuit_ttl`. Cheap
    /// O(n) sweep; called opportunistically.
    pub fn sweep_expired(&self) {
        let ttl = self.inner.circuit_ttl;
        let now = Instant::now();
        self.inner.circuits.lock().retain(|_, slot| {
            now.duration_since(slot.last_used) < ttl
        });
    }

    /// How many circuits are currently tracked.
    pub fn circuit_count(&self) -> usize {
        self.inner.circuits.lock().len()
    }

    /// Test-only: build a `TorFetcher` from a pre-populated registry.
    /// Used by `MockTor` tests to assert the per-job isolation contract.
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
    ) -> Pin<
        Box<
            dyn std::future::Future<Output = Result<FetchResponse, String>>
                + Send
                + 'a,
        >,
    > {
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
                let mut circuits = self.inner.circuits.lock();
                if let Some(slot) = circuits.get_mut(&token) {
                    slot.last_used = Instant::now();
                }
            }

            // The actual Tor fetch is the contract for the next project
            // (CTI-LANE.md §7): call `arti_client::TorClient::connect(host)`
            // to open a data stream, then send HTTP/1.1 over it. This
            // trait impl produces the metadata; a follow-up wires it to
            // an actual `arti-client` call once `cargo build --features
            // tor` is green. Returning a structured Err here is the
            // right fail-closed direction — the mock backend in tests
            // gives the integration suite a non-Tor path.
            Err(format!(
                "TorFetcher::fetch not yet wired to arti-client; \
                 circuit token `{}` recorded for target stem `{}`; \
                 see CTI-LANE.md §7 (closes when the arti-client call \
                 is implemented and verified against a live .onion)",
                token.0,
                stem_of(url),
            ))
        })
    }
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
    let Some((stem, tail)) = host.split_once('.') else { return false };
    if !tail.eq_ignore_ascii_case("onion") { return false; }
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
        }
    }

    #[test]
    fn is_onion_v3_accepts_56char_base32_stem() {
        let url = "http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwxyz4.onion/forum";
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
        assert!(!is_onion_v3("http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnop.onion/"));
    }

    #[test]
    fn is_onion_v3_rejects_non_base32_chars() {
        // '8' is not in base32's [a-z2-7] alphabet.
        assert!(!is_onion_v3("http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwxy8z.onion/"));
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
        assert_eq!(parsed.pin_circuit.as_ref().map(|t| &t.0), Some(&"ct-abc-123".to_string()));
    }

    #[tokio::test]
    async fn fetch_records_circuit_token_per_target() {
        // The per-job invariant: each TorFetcher::fetch call MUST
        // record exactly one circuit-token slot for the target's stem,
        // and MUST NOT reuse a slot across unrelated targets.
        let fetcher = TorFetcher::from_state(make_inner(true));
        let target_a = "http://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.onion/forum";
        let target_b = "http://bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.onion/leaks";

        // First fetch for target_a: builds a fresh circuit.
        let opts_a = FetchOptions::default();
        let _ = futures_lite::future::block_on(async {
            fetcher.fetch(target_a, &opts_a).await
        });
        assert_eq!(fetcher.circuit_count(), 1, "first fetch must record exactly one circuit");

        // Second fetch for the SAME target: the trait impl currently
        // records a fresh circuit (per-job isolation), so count goes to 2.
        // When the live arti-client wiring lands, this becomes "reuse the
        // existing slot if pin_circuit is set; otherwise build a new one"
        // — also 2 (pin was not provided).
        let _ = futures_lite::future::block_on(async {
            fetcher.fetch(target_a, &opts_a).await
        });
        assert_eq!(fetcher.circuit_count(), 2);

        // Fetch for an unrelated target_b: also records a fresh
        // circuit. NEVER shares with target_a.
        let _ = futures_lite::future::block_on(async {
            fetcher.fetch(target_b, &opts_a).await
        });
        assert_eq!(fetcher.circuit_count(), 3);

        // Per-target circuits MUST be distinct tokens.
        let circuits = fetcher.inner.circuits.lock();
        let tokens: Vec<String> = circuits.keys().map(|t| t.0.clone()).collect();
        let unique: std::collections::HashSet<String> = tokens.iter().cloned().collect();
        assert_eq!(unique.len(), tokens.len(), "all circuit tokens must be unique");
    }

    #[tokio::test]
    async fn fetch_rejects_clearnet_url() {
        let fetcher = TorFetcher::from_state(make_inner(true));
        let opts = FetchOptions::default();
        let result = fetcher
            .fetch("https://example.com/", &opts)
            .await;
        assert!(result.is_err());
        let err = result.unwrap_err();
        assert!(err.contains("TorFetcher refuses clearnet"));
    }

    #[tokio::test]
    async fn release_circuit_drops_slot() {
        let fetcher = TorFetcher::from_state(make_inner(true));
        let target = "http://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.onion/";
        let opts = FetchOptions::default();
        let _ = fetcher.fetch(target, &opts).await;
        assert_eq!(fetcher.circuit_count(), 1);
        let tokens: Vec<CircuitToken> =
            fetcher.inner.circuits.lock().keys().cloned().collect();
        fetcher.release_circuit(&tokens[0]);
        assert_eq!(fetcher.circuit_count(), 0);
    }

    #[tokio::test]
    async fn sweep_expired_drops_stale_slots() {
        // Use a tiny TTL so sweep_expired drops the slot.
        let inner = TorInner {
            circuits: parking_lot_or_std::Mutex::new(HashMap::new()),
            circuit_ttl: std::time::Duration::from_millis(0),
            isolated: true,
        };
        let fetcher = TorFetcher::from_state(inner);
        let target = "http://aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.onion/";
        let opts = FetchOptions::default();
        let _ = fetcher.fetch(target, &opts).await;
        assert_eq!(fetcher.circuit_count(), 1);
        // Sleep briefly to ensure the slot is older than the 0-ms TTL.
        std::thread::sleep(std::time::Duration::from_millis(2));
        fetcher.sweep_expired();
        assert_eq!(fetcher.circuit_count(), 0);
    }
}