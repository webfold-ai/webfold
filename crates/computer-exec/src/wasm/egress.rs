//! HTTP egress for the WASM tier: an allow-list of exact host names, the SSRF rules on every
//! resolved address, one pinned connection, no redirects, and size and time caps.
//!
//! The policy mirrors the container tier's (`computer-oci::egress`): the same reserved IPv4 space,
//! the same platform-internal suffixes, exact names only (no wildcards), at most 64 rules and 16
//! ports per rule. The mirror is deliberate: `computer-oci` is a privileged crate (netlink, nftables,
//! cgroups) and this tier must not depend on it at run time. A parity test in `tests/parity.rs`
//! compares the two tables, and fails if they drift.
//!
//! The sequence for one request is fixed:
//! 1. parse: `http://` or `https://` only, no userinfo, no control characters, no IP literal and no
//!    numeric host (so `2130706433`, `0x7f.1` and `127.1` never reach the resolver);
//! 2. allow-list: the exact host and port must be granted;
//! 3. resolve **once**: every returned address is checked, and one reserved or private address
//!    refuses the whole request (this is what defeats DNS rebinding, because the connection uses
//!    the checked address and never asks DNS again);
//! 4. connect to that address, with the name for TLS verification and the `Host` header;
//! 5. read one response, capped; redirects are returned to the guest, never followed.
//!
//! **Not done:** HTTP/1.1 `chunked` responses (refused with an error), HTTP/2, keep-alive, request
//! bodies, and proxies. TLS works with the host's certificate store, and is enforced-untested here
//! because the build host has no outbound network; the plaintext and policy paths are tested.

use std::collections::HashMap;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

/// Most allow-list rules in one policy.
pub const MAX_RULES: usize = 64;
/// Most ports in one rule.
pub const MAX_PORTS: usize = 16;
/// Longest URL the guest may pass.
pub const MAX_URL: usize = 2048;

/// IPv4 space no destination may use (identical to the container tier's table).
const RESERVED_V4: &[(Ipv4Addr, u8)] = &[
    (Ipv4Addr::new(0, 0, 0, 0), 8),
    (Ipv4Addr::new(10, 0, 0, 0), 8),
    (Ipv4Addr::new(100, 64, 0, 0), 10),
    (Ipv4Addr::new(127, 0, 0, 0), 8),
    (Ipv4Addr::new(169, 254, 0, 0), 16),
    (Ipv4Addr::new(172, 16, 0, 0), 12),
    (Ipv4Addr::new(192, 0, 0, 0), 24),
    (Ipv4Addr::new(192, 168, 0, 0), 16),
    (Ipv4Addr::new(198, 18, 0, 0), 15),
    (Ipv4Addr::new(224, 0, 0, 0), 4),
    (Ipv4Addr::new(240, 0, 0, 0), 4),
];

/// Name suffixes that resolve inside the platform or a local network (identical to the container
/// tier's list).
const INTERNAL_SUFFIXES: &[&str] = &[
    "localhost",
    "local",
    "internal",
    "localdomain",
    "lan",
    "home",
    "corp",
    "intranet",
    "tas.twn.network",
];

fn in_v4(net: Ipv4Addr, prefix: u8, a: Ipv4Addr) -> bool {
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - u32::from(prefix))
    };
    u32::from(a) & mask == u32::from(net) & mask
}

/// True for IPv4 space a guest must never reach.
pub fn is_forbidden_v4(a: Ipv4Addr) -> bool {
    RESERVED_V4.iter().any(|(n, p)| in_v4(*n, *p, a))
}

/// True for any address a guest must never reach. IPv6 is allowed only in global unicast space
/// (`2000::/3`), and then not in Teredo, 6to4 or the documentation prefix, whose addresses embed or
/// alias IPv4. IPv4-mapped addresses are judged by their IPv4 part.
pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => is_forbidden_v4(a),
        IpAddr::V6(a) => {
            if let Some(v4) = a.to_ipv4_mapped() {
                return is_forbidden_v4(v4);
            }
            let s = a.segments();
            let global = s[0] & 0xe000 == 0x2000;
            let aliasing = (s[0] == 0x2001 && (s[1] == 0 || s[1] == 0x0db8)) || s[0] == 0x2002;
            !global || aliasing || a == Ipv6Addr::UNSPECIFIED
        }
    }
}

/// One allowed destination: an exact host name and the ports on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostRule {
    host: String,
    ports: Vec<u16>,
}

impl HostRule {
    /// Validates and builds a rule. The host is lower-cased.
    pub fn new(host: &str, ports: &[u16]) -> Result<Self, String> {
        let h = host.to_ascii_lowercase();
        let ok_label = |l: &str| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        if h.len() > 253 || !h.contains('.') || h.split('.').any(|l| !ok_label(l)) {
            return Err("not an exact host name".into());
        }
        if h.parse::<IpAddr>().is_ok() {
            return Err("IP literals are not allowed; name a host".into());
        }
        if INTERNAL_SUFFIXES
            .iter()
            .any(|s| h == *s || h.ends_with(&format!(".{s}")))
        {
            return Err("names platform-internal or local-network space".into());
        }
        if ports.is_empty() || ports.len() > MAX_PORTS || ports.contains(&0) {
            return Err(format!("needs 1 to {MAX_PORTS} non-zero ports"));
        }
        Ok(Self {
            host: h,
            ports: ports.to_vec(),
        })
    }

    /// The host name.
    pub fn host(&self) -> &str {
        &self.host
    }
}

/// The allow-list. Empty means nothing is allowed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EgressPolicy {
    rules: Vec<HostRule>,
}

impl EgressPolicy {
    /// A policy over `rules` (at most [`MAX_RULES`]).
    pub fn new(rules: Vec<HostRule>) -> Result<Self, String> {
        if rules.len() > MAX_RULES {
            return Err(format!("more than {MAX_RULES} rules"));
        }
        Ok(Self { rules })
    }

    /// True when `host` on `port` is granted.
    pub fn allows(&self, host: &str, port: u16) -> bool {
        self.rules
            .iter()
            .any(|r| r.host == host && r.ports.contains(&port))
    }
}

/// Why a fetch was refused or failed. The numeric codes are what the guest sees.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    /// Refused by policy (parse, allow-list, reserved address, no redirects followed).
    Denied(&'static str),
    /// Name resolution failed or returned nothing.
    Dns(String),
    /// The upstream exchange failed or broke the caps.
    Upstream(String),
}

impl FetchError {
    /// The guest-visible code (negative).
    pub fn code(&self) -> i32 {
        match self {
            FetchError::Denied(_) => -1,
            FetchError::Dns(_) => -2,
            FetchError::Upstream(_) => -3,
        }
    }
}

/// One response.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    /// HTTP status (redirects included: never followed).
    pub status: u16,
    /// Body, at most `FetchLimits::max_body` bytes.
    pub body: Vec<u8>,
}

/// Time and size caps of one fetch.
#[derive(Clone, Copy, Debug)]
pub struct FetchLimits {
    /// Total time for connect, send and receive.
    pub timeout: Duration,
    /// Largest body returned.
    pub max_body: usize,
}

impl Default for FetchLimits {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(5),
            max_body: 1 << 20,
        }
    }
}

/// Resolves a host name. Called once per request.
pub trait Resolver: Send + Sync {
    /// Every IP address for `host`.
    fn resolve(&self, host: &str) -> io::Result<Vec<IpAddr>>;
}

/// The host's resolver.
pub struct SystemResolver;

impl Resolver for SystemResolver {
    fn resolve(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        Ok((host, 443).to_socket_addrs()?.map(|a| a.ip()).collect())
    }
}

/// A fixed table, for tests and for deployments that pin addresses.
pub struct StaticResolver(pub HashMap<String, Vec<IpAddr>>);

impl Resolver for StaticResolver {
    fn resolve(&self, host: &str) -> io::Result<Vec<IpAddr>> {
        self.0
            .get(host)
            .cloned()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such host"))
    }
}

/// Where and how to talk to one address.
#[derive(Clone, Debug)]
pub struct Target {
    /// The pinned address.
    pub addr: SocketAddr,
    /// The host name (TLS server name).
    pub host: String,
    /// Whether to wrap the connection in TLS.
    pub tls: bool,
}

/// Performs one request/response exchange with a pinned target.
pub trait Connector: Send + Sync {
    /// Sends `request` and returns the raw response (bounded by `limits`).
    fn exchange(
        &self,
        target: &Target,
        request: &[u8],
        limits: &FetchLimits,
    ) -> io::Result<Vec<u8>>;
}

/// The real connector: TCP, and TLS with the host's roots when asked.
pub struct TcpConnector;

fn tls_config() -> io::Result<Arc<rustls::ClientConfig>> {
    static CONFIG: OnceLock<Result<Arc<rustls::ClientConfig>, String>> = OnceLock::new();
    CONFIG
        .get_or_init(|| {
            let mut roots = rustls::RootCertStore::empty();
            for cert in rustls_native_certs::load_native_certs().certs {
                let _ = roots.add(cert);
            }
            if roots.is_empty() {
                return Err("no system root certificates".to_string());
            }
            let provider = Arc::new(rustls::crypto::ring::default_provider());
            rustls::ClientConfig::builder_with_provider(provider)
                .with_safe_default_protocol_versions()
                .map_err(|e| e.to_string())
                .map(|b| Arc::new(b.with_root_certificates(roots).with_no_client_auth()))
        })
        .clone()
        .map_err(io::Error::other)
}

fn read_capped(r: &mut impl Read, cap: usize, deadline: Instant) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "fetch deadline passed",
            ));
        }
        match r.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                out.extend_from_slice(&chunk[..n]);
                if out.len() > cap {
                    return Err(io::Error::other("response larger than the cap"));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            // A TLS peer that closes without close_notify reports UnexpectedEof: the body read so
            // far is the response, and the framing check in `parse_response` decides if it is whole.
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

impl Connector for TcpConnector {
    fn exchange(&self, t: &Target, request: &[u8], limits: &FetchLimits) -> io::Result<Vec<u8>> {
        let deadline = Instant::now() + limits.timeout;
        let cap = limits.max_body + (64 << 10);
        let sock = TcpStream::connect_timeout(&t.addr, limits.timeout)?;
        sock.set_read_timeout(Some(limits.timeout))?;
        sock.set_write_timeout(Some(limits.timeout))?;
        if t.tls {
            let name = rustls::pki_types::ServerName::try_from(t.host.clone())
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
            let conn = rustls::ClientConnection::new(tls_config()?, name)
                .map_err(|e| io::Error::other(e.to_string()))?;
            let mut tls = rustls::StreamOwned::new(conn, sock);
            tls.write_all(request)?;
            read_capped(&mut tls, cap, deadline)
        } else {
            let mut sock = sock;
            sock.write_all(request)?;
            read_capped(&mut sock, cap, deadline)
        }
    }
}

/// A parsed URL: only what the policy needs.
#[derive(Debug, PartialEq, Eq)]
pub struct ParsedUrl {
    /// `https://` when true.
    pub tls: bool,
    /// Lower-case host name.
    pub host: String,
    /// Port.
    pub port: u16,
    /// Path and query, starting with `/`.
    pub path: String,
}

/// Parses a URL the way the policy needs it. Rejects everything ambiguous.
pub fn parse_url(url: &str) -> Result<ParsedUrl, FetchError> {
    let denied = |m| FetchError::Denied(m);
    if url.len() > MAX_URL || url.bytes().any(|b| b <= 0x20 || b >= 0x7f) {
        return Err(denied("malformed URL"));
    }
    let (tls, rest) = if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else {
        return Err(denied("only http and https"));
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.contains('@') {
        return Err(denied("userinfo is not allowed"));
    }
    let default_port = if tls { 443 } else { 80 };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && !h.contains(':') => {
            (h, p.parse::<u16>().map_err(|_| denied("bad port"))?)
        }
        Some(_) => return Err(denied("IP literal hosts are not allowed")),
        None => (authority, default_port),
    };
    let host = host.to_ascii_lowercase();
    if host.is_empty() || port == 0 {
        return Err(denied("empty host or port"));
    }
    if host.parse::<IpAddr>().is_ok()
        || host.split('.').all(|l| {
            !l.is_empty()
                && l.bytes()
                    .all(|b| b.is_ascii_digit() || b == b'x' || b.is_ascii_hexdigit())
        })
    {
        return Err(denied("numeric hosts are not allowed"));
    }
    Ok(ParsedUrl {
        tls,
        host,
        port,
        path: path.to_string(),
    })
}

/// Parses an HTTP/1.x response (status and body) with `Connection: close` framing.
pub fn parse_response(raw: &[u8], max_body: usize) -> Result<Fetched, FetchError> {
    let up = |m: &str| FetchError::Upstream(m.to_string());
    let end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| up("incomplete response"))?;
    let head = std::str::from_utf8(&raw[..end]).map_err(|_| up("response head is not text"))?;
    let status_line = head.lines().next().ok_or_else(|| up("no status line"))?;
    let mut parts = status_line.split_whitespace();
    let version = parts.next().unwrap_or("");
    if !version.starts_with("HTTP/1.") {
        return Err(up("not HTTP/1.x"));
    }
    let status: u16 = parts
        .next()
        .and_then(|s| s.parse().ok())
        .filter(|s| (100..=599).contains(s))
        .ok_or_else(|| up("bad status"))?;
    let chunked = head.lines().skip(1).any(|h| {
        h.split_once(':').is_some_and(|(k, v)| {
            k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
        })
    });
    if chunked {
        return Err(up("chunked transfer encoding is not supported"));
    }
    let body = raw[end + 4..].to_vec();
    if body.len() > max_body {
        return Err(up("body larger than the cap"));
    }
    Ok(Fetched { status, body })
}

/// The egress service of one profile: policy, resolver, connector and caps.
pub struct Egress {
    policy: EgressPolicy,
    resolver: Arc<dyn Resolver>,
    connector: Arc<dyn Connector>,
    limits: FetchLimits,
}

impl Egress {
    /// A service over the given parts.
    pub fn new(
        policy: EgressPolicy,
        resolver: Arc<dyn Resolver>,
        connector: Arc<dyn Connector>,
        limits: FetchLimits,
    ) -> Self {
        Self {
            policy,
            resolver,
            connector,
            limits,
        }
    }

    /// Fetches `url` under the policy. Resolves once and connects to the checked address.
    pub fn fetch(&self, url: &str) -> Result<Fetched, FetchError> {
        let p = parse_url(url)?;
        if !self.policy.allows(&p.host, p.port) {
            return Err(FetchError::Denied("not on the allow-list"));
        }
        let ips = self
            .resolver
            .resolve(&p.host)
            .map_err(|e| FetchError::Dns(e.to_string()))?;
        if ips.is_empty() {
            return Err(FetchError::Dns("no addresses".into()));
        }
        if ips.iter().any(|ip| is_forbidden_ip(*ip)) {
            return Err(FetchError::Denied("resolves to reserved or private space"));
        }
        let target = Target {
            addr: SocketAddr::new(ips[0], p.port),
            host: p.host.clone(),
            tls: p.tls,
        };
        let default = if p.tls { 443 } else { 80 };
        let host_header = if p.port == default {
            p.host.clone()
        } else {
            format!("{}:{}", p.host, p.port)
        };
        let request = format!(
            "GET {} HTTP/1.1\r\nHost: {host_header}\r\nConnection: close\r\nUser-Agent: computer-exec::wasm\r\nAccept: */*\r\n\r\n",
            p.path
        );
        let raw = self
            .connector
            .exchange(&target, request.as_bytes(), &self.limits)
            .map_err(|e| FetchError::Upstream(e.to_string()))?;
        parse_response(&raw, self.limits.max_body)
    }
}
