//! A signer in another process: the key never enters the gateway.
//!
//! ```text
//!   gateway (uid A)                              computer-audit-signer (uid B)
//!   RemoteKeyProvider ──▶ RemoteSigner ───────▶  SignerCore ──▶ KeyProvider (file / kleis)
//!                          unix socket / HTTP     │
//!                          HMAC-signed requests   ├─ checks what is being signed (an anchor, nothing else)
//!                          HMAC-signed replies    ├─ checks the anchor continues what it signed before
//!                                                 └─ checks the anchor's time against its own clock
//! ```
//!
//! # Wire (v1)
//!
//! One JSON object per request and per reply (a line on the unix socket, the body of a `POST` over
//! HTTP). Every request carries `id` (random nonce), `ts_ms`, a `client` label and a `mac`:
//! `HMAC-SHA256(secret, "computer-audit-signer.v1\n" op "\n" id "\n" ts_ms "\n" client "\n"
//! hex(sha256(message)))`. Every reply carries a `mac` over its own fields and the request `id`, so
//! the gateway knows the answer came from a holder of the secret (not from a process that squatted
//! the socket path) and is the answer to *this* request. The signer rejects a timestamp more than
//! `window` away from its clock and a nonce it has already seen.
//!
//! # What the signer refuses to sign
//!
//! It is not a general-purpose oracle. It signs a message only if the message is a **canonical
//! anchor note body** (`ptyktos.computer-audit.v1/<id> ...`), and only if that anchor:
//!
//! * continues the last anchor it signed for the same Computer (`seq + 1`, `prev` equal to the
//!   previous anchor's digest, size, epoch and time not going backwards), or starts a series
//!   (`seq 0`, no `prev`), or is **byte-identical** to the last one (a retry: Ed25519 is
//!   deterministic, so the answer is the same signature);
//! * carries a wall-clock time within `max_skew` of the signer's own clock. The signer, not the
//!   gateway, is the time authority for the key windows and revocation times in
//!   [`crate::TrustSet`]: a gateway that is compromised cannot obtain a signature with a
//!   back-dated time;
//! * is not preceded by a sealing (`final`) anchor.
//!
//! A *different* anchor for a sequence number it already signed is refused (`equivocation`). That
//! is a feature, with one operational price: if the signer signed anchor `n` and the gateway died
//! before publishing it, recovery's replacement for `n` is refused until an operator clears that
//! Computer's state (`computer-audit-signer reset-state`). The signer cannot know the first was
//! never published, and weakening the rule would let a compromised gateway have two histories
//! signed. `allow_reissue_latest` turns the rule off for deployments that prefer availability.

use crate::anchor::{Anchor, AnchorTrigger, MAX_NOTE};
use crate::appendfile::AppendFile;
use crate::error::AuditError;
use crate::keys::{KeyProvider, SignedMessage, VerifierKey};
use crate::util::{b64_decode, b64_encode, hex, SystemWallClock, WallClock};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// Protocol label, bound into every MAC.
pub const PROTOCOL: &str = "computer-audit-signer.v1";
const MAX_REQUEST: usize = 16 * 1024;

fn mac_err() -> AuditError {
    AuditError::Key("unusable signer secret".into())
}

fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// A request to the signer.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignerRequest {
    /// Protocol version (1).
    pub v: u32,
    /// `public` or `sign`.
    pub op: String,
    /// Random nonce, 16..=64 hex characters.
    pub id: String,
    /// Client wall clock, ms since the Unix epoch.
    pub ts_ms: u64,
    /// A label for logs.
    pub client: String,
    /// The message (base64), for `sign`.
    #[serde(default)]
    pub message: Option<String>,
    /// The request MAC (hex).
    pub mac: String,
}

/// A reply from the signer.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignerReply {
    /// Protocol version (1).
    pub v: u32,
    /// The request's `id`.
    pub id: String,
    /// Whether the request succeeded.
    pub ok: bool,
    /// A stable error code when not.
    #[serde(default)]
    pub error: Option<String>,
    /// The key name.
    #[serde(default)]
    pub name: Option<String>,
    /// The public key (base64).
    #[serde(default)]
    pub public: Option<String>,
    /// The signature (base64), for `sign`.
    #[serde(default)]
    pub signature: Option<String>,
    /// The reply MAC (hex).
    pub mac: String,
}

fn request_mac(
    secret: &[u8],
    op: &str,
    id: &str,
    ts_ms: u64,
    client: &str,
    msg: &[u8],
) -> Result<Vec<u8>, AuditError> {
    let mut m = Hmac::<Sha256>::new_from_slice(secret).map_err(|_| mac_err())?;
    m.update(
        format!(
            "{PROTOCOL}\n{op}\n{id}\n{ts_ms}\n{client}\n{}",
            sha256_hex(msg)
        )
        .as_bytes(),
    );
    Ok(m.finalize().into_bytes().to_vec())
}

fn reply_mac(
    secret: &[u8],
    id: &str,
    ok: bool,
    error: &str,
    name: &str,
    public: &str,
    signature: &str,
) -> Result<Vec<u8>, AuditError> {
    let mut m = Hmac::<Sha256>::new_from_slice(secret).map_err(|_| mac_err())?;
    m.update(
        format!("{PROTOCOL}.reply\n{id}\n{ok}\n{error}\n{name}\n{public}\n{signature}").as_bytes(),
    );
    Ok(m.finalize().into_bytes().to_vec())
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len() / 2)
        .map(|i| u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok())
        .collect()
}

/// Reads a shared secret: a `0600` file with at least 32 bytes of printable text.
pub fn read_signer_secret(path: &Path) -> Result<Zeroizing<Vec<u8>>, AuditError> {
    crate::fsutil::require_private_file(path)?;
    let text = Zeroizing::new(std::fs::read_to_string(path).map_err(|e| AuditError::io(path, e))?);
    let t = text.trim_end_matches(['\n', '\r']);
    if t.len() < 32 || t.bytes().any(|b| !(0x21..=0x7e).contains(&b)) {
        return Err(AuditError::Key(
            "the signer secret must be at least 32 printable characters (openssl rand -hex 32)"
                .into(),
        ));
    }
    Ok(Zeroizing::new(t.as_bytes().to_vec()))
}

// ---- client side -----------------------------------------------------------------------------

/// A signer reached somehow. Every implementation authenticates both directions.
pub trait RemoteSigner: Send + Sync {
    /// One line for logs: where the signer is. Never a secret.
    fn describe(&self) -> String;
    /// The signer's key name and public key.
    fn identity(&self) -> Result<(String, [u8; 32]), AuditError>;
    /// Signs `message` and says with which key.
    fn sign(&self, message: &[u8]) -> Result<SignedMessage, AuditError>;
}

fn nonce() -> Result<String, AuditError> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|_| AuditError::Key("no OS randomness".into()))?;
    Ok(hex(&b))
}

fn build_request(
    secret: &[u8],
    client: &str,
    op: &str,
    message: Option<&[u8]>,
    now_ms: u64,
) -> Result<(SignerRequest, String), AuditError> {
    let id = nonce()?;
    let mac = hex(&request_mac(
        secret,
        op,
        &id,
        now_ms,
        client,
        message.unwrap_or(b""),
    )?);
    Ok((
        SignerRequest {
            v: 1,
            op: op.to_string(),
            id: id.clone(),
            ts_ms: now_ms,
            client: client.to_string(),
            message: message.map(b64_encode),
            mac,
        },
        id,
    ))
}

fn interpret_reply(
    secret: &[u8],
    expect_id: &str,
    raw: &[u8],
    op: &str,
) -> Result<SignedMessage, AuditError> {
    let bad = |m: &str| AuditError::Http {
        why: format!("signer: {m}"),
        retryable: true,
    };
    let r: SignerReply = serde_json::from_slice(raw).map_err(|_| bad("unreadable reply"))?;
    let want = reply_mac(
        secret,
        &r.id,
        r.ok,
        r.error.as_deref().unwrap_or(""),
        r.name.as_deref().unwrap_or(""),
        r.public.as_deref().unwrap_or(""),
        r.signature.as_deref().unwrap_or(""),
    )?;
    let got = from_hex(&r.mac).ok_or_else(|| bad("reply MAC is not hex"))?;
    let mut m = Hmac::<Sha256>::new_from_slice(secret).map_err(|_| mac_err())?;
    m.update(
        format!(
            "{PROTOCOL}.reply\n{}\n{}\n{}\n{}\n{}\n{}",
            r.id,
            r.ok,
            r.error.as_deref().unwrap_or(""),
            r.name.as_deref().unwrap_or(""),
            r.public.as_deref().unwrap_or(""),
            r.signature.as_deref().unwrap_or("")
        )
        .as_bytes(),
    );
    if got.len() != want.len() || m.verify_slice(&got).is_err() {
        return Err(bad(
            "the reply is not authentic (wrong secret, or not the signer)",
        ));
    }
    if r.id != expect_id {
        return Err(bad("the reply answers another request"));
    }
    if !r.ok {
        let code = r.error.unwrap_or_else(|| "refused".into());
        // Refusals are decisions, not outages: retrying the same request will not change them.
        return Err(AuditError::Key(format!("the signer refused: {code}")));
    }
    let name = r.name.ok_or_else(|| bad("reply has no key name"))?;
    let public: [u8; 32] = r
        .public
        .as_deref()
        .and_then(b64_decode)
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| bad("reply has no public key"))?;
    let signature: [u8; 64] = if op == "sign" {
        r.signature
            .as_deref()
            .and_then(b64_decode)
            .and_then(|v| v.try_into().ok())
            .ok_or_else(|| bad("reply has no signature"))?
    } else {
        [0u8; 64]
    };
    Ok(SignedMessage {
        name,
        public,
        signature,
    })
}

/// Reaches a signer over a unix socket (one request per connection).
pub struct UnixSigner {
    path: PathBuf,
    secret: Zeroizing<Vec<u8>>,
    client: String,
    timeout: Duration,
    wall: Arc<dyn WallClock>,
}

impl UnixSigner {
    /// A client for the socket at `path`, authenticating with `secret`.
    pub fn new(path: impl Into<PathBuf>, secret: Zeroizing<Vec<u8>>, client: &str) -> Self {
        Self {
            path: path.into(),
            secret,
            client: client.chars().take(32).collect(),
            timeout: Duration::from_millis(1500),
            wall: Arc::new(SystemWallClock),
        }
    }

    /// Per-request timeout (connect is instant on a unix socket; this bounds the read).
    pub fn with_timeout(mut self, t: Duration) -> Self {
        self.timeout = t;
        self
    }

    /// Replaces the clock (tests).
    pub fn with_clock(mut self, wall: Arc<dyn WallClock>) -> Self {
        self.wall = wall;
        self
    }

    fn call(&self, op: &str, message: Option<&[u8]>) -> Result<SignedMessage, AuditError> {
        let (req, id) = build_request(&self.secret, &self.client, op, message, self.wall.now_ms())?;
        let net = |why: String| AuditError::Http {
            why: format!("signer {}: {why}", self.path.display()),
            retryable: true,
        };
        let mut s = UnixStream::connect(&self.path).map_err(|e| net(format!("connecting: {e}")))?;
        s.set_read_timeout(Some(self.timeout))
            .and_then(|()| s.set_write_timeout(Some(self.timeout)))
            .map_err(|e| net(e.to_string()))?;
        let mut line = serde_json::to_vec(&req).map_err(|_| AuditError::TooLarge)?;
        line.push(b'\n');
        s.write_all(&line)
            .and_then(|()| s.flush())
            .map_err(|e| net(format!("sending: {e}")))?;
        let mut reader = BufReader::new(s.take(MAX_REQUEST as u64));
        let mut reply = Vec::new();
        let deadline = Instant::now() + self.timeout;
        loop {
            match reader.read_until(b'\n', &mut reply) {
                Ok(0) => return Err(net("connection closed without a reply".into())),
                Ok(_) if reply.ends_with(b"\n") => break,
                Ok(_) => {}
                Err(e) => return Err(net(format!("reading: {e}"))),
            }
            if Instant::now() > deadline {
                return Err(net("timed out".into()));
            }
        }
        interpret_reply(&self.secret, &id, &reply, op)
    }
}

impl RemoteSigner for UnixSigner {
    fn describe(&self) -> String {
        format!("unix:{}", self.path.display())
    }

    fn identity(&self) -> Result<(String, [u8; 32]), AuditError> {
        self.call("public", None).map(|m| (m.name, m.public))
    }

    fn sign(&self, message: &[u8]) -> Result<SignedMessage, AuditError> {
        self.call("sign", Some(message))
    }
}

/// Reaches a signer over HTTP(S) through any [`crate::HttpTransport`].
pub struct HttpSigner {
    url: String,
    secret: Zeroizing<Vec<u8>>,
    client: String,
    transport: Box<dyn crate::HttpTransport>,
    wall: Arc<dyn WallClock>,
}

impl HttpSigner {
    /// A client for the signer's HTTP endpoint (`POST <url>`).
    pub fn new(
        url: &str,
        secret: Zeroizing<Vec<u8>>,
        client: &str,
        transport: Box<dyn crate::HttpTransport>,
    ) -> Result<Self, AuditError> {
        crate::http::parse_url(url)?;
        Ok(Self {
            url: url.to_string(),
            secret,
            client: client.chars().take(32).collect(),
            transport,
            wall: Arc::new(SystemWallClock),
        })
    }

    /// Replaces the clock (tests).
    pub fn with_clock(mut self, wall: Arc<dyn WallClock>) -> Self {
        self.wall = wall;
        self
    }

    fn call(&self, op: &str, message: Option<&[u8]>) -> Result<SignedMessage, AuditError> {
        let (req, id) = build_request(&self.secret, &self.client, op, message, self.wall.now_ms())?;
        let body = serde_json::to_vec(&req).map_err(|_| AuditError::TooLarge)?;
        let headers = vec![("Content-Type".to_string(), "application/json".to_string())];
        let r = self.transport.send(&crate::HttpRequest {
            method: "POST",
            url: &self.url,
            headers: &headers,
            body: &body,
        })?;
        if !(200..=299).contains(&r.status) && r.body.is_empty() {
            return Err(AuditError::Http {
                why: format!("signer answered HTTP {}", r.status),
                retryable: r.status >= 500,
            });
        }
        interpret_reply(&self.secret, &id, &r.body, op)
    }
}

impl RemoteSigner for HttpSigner {
    fn describe(&self) -> String {
        self.url.clone()
    }

    fn identity(&self) -> Result<(String, [u8; 32]), AuditError> {
        self.call("public", None).map(|m| (m.name, m.public))
    }

    fn sign(&self, message: &[u8]) -> Result<SignedMessage, AuditError> {
        self.call("sign", Some(message))
    }
}

/// How a [`RemoteKeyProvider`] backs off after a failure.
#[derive(Clone, Copy, Debug)]
pub struct Breaker {
    /// First pause after a failure.
    pub initial: Duration,
    /// Longest pause.
    pub max: Duration,
}

impl Default for Breaker {
    fn default() -> Self {
        Self {
            initial: Duration::from_millis(250),
            max: Duration::from_secs(8),
        }
    }
}

struct BreakerState {
    open_until: Option<Instant>,
    next_pause: Duration,
}

/// A [`KeyProvider`] whose key is in another process.
///
/// Signing happens under the Computer's lock, so a dead or hung signer must not make every flush
/// wait out a timeout: after a failure the provider fails immediately for a pause that doubles up
/// to a cap (the *breaker*), then tries once. While it fails the pipeline reports `Degraded`, and
/// after `fail_grace` the Computer closes: **no signer, no Computer** (fail closed). The signer's
/// public key is pinned when the provider is built; a signer that later answers with another key is
/// refused (use [`RemoteKeyProvider::refresh_identity`] after a deliberate rotation).
pub struct RemoteKeyProvider {
    signer: Arc<dyn RemoteSigner>,
    identity: Mutex<(String, [u8; 32])>,
    breaker_cfg: Breaker,
    breaker: Mutex<BreakerState>,
}

impl std::fmt::Debug for RemoteKeyProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteKeyProvider")
            .field("signer", &self.signer.describe())
            .finish_non_exhaustive()
    }
}

impl RemoteKeyProvider {
    /// Connects, learns the signer's identity and pins it. If `expected_public` is given the
    /// signer must present exactly that key.
    pub fn connect(
        signer: Arc<dyn RemoteSigner>,
        expected_public: Option<[u8; 32]>,
    ) -> Result<Self, AuditError> {
        let (name, public) = signer.identity()?;
        VerifierKey::new(&name, public)?;
        if expected_public.is_some_and(|e| e != public) {
            return Err(AuditError::Key(
                "the signer's public key is not the one that was configured".into(),
            ));
        }
        Ok(Self {
            signer,
            identity: Mutex::new((name, public)),
            breaker_cfg: Breaker::default(),
            breaker: Mutex::new(BreakerState {
                open_until: None,
                next_pause: Breaker::default().initial,
            }),
        })
    }

    /// Replaces the breaker timings.
    pub fn with_breaker(mut self, b: Breaker) -> Self {
        self.breaker_cfg = b;
        if let Ok(mut s) = self.breaker.lock() {
            s.next_pause = b.initial;
        }
        self
    }

    fn id(&self) -> (String, [u8; 32]) {
        self.identity
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|p| p.into_inner().clone())
    }

    /// Asks the signer who it is now and pins that (after a deliberate key change on its side).
    pub fn refresh_identity(&self) -> Result<VerifierKey, AuditError> {
        let (name, public) = self.signer.identity()?;
        let v = VerifierKey::new(&name, public)?;
        *self.identity.lock().unwrap_or_else(|p| p.into_inner()) = (name, public);
        Ok(v)
    }

    /// Where the signer is, for logs.
    pub fn describe(&self) -> String {
        self.signer.describe()
    }
}

impl KeyProvider for RemoteKeyProvider {
    fn name(&self) -> String {
        self.id().0
    }

    fn public_key(&self) -> [u8; 32] {
        self.id().1
    }

    fn sign(&self, message: &[u8]) -> Result<[u8; 64], AuditError> {
        self.sign_identified(message).map(|s| s.signature)
    }

    fn sign_identified(&self, message: &[u8]) -> Result<SignedMessage, AuditError> {
        {
            let b = self.breaker.lock().unwrap_or_else(|p| p.into_inner());
            if b.open_until.is_some_and(|t| Instant::now() < t) {
                return Err(AuditError::Http {
                    why: format!("signer {} is down (backing off)", self.signer.describe()),
                    retryable: true,
                });
            }
        }
        let result = self.signer.sign(message).and_then(|s| {
            let (name, public) = self.id();
            if s.name != name || s.public != public {
                return Err(AuditError::Key(
                    "the signer answered with a different key than the one pinned".into(),
                ));
            }
            Ok(s)
        });
        let mut b = self.breaker.lock().unwrap_or_else(|p| p.into_inner());
        match &result {
            Ok(_) => {
                b.open_until = None;
                b.next_pause = self.breaker_cfg.initial;
            }
            // A decision of the signer (a refusal) is not an outage; do not back off on it.
            Err(AuditError::Key(_)) => {}
            Err(_) => {
                b.open_until = Some(Instant::now() + b.next_pause);
                b.next_pause = (b.next_pause * 2).min(self.breaker_cfg.max);
            }
        }
        result
    }
}

// ---- server side ------------------------------------------------------------------------------

/// What the signer remembers about the last anchor it signed for a Computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedState {
    /// The Computer.
    pub computer: String,
    /// Sequence number of its newest signed anchor.
    pub seq: u64,
    /// Events that anchor covers.
    pub size: u64,
    /// Fencing epoch at the head.
    pub epoch: u64,
    /// Its wall-clock time.
    pub time_ms: u64,
    /// Hex digest of its text (what the next anchor's `prev` carries).
    pub digest: String,
    /// Whether it sealed the record.
    pub sealed: bool,
}

/// The signer's persisted memory: one line per signed anchor, `fsync`ed before the signature is
/// returned.
pub struct SignerState {
    file: AppendFile,
    last: HashMap<String, SignedState>,
}

impl SignerState {
    /// Opens (creating) `dir/signer-state.log`; refuses a damaged one.
    pub fn open(dir: &Path) -> Result<Self, AuditError> {
        let path = dir.join("signer-state.log");
        let (file, bytes, _) = AppendFile::open(&path)?;
        let lines = crate::appendfile::split_lines(&bytes);
        if let Some((offset, len)) = lines.torn {
            return Err(AuditError::TornTail { path, offset, len });
        }
        let mut last: HashMap<String, SignedState> = HashMap::new();
        for (offset, line) in &lines.complete {
            let corrupt = |why: String| AuditError::Corrupt {
                path: path.clone(),
                offset: *offset,
                why,
            };
            let s: SignedState =
                serde_json::from_slice(line).map_err(|e| corrupt(e.to_string()))?;
            if last.get(&s.computer).is_some_and(|p| s.seq < p.seq) {
                return Err(corrupt("sequence numbers go backwards".into()));
            }
            last.insert(s.computer.clone(), s);
        }
        Ok(Self { file, last })
    }

    /// The newest state for a Computer.
    pub fn get(&self, computer: &str) -> Option<&SignedState> {
        self.last.get(computer)
    }

    /// Number of Computers tracked.
    pub fn len(&self) -> usize {
        self.last.len()
    }

    /// Whether nothing is tracked.
    pub fn is_empty(&self) -> bool {
        self.last.is_empty()
    }

    fn record(&mut self, s: SignedState) -> Result<(), AuditError> {
        let mut line = serde_json::to_vec(&s).map_err(|_| AuditError::TooLarge)?;
        line.push(b'\n');
        self.file.append(&line)?;
        self.last.insert(s.computer.clone(), s);
        Ok(())
    }
}

/// Forgets one Computer's state (offline; the daemon must not be running). Returns whether
/// anything was removed. Rewrites the file atomically without that Computer's lines.
pub fn reset_state(dir: &Path, computer: &str) -> Result<bool, AuditError> {
    let path = dir.join("signer-state.log");
    // Take the writer's lock so a running daemon is refused.
    let (file, bytes, _) = AppendFile::open(&path)?;
    let text = String::from_utf8_lossy(&bytes).to_string();
    let keep: Vec<&str> = text
        .lines()
        .filter(|l| {
            serde_json::from_str::<SignedState>(l)
                .map(|s| s.computer != computer)
                .unwrap_or(true)
        })
        .collect();
    let removed = keep.len() != text.lines().count();
    if removed {
        let tmp = dir.join("signer-state.log.new");
        let mut body = keep.join("\n");
        if !body.is_empty() {
            body.push('\n');
        }
        std::fs::write(&tmp, body).map_err(|e| AuditError::io(&tmp, e))?;
        std::fs::File::open(&tmp)
            .and_then(|f| f.sync_all())
            .map_err(|e| AuditError::io(&tmp, e))?;
        std::fs::rename(&tmp, &path).map_err(|e| AuditError::io(&path, e))?;
        crate::fsutil::sync_dir(dir).map_err(|e| AuditError::io(dir, e))?;
    }
    drop(file);
    Ok(removed)
}

/// Settings of a [`SignerCore`].
#[derive(Clone, Debug)]
pub struct SignerPolicy {
    /// How far a request's timestamp may be from the signer's clock.
    pub request_window: Duration,
    /// How far an anchor's own time may be from the signer's clock (`0`: not checked).
    pub max_skew: Duration,
    /// Most Computers tracked.
    pub max_computers: usize,
    /// Allow a different anchor for the sequence number last signed (see the module docs).
    pub allow_reissue_latest: bool,
}

impl Default for SignerPolicy {
    fn default() -> Self {
        Self {
            request_window: Duration::from_secs(30),
            max_skew: Duration::from_secs(120),
            max_computers: 100_000,
            allow_reissue_latest: false,
        }
    }
}

/// Counters of what the signer did.
#[derive(Debug, Default)]
pub struct SignerStats {
    /// Signatures returned.
    pub signed: std::sync::atomic::AtomicU64,
    /// Requests refused.
    pub refused: std::sync::atomic::AtomicU64,
}

struct Seen {
    set: HashSet<String>,
    order: VecDeque<(String, u64)>,
}

/// The signer's logic, independent of how requests arrive.
pub struct SignerCore {
    key: Arc<dyn KeyProvider>,
    secret: Zeroizing<Vec<u8>>,
    state: Mutex<SignerState>,
    seen: Mutex<Seen>,
    policy: SignerPolicy,
    wall: Arc<dyn WallClock>,
    stats: SignerStats,
}

impl SignerCore {
    /// A signer with `key`, the shared `secret` and its persisted `state`.
    pub fn new(
        key: Arc<dyn KeyProvider>,
        secret: Zeroizing<Vec<u8>>,
        state: SignerState,
        policy: SignerPolicy,
    ) -> Self {
        Self {
            key,
            secret,
            state: Mutex::new(state),
            seen: Mutex::new(Seen {
                set: HashSet::new(),
                order: VecDeque::new(),
            }),
            policy,
            wall: Arc::new(SystemWallClock),
            stats: SignerStats::default(),
        }
    }

    /// Replaces the clock (tests).
    pub fn with_clock(mut self, wall: Arc<dyn WallClock>) -> Self {
        self.wall = wall;
        self
    }

    /// Counters.
    pub fn stats(&self) -> &SignerStats {
        &self.stats
    }

    /// The public key this signer signs with.
    pub fn verifier(&self) -> Result<VerifierKey, AuditError> {
        self.key.verifier()
    }

    fn reply(
        &self,
        id: &str,
        outcome: Result<Option<SignedMessage>, &'static str>,
        with_sig: bool,
    ) -> Vec<u8> {
        let (ok, error, name, public, signature) = match outcome {
            Ok(Some(s)) => (
                true,
                String::new(),
                s.name,
                b64_encode(&s.public),
                if with_sig {
                    b64_encode(&s.signature)
                } else {
                    String::new()
                },
            ),
            Ok(None) => (
                false,
                "internal".into(),
                String::new(),
                String::new(),
                String::new(),
            ),
            Err(code) => (
                false,
                code.to_string(),
                String::new(),
                String::new(),
                String::new(),
            ),
        };
        let mac = reply_mac(&self.secret, id, ok, &error, &name, &public, &signature)
            .map(|m| hex(&m))
            .unwrap_or_default();
        let r = SignerReply {
            v: 1,
            id: id.to_string(),
            ok,
            error: (!error.is_empty()).then_some(error),
            name: (!name.is_empty()).then_some(name),
            public: (!public.is_empty()).then_some(public),
            signature: (!signature.is_empty()).then_some(signature),
            mac,
        };
        serde_json::to_vec(&r).unwrap_or_default()
    }

    /// Handles one request (JSON) and returns the reply (JSON). Always returns a reply: a refusal
    /// is a reply with a stable error code and no detail.
    pub fn handle(&self, raw: &[u8]) -> Vec<u8> {
        let refuse = |id: &str, code: &'static str| {
            self.stats
                .refused
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            self.reply(id, Err(code), false)
        };
        if raw.len() > MAX_REQUEST {
            return refuse("", "too_large");
        }
        let Ok(req) = serde_json::from_slice::<SignerRequest>(raw) else {
            return refuse("", "bad_request");
        };
        let id = req.id.clone();
        if req.v != 1
            || !(16..=64).contains(&req.id.len())
            || !req.id.bytes().all(|b| b.is_ascii_hexdigit())
            || req.client.len() > 32
            || req.client.bytes().any(|b| !(0x21..=0x7e).contains(&b))
        {
            return refuse(&id, "bad_request");
        }
        // Authenticate before anything else is decided or revealed.
        let message: Vec<u8> = match req.message.as_deref() {
            None => Vec::new(),
            Some(m) => match b64_decode(m) {
                Some(v) if v.len() <= MAX_NOTE => v,
                _ => return refuse(&id, "bad_request"),
            },
        };
        let Ok(want) = request_mac(
            &self.secret,
            &req.op,
            &req.id,
            req.ts_ms,
            &req.client,
            &message,
        ) else {
            return refuse(&id, "internal");
        };
        let Some(got) = from_hex(&req.mac) else {
            return refuse(&id, "unauthorized");
        };
        let Ok(mut m) = Hmac::<Sha256>::new_from_slice(&self.secret) else {
            return refuse(&id, "internal");
        };
        m.update(
            format!(
                "{PROTOCOL}\n{}\n{}\n{}\n{}\n{}",
                req.op,
                req.id,
                req.ts_ms,
                req.client,
                sha256_hex(&message)
            )
            .as_bytes(),
        );
        if got.len() != want.len() || m.verify_slice(&got).is_err() {
            return refuse(&id, "unauthorized");
        }
        // Freshness and replay.
        let now = self.wall.now_ms();
        let window = u64::try_from(self.policy.request_window.as_millis()).unwrap_or(u64::MAX);
        if now.abs_diff(req.ts_ms) > window {
            return refuse(&id, "stale_request");
        }
        {
            let mut s = self.seen.lock().unwrap_or_else(|p| p.into_inner());
            while let Some((old, at)) = s.order.front().cloned() {
                if now.saturating_sub(at) > window.saturating_mul(2) || s.order.len() > 20_000 {
                    s.order.pop_front();
                    s.set.remove(&old);
                } else {
                    break;
                }
            }
            if !s.set.insert(req.id.clone()) {
                return refuse(&id, "replay");
            }
            s.order.push_back((req.id.clone(), now));
        }
        match req.op.as_str() {
            "public" => {
                let s = SignedMessage {
                    name: self.key.name(),
                    public: self.key.public_key(),
                    signature: [0u8; 64],
                };
                self.reply(&id, Ok(Some(s)), false)
            }
            "sign" => match self.sign_anchor(&message, now) {
                Ok(s) => {
                    self.stats
                        .signed
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    self.reply(&id, Ok(Some(s)), true)
                }
                Err(code) => refuse(&id, code),
            },
            _ => refuse(&id, "bad_request"),
        }
    }

    fn sign_anchor(&self, message: &[u8], now: u64) -> Result<SignedMessage, &'static str> {
        let text = std::str::from_utf8(message).map_err(|_| "not_an_anchor")?;
        let a = Anchor::parse_text(text).map_err(|_| "not_an_anchor")?;
        let skew = u64::try_from(self.policy.max_skew.as_millis()).unwrap_or(u64::MAX);
        if skew > 0 && now.abs_diff(a.time_ms) > skew {
            return Err("clock_skew");
        }
        let digest = hex(&a.digest());
        let sealed = a.trigger == AnchorTrigger::Final;
        let mut st = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let mut retry = false;
        match st.get(&a.computer).cloned() {
            None => {
                if a.seq != 0 || a.prev.is_some() {
                    return Err("out_of_order");
                }
                if st.len() >= self.policy.max_computers {
                    return Err("too_many_computers");
                }
            }
            Some(l) => {
                if a.seq == l.seq {
                    if l.digest == digest {
                        retry = true;
                    } else if !self.policy.allow_reissue_latest {
                        return Err("equivocation");
                    }
                } else if a.seq < l.seq {
                    return Err("equivocation");
                } else if a.seq != l.seq + 1 || a.prev.map(|p| hex(&p)) != Some(l.digest.clone()) {
                    return Err("out_of_order");
                } else if l.sealed {
                    return Err("sealed");
                } else if a.size < l.size || a.epoch < l.epoch || a.time_ms < l.time_ms {
                    return Err("regression");
                }
            }
        }
        if !retry {
            // Remembered before the signature leaves: a crash after this point makes the
            // gateway's retry of the same text succeed, never a second history.
            st.record(SignedState {
                computer: a.computer.clone(),
                seq: a.seq,
                size: a.size,
                epoch: a.epoch,
                time_ms: a.time_ms,
                digest,
                sealed,
            })
            .map_err(|_| "state_unavailable")?;
        }
        drop(st);
        self.key
            .sign_identified(message)
            .map_err(|_| "signing_failed")
    }
}

// ---- serving ----------------------------------------------------------------------------------

/// A running unix-socket front end of a [`SignerCore`]. Dropping it stops it and removes the socket.
pub struct UnixSignerServer {
    path: PathBuf,
    stop: Arc<std::sync::atomic::AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl UnixSignerServer {
    /// The socket path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Stops the server and removes the socket file.
    pub fn shutdown(mut self) {
        self.stop_inner();
    }

    fn stop_inner(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Drop for UnixSignerServer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

/// Serves `core` on a unix socket at `path`, created with `mode` (for example `0o660`). Only peers
/// whose uid is in `allowed_uids` are answered (an empty list means: the signer's own uid only);
/// the kernel reports the uid (`SO_PEERCRED`), the peer cannot lie about it. A stale socket file
/// left by a dead signer is replaced; a live one is an error.
pub fn serve_unix(
    core: Arc<SignerCore>,
    path: &Path,
    mode: u32,
    allowed_uids: &[u32],
) -> Result<UnixSignerServer, AuditError> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::Ordering;
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            return Err(AuditError::Locked {
                path: path.to_path_buf(),
                holder: Some("another signer is listening".into()),
            });
        }
        std::fs::remove_file(path).map_err(|e| AuditError::io(path, e))?;
    }
    // Created owner-only, widened to `mode` once it exists: there is no moment at which the
    // socket is more open than asked.
    let old = rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o177));
    let bound = UnixListener::bind(path);
    rustix::process::umask(old);
    let listener = bound.map_err(|e| AuditError::io(path, e))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .map_err(|e| AuditError::io(path, e))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| AuditError::io(path, e))?;
    let me = rustix::process::getuid().as_raw();
    let allowed: Vec<u32> = if allowed_uids.is_empty() {
        vec![me]
    } else {
        allowed_uids.to_vec()
    };
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let sp = stop.clone();
    let live = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let handle = std::thread::spawn(move || {
        while !sp.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((conn, _)) => {
                    if live.load(Ordering::Relaxed) >= 32 {
                        continue;
                    }
                    let uid = rustix::net::sockopt::socket_peercred(&conn)
                        .map(|c| c.uid.as_raw())
                        .ok();
                    if !uid.is_some_and(|u| allowed.contains(&u)) {
                        continue;
                    }
                    let (core, live) = (core.clone(), live.clone());
                    live.fetch_add(1, Ordering::Relaxed);
                    std::thread::spawn(move || {
                        serve_unix_conn(&core, conn);
                        live.fetch_sub(1, Ordering::Relaxed);
                    });
                }
                Err(_) => std::thread::sleep(Duration::from_millis(3)),
            }
        }
    });
    Ok(UnixSignerServer {
        path: path.to_path_buf(),
        stop,
        handle: Some(handle),
    })
}

fn serve_unix_conn(core: &SignerCore, conn: UnixStream) {
    let _ = conn.set_nonblocking(false);
    let _ = conn.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = conn.set_write_timeout(Some(Duration::from_secs(3)));
    let Ok(mut w) = conn.try_clone() else { return };
    let mut reader = BufReader::new(conn.take(MAX_REQUEST as u64 + 1));
    let mut line = Vec::new();
    // One request per connection.
    if reader.read_until(b'\n', &mut line).is_err() || line.is_empty() {
        return;
    }
    while line.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
        line.pop();
    }
    let mut reply = core.handle(&line);
    reply.push(b'\n');
    let _ = w.write_all(&reply).and_then(|()| w.flush());
}

/// The HTTP front end: `POST` with the request JSON as the body, the reply JSON as the answer.
pub fn signer_http_handler(core: Arc<SignerCore>) -> Arc<dyn crate::RequestHandler> {
    Arc::new(move |req: &crate::ServerRequest| {
        if req.method != "POST" {
            return crate::ServerResponse::json(405, &serde_json::json!({ "error": "method" }));
        }
        let body = core.handle(&req.body);
        crate::ServerResponse {
            status: 200,
            content_type: "application/json",
            body,
        }
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::keys::SoftKey;
    use crate::util::ManualWallClock;
    use computer_takeover::{Digest, State};

    const SECRET: &[u8] = b"0123456789abcdef0123456789abcdef-secret";

    struct Rig {
        core: Arc<SignerCore>,
        wall: ManualWallClock,
        _dir: tempfile::TempDir,
    }

    /// A client wired straight to the core (no socket), for the logic tests.
    struct Direct(Arc<SignerCore>, ManualWallClock);

    impl RemoteSigner for Direct {
        fn describe(&self) -> String {
            "direct".into()
        }
        fn identity(&self) -> Result<(String, [u8; 32]), AuditError> {
            self.call("public", None).map(|m| (m.name, m.public))
        }
        fn sign(&self, message: &[u8]) -> Result<SignedMessage, AuditError> {
            self.call("sign", Some(message))
        }
    }

    impl Direct {
        fn call(&self, op: &str, m: Option<&[u8]>) -> Result<SignedMessage, AuditError> {
            let (req, id) = build_request(SECRET, "test", op, m, self.1.now_ms())?;
            let reply = self.0.handle(&serde_json::to_vec(&req).unwrap());
            interpret_reply(SECRET, &id, &reply, op)
        }
    }

    /// /tmp/filer1LMdB honours the process umask and this box runs 0002, so a plain temp dir is
    /// group-writable and the signer refuses it (InsecurePermissions). The tests want a secure dir.
    fn secure_tempdir() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        dir
    }

    fn rig(policy: SignerPolicy) -> Rig {
        let dir = secure_tempdir();
        let wall = ManualWallClock::new(1_700_000_000_000);
        let key = Arc::new(SoftKey::from_seed("signer-key", [3; 32]).unwrap());
        let core = SignerCore::new(
            key,
            Zeroizing::new(SECRET.to_vec()),
            SignerState::open(dir.path()).unwrap(),
            policy,
        )
        .with_clock(Arc::new(wall.clone()));
        Rig {
            core: Arc::new(core),
            wall,
            _dir: dir,
        }
    }

    fn anchor(
        computer: &str,
        seq: u64,
        size: u64,
        time: u64,
        prev: Option<&Anchor>,
        fin: bool,
    ) -> Anchor {
        Anchor {
            computer: computer.into(),
            size,
            head: Digest([seq as u8 + 1; 32]),
            seq,
            epoch: 1,
            state: if fin {
                State::Closed
            } else {
                State::AgentControl
            },
            time_ms: time,
            trigger: if fin {
                AnchorTrigger::Final
            } else {
                AnchorTrigger::Transition
            },
            prev: prev.map(Anchor::digest),
            max_unanchored: 64,
        }
    }

    fn refusal(r: Result<SignedMessage, AuditError>) -> String {
        match r {
            Err(AuditError::Key(m)) => m,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn it_signs_a_series_of_anchors_and_the_signature_verifies() {
        let r = rig(SignerPolicy::default());
        let c = Direct(r.core.clone(), r.wall.clone());
        let (name, public) = c.identity().unwrap();
        assert_eq!(name, "signer-key");
        let v = VerifierKey::new(&name, public).unwrap();
        let t = r.wall.now_ms();
        let a0 = anchor("c1", 0, 1, t, None, false);
        let s0 = c.sign(a0.text().as_bytes()).unwrap();
        assert!(v.verify(a0.text().as_bytes(), &s0.signature));
        let a1 = anchor("c1", 1, 5, t + 10, Some(&a0), false);
        c.sign(a1.text().as_bytes()).unwrap();
        // A retry of the identical anchor gets the identical answer (Ed25519 is deterministic).
        let again = c.sign(a1.text().as_bytes()).unwrap();
        assert_eq!(
            again.signature,
            c.sign(a1.text().as_bytes()).unwrap().signature
        );
        let fin = anchor("c1", 2, 6, t + 20, Some(&a1), true);
        c.sign(fin.text().as_bytes()).unwrap();
        assert_eq!(
            r.core
                .stats()
                .signed
                .load(std::sync::atomic::Ordering::Relaxed),
            5
        );
    }

    #[test]
    fn it_signs_nothing_but_continuing_anchors() {
        let r = rig(SignerPolicy::default());
        let c = Direct(r.core.clone(), r.wall.clone());
        let t = r.wall.now_ms();
        // Arbitrary bytes, and a rotation-note-shaped message, are not anchors.
        assert!(refusal(c.sign(b"hello")).contains("not_an_anchor"));
        assert!(
            refusal(c.sign(b"ptyktos.computer-audit.key-rotation.v1\nrotation 0\n"))
                .contains("not_an_anchor")
        );
        let a0 = anchor("c1", 0, 1, t, None, false);
        // A series must start at 0 with no previous link.
        let skipped = anchor("c2", 3, 9, t, Some(&a0), false);
        assert!(refusal(c.sign(skipped.text().as_bytes())).contains("out_of_order"));
        c.sign(a0.text().as_bytes()).unwrap();
        // A different anchor for the same sequence number is equivocation.
        let fork = anchor("c1", 0, 2, t, None, false);
        assert!(refusal(c.sign(fork.text().as_bytes())).contains("equivocation"));
        // A gap, a wrong previous link, a regression and going backwards are all refused.
        let a1 = anchor("c1", 1, 5, t + 10, Some(&a0), false);
        let gap = anchor("c1", 2, 6, t + 11, Some(&a1), false);
        assert!(refusal(c.sign(gap.text().as_bytes())).contains("out_of_order"));
        let wrong_prev = anchor("c1", 1, 5, t + 10, Some(&fork), false);
        assert!(refusal(c.sign(wrong_prev.text().as_bytes())).contains("out_of_order"));
        let shrinks = anchor("c1", 1, 0, t + 10, Some(&a0), false);
        assert!(refusal(c.sign(shrinks.text().as_bytes())).contains("regression"));
        c.sign(a1.text().as_bytes()).unwrap();
        assert!(
            refusal(c.sign(a0.text().as_bytes())).contains("equivocation"),
            "older seq"
        );
        // After the sealing anchor nothing more is signed for that Computer.
        let fin = anchor("c1", 2, 6, t + 20, Some(&a1), true);
        c.sign(fin.text().as_bytes()).unwrap();
        let after = anchor("c1", 3, 7, t + 30, Some(&fin), false);
        assert!(refusal(c.sign(after.text().as_bytes())).contains("sealed"));
        // Another Computer is unaffected.
        let other = anchor("c9", 0, 1, t, None, false);
        c.sign(other.text().as_bytes()).unwrap();
    }

    #[test]
    fn the_signer_is_the_time_authority_for_what_it_signs() {
        let r = rig(SignerPolicy::default());
        let c = Direct(r.core.clone(), r.wall.clone());
        let t = r.wall.now_ms();
        let back = anchor("c1", 0, 1, t - 600_000, None, false);
        assert!(refusal(c.sign(back.text().as_bytes())).contains("clock_skew"));
        let fwd = anchor("c1", 0, 1, t + 600_000, None, false);
        assert!(refusal(c.sign(fwd.text().as_bytes())).contains("clock_skew"));
        let fine = anchor("c1", 0, 1, t - 60_000, None, false);
        c.sign(fine.text().as_bytes()).unwrap();
        // With the check off (skew 0) the same back-dated anchor is signed.
        let r2 = rig(SignerPolicy {
            max_skew: Duration::ZERO,
            ..SignerPolicy::default()
        });
        let c2 = Direct(r2.core.clone(), r2.wall.clone());
        c2.sign(back.text().as_bytes()).unwrap();
    }

    #[test]
    fn requests_are_authenticated_fresh_and_never_replayed() {
        let r = rig(SignerPolicy::default());
        let t = r.wall.now_ms();
        let a0 = anchor("c1", 0, 1, t, None, false);
        let (req, id) = build_request(SECRET, "gw", "sign", Some(a0.text().as_bytes()), t).unwrap();
        let raw = serde_json::to_vec(&req).unwrap();
        // Wrong secret.
        let (bad, bad_id) = build_request(
            b"another-secret-another-secret-another",
            "gw",
            "sign",
            Some(a0.text().as_bytes()),
            t,
        )
        .unwrap();
        let reply = r.core.handle(&serde_json::to_vec(&bad).unwrap());
        assert!(interpret_reply(SECRET, &bad_id, &reply, "sign").is_err());
        let rep: SignerReply = serde_json::from_slice(&reply).unwrap();
        assert_eq!(rep.error.as_deref(), Some("unauthorized"));
        // A message swapped after the MAC was made.
        let mut swapped = req.clone();
        swapped.message = Some(b64_encode(
            anchor("c2", 0, 1, t, None, false).text().as_bytes(),
        ));
        let rep: SignerReply =
            serde_json::from_slice(&r.core.handle(&serde_json::to_vec(&swapped).unwrap())).unwrap();
        assert_eq!(rep.error.as_deref(), Some("unauthorized"));
        // The genuine one works once; the same bytes again are a replay.
        assert!(interpret_reply(SECRET, &id, &r.core.handle(&raw), "sign").is_ok());
        let rep: SignerReply = serde_json::from_slice(&r.core.handle(&raw)).unwrap();
        assert_eq!(rep.error.as_deref(), Some("replay"));
        // Stale and future timestamps.
        for ts in [t - 120_000, t + 120_000] {
            let (old, _) = build_request(SECRET, "gw", "public", None, ts).unwrap();
            let rep: SignerReply =
                serde_json::from_slice(&r.core.handle(&serde_json::to_vec(&old).unwrap())).unwrap();
            assert_eq!(rep.error.as_deref(), Some("stale_request"));
        }
        // Garbage and oversized input still get an (unauthenticated-to-anyone-else) refusal.
        let rep: SignerReply = serde_json::from_slice(&r.core.handle(b"{not json")).unwrap();
        assert_eq!(rep.error.as_deref(), Some("bad_request"));
        let rep: SignerReply =
            serde_json::from_slice(&r.core.handle(&vec![b'x'; MAX_REQUEST + 1])).unwrap();
        assert_eq!(rep.error.as_deref(), Some("too_large"));
        // A reply for another request, or forged without the secret, is not accepted by the client.
        let (_, other_id) = build_request(SECRET, "gw", "public", None, t).unwrap();
        let reply = r.core.handle(
            &serde_json::to_vec(&build_request(SECRET, "gw", "public", None, t).unwrap().0)
                .unwrap(),
        );
        assert!(
            interpret_reply(SECRET, &other_id, &reply, "public").is_err(),
            "answers a different id"
        );
        let forged = SignerReply {
            v: 1,
            id: other_id.clone(),
            ok: true,
            error: None,
            name: Some("signer-key".into()),
            public: Some(b64_encode(&[1u8; 32])),
            signature: None,
            mac: hex(&[0u8; 32]),
        };
        assert!(interpret_reply(
            SECRET,
            &other_id,
            &serde_json::to_vec(&forged).unwrap(),
            "public"
        )
        .is_err());
    }

    #[test]
    fn state_survives_a_restart_and_reset_clears_one_computer() {
        let dir = secure_tempdir();
        let wall = ManualWallClock::new(1_700_000_000_000);
        let t = wall.now_ms();
        let key = Arc::new(SoftKey::from_seed("signer-key", [3; 32]).unwrap());
        let make = || {
            SignerCore::new(
                key.clone(),
                Zeroizing::new(SECRET.to_vec()),
                SignerState::open(dir.path()).unwrap(),
                SignerPolicy::default(),
            )
            .with_clock(Arc::new(wall.clone()))
        };
        let a0 = anchor("c1", 0, 1, t, None, false);
        {
            let core = Arc::new(make());
            Direct(core, wall.clone())
                .sign(a0.text().as_bytes())
                .unwrap();
        }
        // New process: it still knows seq 0 was signed, so a fork of it is refused.
        let core = Arc::new(make());
        let c = Direct(core, wall.clone());
        let fork = anchor("c1", 0, 2, t, None, false);
        assert!(refusal(c.sign(fork.text().as_bytes())).contains("equivocation"));
        c.sign(a0.text().as_bytes()).unwrap();
        drop(c);
        // reset_state refuses while a daemon holds the lock, and works once it is gone.
        let running = make();
        assert!(reset_state(dir.path(), "c1").is_err());
        drop(running);
        assert!(reset_state(dir.path(), "c1").unwrap());
        assert!(!reset_state(dir.path(), "c1").unwrap());
        let c = Direct(Arc::new(make()), wall.clone());
        c.sign(fork.text().as_bytes()).unwrap();
    }

    #[test]
    fn the_remote_key_provider_pins_the_identity_and_backs_off_after_a_failure() {
        struct Flaky {
            inner: Direct,
            fail: std::sync::atomic::AtomicBool,
            calls: std::sync::atomic::AtomicUsize,
        }
        impl RemoteSigner for Flaky {
            fn describe(&self) -> String {
                "flaky".into()
            }
            fn identity(&self) -> Result<(String, [u8; 32]), AuditError> {
                self.inner.identity()
            }
            fn sign(&self, m: &[u8]) -> Result<SignedMessage, AuditError> {
                self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
                    return Err(AuditError::Http {
                        why: "down".into(),
                        retryable: true,
                    });
                }
                self.inner.sign(m)
            }
        }
        let r = rig(SignerPolicy::default());
        let flaky = Arc::new(Flaky {
            inner: Direct(r.core.clone(), r.wall.clone()),
            fail: std::sync::atomic::AtomicBool::new(false),
            calls: std::sync::atomic::AtomicUsize::new(0),
        });
        // A wrong expected key is refused at connect.
        assert!(RemoteKeyProvider::connect(flaky.clone(), Some([9; 32])).is_err());
        let p = RemoteKeyProvider::connect(flaky.clone(), None)
            .unwrap()
            .with_breaker(Breaker {
                initial: Duration::from_millis(80),
                max: Duration::from_millis(200),
            });
        let t = r.wall.now_ms();
        let a0 = anchor("c1", 0, 1, t, None, false);
        assert!(p.sign_identified(a0.text().as_bytes()).is_ok());
        flaky.fail.store(true, std::sync::atomic::Ordering::SeqCst);
        let before = flaky.calls.load(std::sync::atomic::Ordering::SeqCst);
        assert!(p.sign_identified(b"x").is_err());
        // While the breaker is open, the signer is not even tried.
        for _ in 0..50 {
            assert!(p.sign_identified(b"x").is_err());
        }
        assert_eq!(
            flaky.calls.load(std::sync::atomic::Ordering::SeqCst),
            before + 1
        );
        std::thread::sleep(Duration::from_millis(120));
        flaky.fail.store(false, std::sync::atomic::Ordering::SeqCst);
        let a1 = anchor("c1", 1, 2, t + 5, Some(&a0), false);
        assert!(p.sign_identified(a1.text().as_bytes()).is_ok(), "recovered");
        assert_eq!(p.verifier().unwrap().name(), "signer-key");
    }
}
