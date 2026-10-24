//! Gateway configuration. Every limit has a safe default; the config file overrides by name.

use serde::Deserialize;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

/// A named workload the gateway may start. API callers pick one by name; they can never supply a
/// program path or arguments.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkloadPreset {
    /// Absolute path of the executable.
    pub program: PathBuf,
    /// Arguments.
    #[serde(default)]
    pub args: Vec<String>,
    /// Extra environment entries.
    #[serde(default)]
    pub env: HashMap<String, String>,
}

/// Rate-limit parameters (token bucket).
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Bucket {
    /// Sustained rate, events per second.
    pub per_second: f64,
    /// Burst size.
    pub burst: f64,
}

/// What to do at start when a Computer's audit record is suspected tampered with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TamperPolicy {
    /// Refuse to start. An operator investigates, then removes the `.quarantined` marker.
    #[default]
    Refuse,
    /// Start anyway; the suspect record stays quarantined (never extended) and is reported.
    Quarantine,
}

/// Off-box shipping of the audit (optional): a webhook-style receiver for events and an anchor
/// receiver, both plain `http://` (terminate TLS in a local sidecar or the mesh).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ShipConfig {
    /// Receiver of audit batches.
    pub audit_url: Option<String>,
    /// Receiver of signed anchors (in production: the platform's audit-chain service).
    pub anchor_url: Option<String>,
    /// File holding a bearer token for both receivers (`0600`).
    pub bearer_file: Option<PathBuf>,
    /// File holding the `whsec_...` webhook signing secret (`0600`).
    pub webhook_secret_file: Option<PathBuf>,
    /// Name the tenant in audit batches.
    pub include_tenant: bool,
}

/// Durable, anchored audit. Absent: the audit trail lives in memory only and a restart loses it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditConfig {
    /// Where the append-only logs live (one directory per Computer, `0700`).
    pub dir: PathBuf,
    /// Where the signed anchors live: must be in another trust domain than `dir` (another volume
    /// that a restore of `dir` does not rewind, another account, or a mount of remote storage).
    pub anchor_dir: PathBuf,
    /// The Ed25519 signing key (`0600`), outside both directories.
    pub key_file: PathBuf,
    /// Anchor after this many unanchored events.
    #[serde(default = "d_every")]
    pub anchor_every_events: u64,
    /// Anchor at least this often while there are unanchored events.
    #[serde(default = "d_interval")]
    pub anchor_interval_secs: u64,
    /// Anchor at once after every control transition and token revocation.
    #[serde(default = "d_true")]
    pub anchor_on_transition: bool,
    /// Close a Computer whose audit could not be persisted for this long.
    #[serde(default = "d_grace")]
    pub fail_grace_secs: u64,
    /// What to do about a suspected-tampered record at start.
    #[serde(default)]
    pub on_tamper: TamperPolicy,
    /// Off-box shipping.
    #[serde(default)]
    pub ship: Option<ShipConfig>,
}

fn d_every() -> u64 {
    64
}
fn d_interval() -> u64 {
    30
}
fn d_true() -> bool {
    true
}
fn d_grace() -> u64 {
    60
}

/// Warm pool: desktops created before anyone asks, handed to the next create request that uses the
/// default size. A pooled desktop has no tenant, no id, no token and no audit until it is claimed;
/// one idle longer than `max_idle_secs` is destroyed rather than handed out. Pooled desktops count
/// against `max_computers`. Absent: every create builds a desktop on the spot.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WarmPoolConfig {
    /// Desktops to keep ready.
    pub size: usize,
    /// Longest a desktop may wait unclaimed.
    #[serde(default = "d_pool_idle")]
    pub max_idle_secs: u64,
}

fn d_pool_idle() -> u64 {
    600
}

/// The whole configuration.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GatewayConfig {
    /// Durable, anchored audit (optional).
    pub audit: Option<AuditConfig>,
    /// Warm pool of ready desktops (optional).
    pub warm_pool: Option<WarmPoolConfig>,
    /// Where to listen.
    pub listen: SocketAddr,
    /// Directory for per-Computer session directories (created 0700).
    pub session_dir: PathBuf,
    /// Xvfb binary.
    pub xvfb: PathBuf,
    /// Peers whose `X-Forwarded-For` and tenant header are trusted: the platform proxy. A request
    /// from any other peer is refused, so the tenant header cannot be forged from the network.
    pub trusted_proxies: Vec<IpAddr>,
    /// Header the platform proxy sets to the authenticated tenant.
    pub tenant_header: String,
    /// Origins allowed to open a stream (exact match, e.g. `https://app.example.com`).
    pub allowed_origins: Vec<String>,
    /// Accept a WebSocket upgrade with no Origin header (non-browser clients).
    pub allow_missing_origin: bool,
    /// Largest accepted request body.
    pub max_body_bytes: usize,
    /// Largest WebSocket frame.
    pub max_ws_frame_bytes: usize,
    /// Largest WebSocket message.
    pub max_ws_message_bytes: usize,
    /// Streams open at once for one tenant.
    pub max_streams_per_tenant: usize,
    /// Streams open at once for one Computer.
    pub max_streams_per_computer: usize,
    /// Streams open at once, all tenants.
    pub max_streams_total: usize,
    /// TCP connections open at once.
    pub max_connections: usize,
    /// TCP connections open at once from one address.
    pub max_connections_per_ip: usize,
    /// Per-address limit on ordinary requests.
    pub rate_requests: Bucket,
    /// Per-address limit on WebSocket upgrade attempts.
    pub rate_upgrades: Bucket,
    /// Per-connection limit on input events (key/pointer); excess is dropped.
    pub rate_input: Bucket,
    /// Time allowed to receive a request's headers (slowloris).
    pub header_read_timeout_ms: u64,
    /// Time allowed to receive a request's body.
    pub body_read_timeout_ms: u64,
    /// A stream with no traffic from the client for this long is closed.
    pub stream_idle_timeout_ms: u64,
    /// How often an open stream re-checks its token and the Computer. Revocation and expiry take
    /// effect within this interval.
    pub reauth_interval_ms: u64,
    /// WebSocket ping interval.
    pub ping_interval_ms: u64,
    /// Longest lifetime a token may be minted for.
    pub max_token_ttl_secs: u64,
    /// Most Computers in total and per tenant.
    pub max_computers: usize,
    /// Most Computers per tenant.
    pub max_computers_per_tenant: usize,
    /// Landlock policy for workloads: `off`, `best_effort` or `required`.
    pub landlock: String,
    /// Workloads API callers may name.
    pub workloads: HashMap<String, WorkloadPreset>,
    /// Frames per second ceiling for each stream.
    pub max_fps: u32,
}

impl Default for Bucket {
    fn default() -> Self {
        Self {
            per_second: 20.0,
            burst: 40.0,
        }
    }
}

impl Default for GatewayConfig {
    fn default() -> Self {
        Self {
            listen: SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 8099),
            session_dir: PathBuf::from("/var/lib/computer-gateway/sessions"),
            xvfb: PathBuf::from("/usr/bin/Xvfb"),
            trusted_proxies: vec![
                IpAddr::V4(Ipv4Addr::LOCALHOST),
                IpAddr::V6(Ipv6Addr::LOCALHOST),
            ],
            tenant_header: "x-ptyktos-tenant".into(),
            allowed_origins: Vec::new(),
            allow_missing_origin: false,
            max_body_bytes: 16 * 1024,
            max_ws_frame_bytes: 64 * 1024,
            max_ws_message_bytes: 256 * 1024,
            max_streams_per_tenant: 8,
            max_streams_per_computer: 4,
            max_streams_total: 128,
            max_connections: 1024,
            max_connections_per_ip: 64,
            rate_requests: Bucket {
                per_second: 30.0,
                burst: 60.0,
            },
            rate_upgrades: Bucket {
                per_second: 2.0,
                burst: 10.0,
            },
            rate_input: Bucket {
                per_second: 600.0,
                burst: 300.0,
            },
            header_read_timeout_ms: 10_000,
            body_read_timeout_ms: 5_000,
            stream_idle_timeout_ms: 60_000,
            reauth_interval_ms: 1_000,
            ping_interval_ms: 15_000,
            max_token_ttl_secs: 3600,
            max_computers: 32,
            max_computers_per_tenant: 4,
            landlock: "best_effort".into(),
            workloads: HashMap::new(),
            max_fps: 30,
            audit: None,
            warm_pool: None,
        }
    }
}

impl AuditConfig {
    fn validate(&self) -> Result<(), String> {
        let bad = |m: &str| Err(format!("config: audit: {m}"));
        for (name, p) in [
            ("dir", &self.dir),
            ("anchor_dir", &self.anchor_dir),
            ("key_file", &self.key_file),
        ] {
            if !p.is_absolute() {
                return bad(&format!("{name} must be an absolute path"));
            }
        }
        let nested = |a: &PathBuf, b: &PathBuf| a.starts_with(b) || b.starts_with(a);
        if nested(&self.dir, &self.anchor_dir) {
            return bad("anchor_dir must not be inside dir (or the reverse): an anchor next to the log protects nothing");
        }
        if self.key_file.starts_with(&self.dir) || self.key_file.starts_with(&self.anchor_dir) {
            return bad("key_file must not be inside dir or anchor_dir");
        }
        if self.anchor_every_events == 0 || self.anchor_every_events > 100_000 {
            return bad("anchor_every_events must be 1..=100000");
        }
        if self.anchor_interval_secs == 0 || self.anchor_interval_secs > 3600 {
            return bad("anchor_interval_secs must be 1..=3600");
        }
        if self.fail_grace_secs == 0 || self.fail_grace_secs > 3600 {
            return bad("fail_grace_secs must be 1..=3600");
        }
        if let Some(sh) = &self.ship {
            for u in [&sh.audit_url, &sh.anchor_url].into_iter().flatten() {
                if !u.starts_with("http://") {
                    return bad("ship URLs must be http:// (terminate TLS in a sidecar)");
                }
            }
            for (name, f) in [
                ("bearer_file", &sh.bearer_file),
                ("webhook_secret_file", &sh.webhook_secret_file),
            ] {
                if f.as_ref().is_some_and(|p| !p.is_absolute()) {
                    return bad(&format!("{name} must be an absolute path"));
                }
            }
        }
        Ok(())
    }
}

impl GatewayConfig {
    /// Parses JSON, then checks it.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let cfg: GatewayConfig = serde_json::from_str(text).map_err(|e| format!("config: {e}"))?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Rejects values that would disable a protection.
    pub fn validate(&self) -> Result<(), String> {
        let bad = |m: &str| Err(format!("config: {m}"));
        if self.tenant_header.is_empty()
            || !self
                .tenant_header
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return bad("tenant_header must be a plain header name");
        }
        if self.max_body_bytes == 0 || self.max_body_bytes > 1 << 20 {
            return bad("max_body_bytes must be 1..=1 MiB");
        }
        if self.max_ws_frame_bytes < 1024 || self.max_ws_message_bytes < self.max_ws_frame_bytes {
            return bad("websocket limits are inconsistent");
        }
        if self.max_ws_message_bytes > 4 << 20 {
            return bad("max_ws_message_bytes must be at most 4 MiB");
        }
        for (name, b) in [
            ("rate_requests", self.rate_requests),
            ("rate_upgrades", self.rate_upgrades),
            ("rate_input", self.rate_input),
        ] {
            if !(b.per_second > 0.0
                && b.burst >= 1.0
                && b.per_second.is_finite()
                && b.burst.is_finite())
            {
                return bad(&format!(
                    "{name} must have a positive finite rate and burst"
                ));
            }
        }
        if self.reauth_interval_ms == 0 || self.reauth_interval_ms > 5_000 {
            return bad("reauth_interval_ms must be 1..=5000");
        }
        if self.header_read_timeout_ms == 0
            || self.body_read_timeout_ms == 0
            || self.stream_idle_timeout_ms == 0
        {
            return bad("timeouts must be positive");
        }
        if self.max_streams_per_computer == 0
            || self.max_streams_per_tenant == 0
            || self.max_streams_total == 0
        {
            return bad("stream limits must be positive");
        }
        if !matches!(self.landlock.as_str(), "off" | "best_effort" | "required") {
            return bad("landlock must be off, best_effort or required");
        }
        for o in &self.allowed_origins {
            if o == "*"
                || o.contains('*')
                || !(o.starts_with("https://") || o.starts_with("http://"))
            {
                return bad("allowed_origins must be exact http(s) origins, no wildcards");
            }
        }
        if self.trusted_proxies.is_empty() {
            return bad(
                "trusted_proxies must not be empty (the tenant header is only trusted from them)",
            );
        }
        for (name, w) in &self.workloads {
            if !w.program.is_absolute() {
                return bad(&format!("workload {name}: program must be absolute"));
            }
        }
        if let Some(a) = &self.audit {
            a.validate()?;
        }
        if let Some(w) = &self.warm_pool {
            if w.size == 0 || w.size > self.max_computers {
                return bad("warm_pool.size must be 1..=max_computers");
            }
            if w.max_idle_secs == 0 || w.max_idle_secs > 86_400 {
                return bad("warm_pool.max_idle_secs must be 1..=86400");
            }
        }
        Ok(())
    }

    /// Header read timeout.
    pub fn header_read_timeout(&self) -> Duration {
        Duration::from_millis(self.header_read_timeout_ms)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid_and_json_overrides_by_name() {
        GatewayConfig::default().validate().unwrap();
        let c = GatewayConfig::from_json(
            r#"{"max_body_bytes": 1024, "allowed_origins": ["https://a.example"]}"#,
        )
        .unwrap();
        assert_eq!(c.max_body_bytes, 1024);
        assert_eq!(c.max_streams_per_tenant, 8);
    }

    #[test]
    fn the_warm_pool_section_is_validated() {
        let ok = GatewayConfig::from_json(r#"{"warm_pool": {"size": 2}}"#).unwrap();
        assert_eq!(ok.warm_pool.unwrap().max_idle_secs, 600);
        for bad in [
            r#"{"warm_pool": {"size": 0}}"#,
            r#"{"warm_pool": {"size": 33}}"#,
            r#"{"warm_pool": {"size": 1, "max_idle_secs": 0}}"#,
            r#"{"warm_pool": {"size": 1, "max_idle_secs": 90000}}"#,
            r#"{"warm_pool": {"size": 1, "surprise": 1}}"#,
            r#"{"warm_pool": {}}"#,
        ] {
            assert!(GatewayConfig::from_json(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_valid_audit_section_parses_with_safe_defaults() {
        let c = GatewayConfig::from_json(
            r#"{"audit": {"dir": "/var/lib/cg/audit", "anchor_dir": "/mnt/anchors", "key_file": "/etc/cg/anchor.key"}}"#,
        )
        .unwrap();
        let a = c.audit.unwrap();
        assert_eq!(
            (
                a.anchor_every_events,
                a.anchor_interval_secs,
                a.fail_grace_secs
            ),
            (64, 30, 60)
        );
        assert!(a.anchor_on_transition);
        assert_eq!(a.on_tamper, TamperPolicy::Refuse);
        assert!(a.ship.is_none());
    }

    #[test]
    fn unknown_fields_and_unsafe_values_are_refused() {
        for bad in [
            r#"{"nonsense": 1}"#,
            r#"{"allowed_origins": ["*"]}"#,
            r#"{"allowed_origins": ["https://*.example.com"]}"#,
            r#"{"allowed_origins": ["ftp://x"]}"#,
            r#"{"max_body_bytes": 0}"#,
            r#"{"max_body_bytes": 99999999}"#,
            r#"{"reauth_interval_ms": 0}"#,
            r#"{"reauth_interval_ms": 60000}"#,
            r#"{"trusted_proxies": []}"#,
            r#"{"tenant_header": "bad header"}"#,
            r#"{"landlock": "maybe"}"#,
            r#"{"rate_input": {"per_second": 0.0, "burst": 5.0}}"#,
            r#"{"max_ws_frame_bytes": 10}"#,
            r#"{"workloads": {"w": {"program": "relative/path"}}}"#,
            r#"{"audit": {"dir": "/a", "anchor_dir": "/a/anchors", "key_file": "/k"}}"#,
            r#"{"audit": {"dir": "/a/x", "anchor_dir": "/a", "key_file": "/k"}}"#,
            r#"{"audit": {"dir": "/a", "anchor_dir": "/b", "key_file": "/a/key"}}"#,
            r#"{"audit": {"dir": "a", "anchor_dir": "/b", "key_file": "/k"}}"#,
            r#"{"audit": {"dir": "/a", "anchor_dir": "/b", "key_file": "/k", "anchor_every_events": 0}}"#,
            r#"{"audit": {"dir": "/a", "anchor_dir": "/b", "key_file": "/k", "fail_grace_secs": 0}}"#,
            r#"{"audit": {"dir": "/a", "anchor_dir": "/b", "key_file": "/k", "surprise": 1}}"#,
            r#"{"audit": {"dir": "/a", "anchor_dir": "/b", "key_file": "/k", "ship": {"audit_url": "https://x"}}}"#,
            r#"{"audit": {"dir": "/a", "anchor_dir": "/b"}}"#,
        ] {
            assert!(GatewayConfig::from_json(bad).is_err(), "{bad}");
        }
    }
}
