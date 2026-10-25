//! The production key source: the first-party credential plane `kleis`.
//!
//! # What `kleis` can and cannot do for a signing key
//!
//! `kleis` (Ptyktos/kleis) stores secrets sealed at rest (its `sec`/`seal` engines: a keystream
//! cipher from the master seed, encrypt-then-MAC, bound to the tenant and path) and serves them
//! back over a Vault-KV-v2-shaped HTTP wire (`GET /v1/secret/data/<path>` with `X-Vault-Token`).
//! It has **no signing operation**: it cannot hold a key and return signatures, only unseal a
//! secret to a caller who holds a root token for the tenant. So [`KleisKeyProvider`] is
//! *unseal-into-memory*: the 32-byte Ed25519 seed is fetched once at start (or when the gateway is
//! told to reload), the signing key is built, the transient copies are zeroized, and the key then
//! lives in the gateway's memory (`ed25519-dalek` zeroizes it on drop).
//!
//! What that buys: no copy of the key on the gateway's disk or in its config; the seed is sealed
//! at rest in `kleis` and recoverable only with the unseal seed; access is revocable by rotating
//! the root token. What it does **not** buy: protection from whoever can read the gateway's memory
//! (the same uid with `ptrace`, a core dump, swap). The gateway marks itself non-dumpable and the
//! workloads run under a seccomp filter that denies `ptrace`/`process_vm_readv`/`pidfd_getfd`, but
//! at the process tier that is defence in depth, not a boundary. For a real boundary hold the key
//! in another process and uid (`computer-audit-signer`, [`crate::RemoteKeyProvider`]); that daemon
//! can itself load its key from `kleis` through this module.
//!
//! The client is a small trait ([`SecretStore`]) so the provider can be tested against recorded
//! exchanges ([`RecordedTransport`]) as well as a live `kleis serve`.

use crate::error::AuditError;
use crate::fsutil::{require_private_file, resolve};
use crate::http::{HttpRequest, HttpResponse, HttpTransport};
use crate::keys::{KeyProvider, SignedMessage, SoftKey};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use zeroize::Zeroizing;

/// The field of the secret that holds the signer-encoded private key.
pub const KLEIS_KEY_FIELD: &str = "private_key";

/// A secret store: just enough of the Vault-KV shape for one secret holding named fields.
pub trait SecretStore: Send + Sync {
    /// Reads the string field `field` of the secret at `path`.
    fn read_field(&self, path: &str, field: &str) -> Result<Zeroizing<String>, AuditError>;

    /// Writes (replaces) the secret at `path` with the string fields given.
    fn write_fields(&self, path: &str, fields: &[(&str, &str)]) -> Result<(), AuditError>;
}

fn refused(why: impl Into<String>) -> AuditError {
    AuditError::Key(why.into())
}

/// A secret path is `a/b/c` segments of `[A-Za-z0-9._-]`, nothing that could escape or confuse the
/// URL.
fn check_path(path: &str) -> Result<(), AuditError> {
    let ok = !path.is_empty()
        && path.len() <= 200
        && path.split('/').all(|seg| {
            !seg.is_empty()
                && seg != "."
                && seg != ".."
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        });
    if ok {
        Ok(())
    } else {
        Err(refused(
            "secret path: slash-separated segments of [A-Za-z0-9._-]",
        ))
    }
}

/// A `kleis serve` reached over HTTP: loopback, or an `https://` mesh address through
/// [`crate::TlsHttp`].
pub struct KleisHttp {
    base: String,
    token: Zeroizing<String>,
    transport: Box<dyn HttpTransport>,
}

impl std::fmt::Debug for KleisHttp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KleisHttp")
            .field("base", &self.base)
            .field("token", &"<redacted>")
            .finish()
    }
}

impl KleisHttp {
    /// A client for the `kleis` at `base_url` (no trailing path), authenticating with a tenant
    /// root token.
    pub fn new(
        base_url: &str,
        token: Zeroizing<String>,
        transport: Box<dyn HttpTransport>,
    ) -> Result<Self, AuditError> {
        let base = base_url.trim_end_matches('/').to_string();
        crate::http::parse_url(&base)?;
        if token.is_empty()
            || token.len() > 1024
            || token.bytes().any(|b| !(0x21..=0x7e).contains(&b))
        {
            return Err(refused(
                "the kleis token must be 1..=1024 printable characters",
            ));
        }
        Ok(Self {
            base,
            token,
            transport,
        })
    }

    /// Reads the root token from a `0600` file (one trailing newline tolerated).
    pub fn token_from_file(path: &Path) -> Result<Zeroizing<String>, AuditError> {
        require_private_file(path)?;
        let text =
            Zeroizing::new(std::fs::read_to_string(path).map_err(|e| AuditError::io(path, e))?);
        Ok(Zeroizing::new(
            text.trim_end_matches(['\n', '\r']).to_string(),
        ))
    }

    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<HttpResponse, AuditError> {
        check_path(path)?;
        let url = format!("{}/v1/secret/data/{path}", self.base);
        let headers = vec![
            ("X-Vault-Token".to_string(), self.token.to_string()),
            ("Content-Type".to_string(), "application/json".to_string()),
        ];
        let r = self.transport.send(&HttpRequest {
            method,
            url: &url,
            headers: &headers,
            body,
        })?;
        match r.status {
            200..=299 => Ok(r),
            401 | 403 => Err(refused("kleis refused the token")),
            404 => Err(refused("kleis has no secret at that path")),
            503 => Err(AuditError::Http {
                why: "kleis is sealed or unavailable".into(),
                retryable: true,
            }),
            s => Err(AuditError::Http {
                why: format!("kleis answered HTTP {s}"),
                retryable: s >= 500 || s == 429,
            }),
        }
    }
}

#[derive(Deserialize)]
struct KvReply {
    data: KvOuter,
}
#[derive(Deserialize)]
struct KvOuter {
    data: std::collections::BTreeMap<String, Zeroizing<String>>,
}

impl SecretStore for KleisHttp {
    fn read_field(&self, path: &str, field: &str) -> Result<Zeroizing<String>, AuditError> {
        let resp = self.call("GET", path, b"")?;
        let body = Zeroizing::new(resp.body);
        let reply: KvReply = serde_json::from_slice(&body)
            .map_err(|_| refused("kleis answered with something that is not a KV secret"))?;
        reply
            .data
            .data
            .get(field)
            .cloned()
            .ok_or_else(|| refused(format!("the secret has no field {field:?}")))
    }

    fn write_fields(&self, path: &str, fields: &[(&str, &str)]) -> Result<(), AuditError> {
        let data: serde_json::Map<String, serde_json::Value> = fields
            .iter()
            .map(|(k, v)| {
                (
                    (*k).to_string(),
                    serde_json::Value::String((*v).to_string()),
                )
            })
            .collect();
        let body = Zeroizing::new(
            serde_json::to_vec(&serde_json::json!({ "data": data }))
                .map_err(|_| AuditError::TooLarge)?,
        );
        self.call("POST", path, &body).map(|_| ())
    }
}

/// An Ed25519 signing key unsealed from `kleis` into memory. See the module documentation for
/// what that does and does not protect.
#[derive(Debug)]
pub struct KleisKeyProvider {
    key: SoftKey,
    source: String,
}

impl KleisKeyProvider {
    /// Fetches the key at `path` from `store`. Refuses a `keep_away` location only for symmetry
    /// with the file provider: a kleis path is not a filesystem path, so nothing is checked.
    pub fn load(store: &dyn SecretStore, path: &str) -> Result<Self, AuditError> {
        let text = store.read_field(path, KLEIS_KEY_FIELD)?;
        let key = SoftKey::parse_private(&text)?;
        Ok(Self {
            key,
            source: format!("kleis:{path}"),
        })
    }

    /// Generates a key and stores it at `path` (replacing nothing: refused if one already exists),
    /// returning the provider. The plaintext exists in this process only.
    pub fn create(store: &dyn SecretStore, path: &str, name: &str) -> Result<Self, AuditError> {
        Self::store(store, path, SoftKey::generate(name)?)
    }

    /// Stores an existing `key` at `path` (refused if one is already there) and returns the
    /// provider for it.
    pub fn store(store: &dyn SecretStore, path: &str, key: SoftKey) -> Result<Self, AuditError> {
        if store.read_field(path, KLEIS_KEY_FIELD).is_ok() {
            return Err(AuditError::AlreadyExists(PathBuf::from(format!(
                "kleis:{path}"
            ))));
        }
        let enc = key.encode_private();
        store.write_fields(path, &[(KLEIS_KEY_FIELD, enc.as_str())])?;
        Ok(Self {
            key,
            source: format!("kleis:{path}"),
        })
    }

    /// Where the key came from, for logs (`kleis:<path>`), never a secret.
    pub fn source(&self) -> &str {
        &self.source
    }
}

impl KeyProvider for KleisKeyProvider {
    fn name(&self) -> String {
        self.key.name()
    }

    fn public_key(&self) -> [u8; 32] {
        self.key.public_key()
    }

    fn sign(&self, message: &[u8]) -> Result<[u8; 64], AuditError> {
        self.key.sign(message)
    }

    fn sign_identified(&self, message: &[u8]) -> Result<SignedMessage, AuditError> {
        self.key.sign_identified(message)
    }
}

/// One recorded request/response pair.
#[derive(Clone, Debug, Deserialize)]
pub struct RecordedExchange {
    /// `GET` or `POST`.
    pub method: String,
    /// The URL path (and query) the client must request.
    pub path: String,
    /// Header names that must be present (values are not compared: they carry the token).
    #[serde(default)]
    pub require_headers: Vec<String>,
    /// The JSON body the client must send (`null`: any, `""`: none).
    #[serde(default)]
    pub body: Option<String>,
    /// The status to answer with.
    pub status: u16,
    /// The body to answer with.
    pub response: String,
}

/// An [`HttpTransport`] that replays recorded exchanges in order and fails on anything else: the
/// test double for `kleis`. Fixtures are recorded from a live `kleis serve` by the integration
/// test (`COMPUTER_AUDIT_RECORD_KLEIS=1`), so the double cannot drift from the real wire without a
/// failing test.
#[derive(Debug)]
pub struct RecordedTransport {
    script: Mutex<std::collections::VecDeque<RecordedExchange>>,
}

impl RecordedTransport {
    /// A transport that will answer exactly these exchanges, in order.
    pub fn new(script: Vec<RecordedExchange>) -> Self {
        Self {
            script: Mutex::new(script.into()),
        }
    }

    /// Loads a JSON array of [`RecordedExchange`].
    pub fn from_json(text: &str) -> Result<Self, AuditError> {
        let v: Vec<RecordedExchange> =
            serde_json::from_str(text).map_err(|e| refused(format!("fixture: {e}")))?;
        Ok(Self::new(v))
    }

    /// Exchanges not yet consumed.
    pub fn remaining(&self) -> usize {
        self.script.lock().map(|g| g.len()).unwrap_or(0)
    }
}

impl HttpTransport for RecordedTransport {
    fn send(&self, req: &HttpRequest<'_>) -> Result<HttpResponse, AuditError> {
        let mut g = self
            .script
            .lock()
            .map_err(|_| refused("recorded transport poisoned"))?;
        let Some(next) = g.pop_front() else {
            return Err(refused("no recorded exchange left for this request"));
        };
        let path = req
            .url
            .find("/v1/")
            .map(|i| &req.url[i..])
            .unwrap_or(req.url);
        let headers_ok = next
            .require_headers
            .iter()
            .all(|h| req.headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(h)));
        let body_ok = match &next.body {
            None => true,
            Some(b) => b.as_bytes() == req.body,
        };
        if next.method != req.method || next.path != path || !headers_ok || !body_ok {
            return Err(refused(format!(
                "unexpected request {} {path} (the fixture expects {} {})",
                req.method, next.method, next.path
            )));
        }
        Ok(HttpResponse {
            status: next.status,
            body: next.response.into_bytes(),
        })
    }
}

/// Where a `kleis`-backed key lives, as configured.
#[derive(Clone, Debug)]
pub struct KleisLocation {
    /// `http://127.0.0.1:PORT` or an `https://` mesh address.
    pub url: String,
    /// File holding the tenant root token (`0600`, outside the audit directories).
    pub token_file: PathBuf,
    /// The secret path, e.g. `computer-audit/anchor-key`.
    pub path: String,
}

impl KleisLocation {
    /// Checks that the token file is not inside any of `keep_away` (the audit and anchor
    /// directories): a token next to the data it protects protects nothing.
    pub fn check_token_location(&self, keep_away: &[&Path]) -> Result<(), AuditError> {
        let resolved =
            resolve(&self.token_file).map_err(|e| AuditError::io(&self.token_file, e))?;
        for d in keep_away {
            let d = resolve(d).map_err(|e| AuditError::io(*d, e))?;
            if resolved.starts_with(&d) {
                return Err(refused(format!(
                    "the kleis token {} lies inside {}: keep it in another trust domain",
                    self.token_file.display(),
                    d.display()
                )));
            }
        }
        Ok(())
    }

    /// Builds the client over `transport` and loads the key.
    pub fn load(&self, transport: Box<dyn HttpTransport>) -> Result<KleisKeyProvider, AuditError> {
        let token = KleisHttp::token_from_file(&self.token_file)?;
        let client = KleisHttp::new(&self.url, token, transport)?;
        KleisKeyProvider::load(&client, &self.path)
    }
}
