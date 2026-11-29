//! Opt-in pushes from a local machine to the platform: `webfold sync on|off`, `webfold push usage|sessions`.
//!
//! * Sync is OFF by default (`platform.json`, `"sync": false`). Nothing is sent unless the user turned it on AND passed `--send`.
//! * Without `--send` a push is a dry run: it prints exactly the JSON that would be sent, and sends nothing.
//! * The payload types here refuse unknown members (a stray `prompt` or `path` field is an error, not silently dropped), mirror
//!   the server's, and never take file content: usage is counts, sessions are metadata and checkpoint labels. A title or a
//!   checkpoint summary is CONTENT: the dry run flags it, and the server refuses it unless the device enabled `sync_content`.

use crate::device::{self, Config, Error};
use crate::store::Store;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Duration;

pub const DEFAULT_API: &str = "https://api.webfold.ai";
const MAX_USAGE_PER_PUSH: usize = 1000;
const MAX_SESSIONS_PER_PUSH: usize = 200;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Platform {
    /// Off unless the user turns it on.
    #[serde(default)]
    pub sync: bool,
    #[serde(default = "default_api")]
    pub api: String,
    /// The registered device id on that API, once `push` registered it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
}
fn default_api() -> String {
    std::env::var("WEBFOLD_PLATFORM_URL")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_API.into())
        .trim_end_matches('/')
        .to_string()
}
impl Default for Platform {
    fn default() -> Self {
        Platform {
            sync: false,
            api: default_api(),
            device_id: None,
        }
    }
}

fn path(st: &Store) -> PathBuf {
    st.path().with_file_name("platform.json")
}

pub fn load(st: &Store) -> Platform {
    std::fs::read(path(st))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub fn save(st: &Store, p: &Platform) -> Result<(), Error> {
    let dir = path(st)
        .parent()
        .map(|d| d.to_path_buf())
        .unwrap_or_default();
    std::fs::create_dir_all(&dir).map_err(|e| Error::Store(format!("mkdir: {}", e.kind())))?;
    std::fs::write(path(st), serde_json::to_vec_pretty(p).unwrap_or_default())
        .map_err(|e| Error::Store(format!("write: {}", e.kind())))
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct UsageEntry {
    pub day: String,
    pub agent: String,
    pub model: String,
    #[serde(default)]
    pub requests: u64,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cached_tokens: u64,
    #[serde(default)]
    pub cost_micros: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    pub at: String,
    pub label: String,
    /// CONTENT.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub id: String,
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub started_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    #[serde(default)]
    pub turns: u64,
    #[serde(default)]
    pub tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_hash: Option<String>,
    /// CONTENT.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default)]
    pub checkpoints: Vec<Checkpoint>,
}

impl Session {
    pub fn has_content(&self) -> bool {
        self.title.is_some() || self.checkpoints.iter().any(|c| c.summary.is_some())
    }
}

#[derive(Debug)]
pub enum Plan {
    Usage(Vec<Vec<UsageEntry>>),
    Sessions(Vec<Vec<Session>>),
}

impl Plan {
    /// Exactly what would be sent: one JSON body per request.
    pub fn bodies(&self) -> Vec<serde_json::Value> {
        match self {
            Plan::Usage(chunks) => chunks
                .iter()
                .map(|c| serde_json::json!({ "entries": c }))
                .collect(),
            Plan::Sessions(chunks) => chunks
                .iter()
                .map(|c| serde_json::json!({ "sessions": c }))
                .collect(),
        }
    }
    pub fn items(&self) -> usize {
        match self {
            Plan::Usage(c) => c.iter().map(Vec::len).sum(),
            Plan::Sessions(c) => c.iter().map(Vec::len).sum(),
        }
    }
    pub fn content_items(&self) -> usize {
        match self {
            Plan::Usage(_) => 0,
            Plan::Sessions(c) => c.iter().flatten().filter(|s| s.has_content()).count(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UsageFile {
    entries: Vec<UsageEntry>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionsFile {
    sessions: Vec<Session>,
}

/// Parse a usage file (`{"entries":[…]}`) and keep rows on or after `since` (`YYYY-MM-DD`), in chunks the server accepts.
pub fn plan_usage(raw: &[u8], since: Option<&str>) -> Result<Plan, Error> {
    let f: UsageFile =
        serde_json::from_slice(raw).map_err(|e| Error::Protocol(format!("usage file: {e}")))?;
    let rows: Vec<UsageEntry> = f
        .entries
        .into_iter()
        .filter(|e| since.is_none_or(|s| e.day.as_str() >= s))
        .collect();
    Ok(Plan::Usage(
        rows.chunks(MAX_USAGE_PER_PUSH).map(<[_]>::to_vec).collect(),
    ))
}

/// Parse a sessions file (`{"sessions":[…]}`) and keep sessions started on or after `since` (a date or an RFC 3339 time).
pub fn plan_sessions(raw: &[u8], since: Option<&str>) -> Result<Plan, Error> {
    let f: SessionsFile =
        serde_json::from_slice(raw).map_err(|e| Error::Protocol(format!("sessions file: {e}")))?;
    let rows: Vec<Session> = f
        .sessions
        .into_iter()
        .filter(|s| since.is_none_or(|d| s.started_at.as_str() >= d))
        .collect();
    Ok(Plan::Sessions(
        rows.chunks(MAX_SESSIONS_PER_PUSH)
            .map(<[_]>::to_vec)
            .collect(),
    ))
}

/// SHA-256 hex of a string, for values the device hashes before sending (hostname, project path).
pub fn sha256_hex(s: &str) -> String {
    Sha256::digest(s.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn hostname() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .unwrap_or_else(|| "unknown-host".into())
}

fn http() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(30))
        .redirects(0)
        .build()
}

fn call(
    method: &str,
    url: &str,
    token: &str,
    body: Option<&serde_json::Value>,
) -> Result<serde_json::Value, Error> {
    let req = http()
        .request(method, url)
        .set("authorization", &format!("Bearer {token}"))
        .set("accept", "application/json");
    let res = match body {
        Some(b) => req.send_json(b.clone()),
        None => req.call(),
    };
    match res {
        Ok(r) => Ok(r.into_json().unwrap_or(serde_json::Value::Null)),
        Err(ureq::Error::Status(c, r)) => {
            let v: serde_json::Value = r.into_json().unwrap_or_default();
            let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("");
            Err(Error::Http(format!("the platform answered {c}: {msg}")))
        }
        Err(ureq::Error::Transport(t)) => Err(Error::Http(format!(
            "could not reach the platform: {}",
            t.kind()
        ))),
    }
}

/// Register this machine (idempotent per hostname hash) and remember its id.
pub fn ensure_device(
    cfg: &Config,
    st: &Store,
    p: &mut Platform,
    client_version: &str,
    now: u64,
) -> Result<String, Error> {
    if let Some(id) = &p.device_id {
        return Ok(id.clone());
    }
    let token = device::bearer_with(cfg, st, now)?;
    let host = hostname();
    let hash = sha256_hex(&host);
    // The name is the person's choice (`WEBFOLD_DEVICE_NAME`); the default never contains the hostname.
    let name = std::env::var("WEBFOLD_DEVICE_NAME")
        .ok()
        .filter(|n| !n.trim().is_empty())
        .unwrap_or_else(|| format!("{} {}", std::env::consts::OS, &hash[..6]));
    let body = serde_json::json!({
        "name": name, "hostname_hash": hash,
        "client_version": client_version, "os": std::env::consts::OS,
    });
    let v = call(
        "POST",
        &format!("{}/v1/devices", p.api),
        &token,
        Some(&body),
    )?;
    let id = v["device"]["id"]
        .as_str()
        .ok_or_else(|| Error::Protocol("the registration answer has no device id".into()))?
        .to_string();
    p.device_id = Some(id.clone());
    save(st, p)?;
    Ok(id)
}

/// Send a plan. Refuses unless sync is on. Returns how many items the platform accepted.
pub fn send(
    cfg: &Config,
    st: &Store,
    plan: &Plan,
    client_version: &str,
    now: u64,
) -> Result<usize, Error> {
    let mut p = load(st);
    if !p.sync {
        return Err(Error::Protocol(
            "sync is off; run `webfold sync on` to allow pushes".into(),
        ));
    }
    let id = ensure_device(cfg, st, &mut p, client_version, now)?;
    let route = match plan {
        Plan::Usage(_) => "usage",
        Plan::Sessions(_) => "sessions",
    };
    let mut accepted = 0usize;
    for body in plan.bodies() {
        let token = device::bearer_with(cfg, st, now)?;
        let v = call(
            "POST",
            &format!("{}/v1/devices/{id}/{route}", p.api),
            &token,
            Some(&body),
        )?;
        accepted += v["accepted"].as_u64().unwrap_or(0) as usize;
    }
    Ok(accepted)
}
