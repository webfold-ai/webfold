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

/// TLS settings for `https://` shipping (and for a `kleis` or signer reached over `https://`).
/// Chain and name verification are always on; this only says whom to trust.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TlsConfig {
    /// PEM file with the CA certificate(s) that sign the server's certificate (a private CA).
    pub ca_bundle: Option<PathBuf>,
    /// Also trust the host's system roots (used alone when no `ca_bundle` is given).
    pub system_roots: bool,
    /// SHA-256 pins of the server certificate's public key: `sha256/<base64>` or 64 hex digits.
    pub spki_sha256_pins: Vec<String>,
    /// Verify the certificate for this name instead of the URL's host.
    pub server_name: Option<String>,
}

/// A signing key held as a secret in `kleis` (unsealed into the gateway's memory at start).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KleisKeyConfig {
    /// `http://` (loopback or mesh) or `https://` address of `kleis serve`.
    pub url: String,
    /// File with the tenant root token (`0600`), outside the audit directories.
    pub token_file: PathBuf,
    /// The secret's path, e.g. `computer-audit/anchor-key`.
    pub path: String,
    /// TLS settings when `url` is `https://`.
    #[serde(default)]
    pub tls: Option<TlsConfig>,
}

/// A signing key that stays in another process: `computer-audit-signer`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignerKeyConfig {
    /// Unix socket of the signer.
    pub socket: Option<PathBuf>,
    /// Or the signer's HTTP(S) endpoint.
    pub url: Option<String>,
    /// File with the shared secret (`0600`).
    pub secret_file: PathBuf,
    /// The public key the signer must present (`name+id+base64`); strongly recommended.
    pub expect_public_key: Option<String>,
    /// TLS settings when `url` is `https://`.
    #[serde(default)]
    pub tls: Option<TlsConfig>,
}

/// Off-box shipping of the audit (optional): a webhook-style receiver for events and an anchor
/// receiver, `http://` (loopback or mesh) or `https://` (see `tls`).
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
    /// TLS settings for `https://` URLs.
    pub tls: Option<TlsConfig>,
    /// Where the shipper remembers how far each Computer got (default: next to each log, so a
    /// restart resumes instead of re-sending). Absolute path of a directory.
    pub state_dir: Option<PathBuf>,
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
    /// The Ed25519 signing key (`0600`), outside both directories. Exactly one of `key_file`,
    /// `key_kleis` and `key_signer` is given.
    #[serde(default)]
    pub key_file: Option<PathBuf>,
    /// Or: the key lives in `kleis`.
    #[serde(default)]
    pub key_kleis: Option<KleisKeyConfig>,
    /// Or: the key lives in `computer-audit-signer`, in another process.
    #[serde(default)]
    pub key_signer: Option<SignerKeyConfig>,
    /// A trust list (JSON, see `computer-audit trust`): pinned keys with validity windows,
    /// revocations and rotation notes. Lets old anchors verify after a key rotation. When absent,
    /// the signing key alone is trusted.
    #[serde(default)]
    pub trust_list: Option<PathBuf>,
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

/// The stage-2 lifecycle (see `computer_session::stage2`). Absent: the gateway behaves as before,
/// with no journal and no placement checks.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stage2Section {
    /// Where the crash-safe journal lives (records and `events.jsonl`). Must be private to the
    /// gateway user.
    pub journal_dir: PathBuf,
    /// Segments this gateway serves; absent: any.
    #[serde(default)]
    pub segments: Option<Vec<String>>,
    /// Image classes this gateway serves; absent: any.
    #[serde(default)]
    pub image_classes: Option<Vec<String>>,
    /// A create must present a dial key (`x-dial-key`).
    #[serde(default)]
    pub require_dialkey: bool,
    /// sha256 (hex) fingerprints of the accepted dial keys; absent: any non-empty key. The keys
    /// themselves are never configured or stored here.
    #[serde(default)]
    pub dialkey_fingerprints: Option<Vec<String>>,
    /// Check every cold create against `MemAvailable`, memory pressure and journal-disk space.
    #[serde(default = "d_true")]
    pub admission: bool,
    /// Watch process exits through the kernel connector; falls back, stated, to the tick poll.
    #[serde(default = "d_true")]
    pub crashwatch: bool,
    /// The user whose `/etc/subuid` and `/etc/subgid` delegation sessions' id ranges come from
    /// (usually `root`); absent: no per-session range. **Bookkeeping only**: the range is recorded on
    /// the session and reclaimed, but the OCI backend still maps its own slot range and no backend
    /// applies this one, so running out of ranges does not refuse a create.
    #[serde(default)]
    pub subid_user: Option<String>,
    /// `Closed` journal records kept; absent: the library default.
    #[serde(default)]
    pub max_closed_records: Option<usize>,
}

/// The whole configuration.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct GatewayConfig {
    /// Durable, anchored audit (optional).
    pub audit: Option<AuditConfig>,
    /// Warm pool of ready desktops (optional).
    pub warm_pool: Option<WarmPoolConfig>,
    /// The stage-2 lifecycle: placement admission, crash-safe journal with startup adoption, validity
    /// gate with quarantine, lease reaper, bounded retention, exit watch, subuid ranges (optional).
    pub stage2: Option<Stage2Section>,
    /// Isolation tier: `process` (default), `container` or `microvm`.
    pub backend: crate::backends::BackendKind,
    /// The `container` backend's settings (required when `backend` is `container`).
    pub container: Option<crate::backends::ContainerSection>,
    /// The `microvm` backend's settings (required when `backend` is `microvm`).
    pub microvm: Option<crate::backends::MicrovmSection>,
    /// seccomp and cgroup policy of the process tier.
    pub hardening: crate::backends::HardeningSection,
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
    /// Optional header in which the proxy names the authenticated user who asks for a token
    /// (recorded as the minter in the audit trail; trusted exactly like the tenant header, i.e.
    /// only from `trusted_proxies`). Empty: only the tenant is recorded.
    pub actor_header: String,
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
    /// Settings every new Computer starts with, beneath what its creator asks for: the JSON form of
    /// `PATCH …/settings` plus the create-only `display.max_width`, `display.max_height` and
    /// `adjustable` (see `docs/desktop/computers/settings.md`). Checked when the configuration loads.
    pub computer_defaults: Option<serde_json::Value>,
    /// Headless exec (the WASM tier): off unless `[exec] enabled` is set.
    pub exec: Option<crate::exec::ExecSection>,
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
            actor_header: "x-ptyktos-actor".into(),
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
            computer_defaults: None,
            exec: None,
            audit: None,
            warm_pool: None,
            stage2: None,
            backend: crate::backends::BackendKind::default(),
            container: None,
            microvm: None,
            hardening: crate::backends::HardeningSection::default(),
        }
    }
}

impl AuditConfig {
    fn validate(&self) -> Result<(), String> {
        let bad = |m: &str| Err(format!("config: audit: {m}"));
        for (name, p) in [("dir", &self.dir), ("anchor_dir", &self.anchor_dir)] {
            if !p.is_absolute() {
                return bad(&format!("{name} must be an absolute path"));
            }
        }
        let sources = usize::from(self.key_file.is_some())
            + usize::from(self.key_kleis.is_some())
            + usize::from(self.key_signer.is_some());
        if sources != 1 {
            return bad("give exactly one of key_file, key_kleis and key_signer");
        }
        let mut abs: Vec<(&str, &PathBuf)> = Vec::new();
        if let Some(p) = &self.key_file {
            abs.push(("key_file", p));
        }
        if let Some(k) = &self.key_kleis {
            abs.push(("key_kleis.token_file", &k.token_file));
            if !k.url.starts_with("http://") && !k.url.starts_with("https://") {
                return bad("key_kleis.url must be http:// or https://");
            }
        }
        if let Some(k) = &self.key_signer {
            abs.push(("key_signer.secret_file", &k.secret_file));
            if let Some(s) = &k.socket {
                abs.push(("key_signer.socket", s));
            }
            if k.socket.is_some() == k.url.is_some() {
                return bad("key_signer needs exactly one of socket and url");
            }
            if k.url
                .as_deref()
                .is_some_and(|u| !u.starts_with("http://") && !u.starts_with("https://"))
            {
                return bad("key_signer.url must be http:// or https://");
            }
        }
        if let Some(p) = &self.trust_list {
            abs.push(("trust_list", p));
        }
        for (name, p) in abs {
            if !p.is_absolute() {
                return bad(&format!("{name} must be an absolute path"));
            }
            if p.starts_with(&self.dir) || p.starts_with(&self.anchor_dir) {
                return bad(&format!("{name} must not be inside dir or anchor_dir"));
            }
        }
        let nested = |a: &PathBuf, b: &PathBuf| a.starts_with(b) || b.starts_with(a);
        if nested(&self.dir, &self.anchor_dir) {
            return bad("anchor_dir must not be inside dir (or the reverse): an anchor next to the log protects nothing");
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
                if !u.starts_with("http://") && !u.starts_with("https://") {
                    return bad("ship URLs must be http:// or https://");
                }
            }
            if let Some(d) = &sh.state_dir {
                if !d.is_absolute() {
                    return bad("ship.state_dir must be an absolute path");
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
        if !self.actor_header.is_empty()
            && (self
                .actor_header
                .bytes()
                .any(|b| !(b.is_ascii_alphanumeric() || b == b'-'))
                || self.actor_header.eq_ignore_ascii_case(&self.tenant_header))
        {
            return bad("actor_header must be a plain header name different from tenant_header");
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
        if let Some(s) = &self.stage2 {
            if s.journal_dir.as_os_str().is_empty() {
                return bad("stage2.journal_dir must be set");
            }
            if !s.require_dialkey && s.dialkey_fingerprints.is_some() {
                return bad("stage2: dialkey_fingerprints is set but require_dialkey is false; a create with no key would be admitted and then quarantined. Set require_dialkey or drop the list");
            }
        }
        if let Some(w) = &self.warm_pool {
            if w.size == 0 || w.size > self.max_computers {
                return bad("warm_pool.size must be 1..=max_computers");
            }
            if w.max_idle_secs == 0 || w.max_idle_secs > 86_400 {
                return bad("warm_pool.max_idle_secs must be 1..=86400");
            }
        }
        crate::backends::validate(self)?;
        if let Some(d) = &self.computer_defaults {
            crate::settings::spec_settings(self, Some(d))
                .map_err(|e| format!("config: computer_defaults: {e}"))?;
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
            r#"{"actor_header": "bad header"}"#,
            r#"{"actor_header": "X-Ptyktos-Tenant"}"#,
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
            r#"{"audit": {"dir": "/a", "anchor_dir": "/b", "key_file": "/k", "ship": {"audit_url": "ftp://x"}}}"#,
            r#"{"audit": {"dir": "/a", "anchor_dir": "/b", "key_file": "/k", "key_kleis": {"url": "http://127.0.0.1:1", "token_file": "/t", "path": "p"}}}"#,
            r#"{"audit": {"dir": "/a", "anchor_dir": "/b", "key_signer": {"secret_file": "/s"}}}"#,
            r#"{"audit": {"dir": "/a", "anchor_dir": "/b", "key_signer": {"socket": "/x.sock", "url": "http://h", "secret_file": "/s"}}}"#,
            r#"{"audit": {"dir": "/a", "anchor_dir": "/b", "key_signer": {"socket": "/a/x.sock", "secret_file": "/s"}}}"#,
            r#"{"audit": {"dir": "/a", "anchor_dir": "/b", "key_file": "/k", "trust_list": "rel.json"}}"#,
            r#"{"audit": {"dir": "/a", "anchor_dir": "/b"}}"#,
        ] {
            assert!(GatewayConfig::from_json(bad).is_err(), "{bad}");
        }
    }
}
