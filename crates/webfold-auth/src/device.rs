//! RFC 8628 client against Ory Hydra (`/oauth2/device/auth`, `/oauth2/token`, `/oauth2/revoke`, `/userinfo`).

use crate::store::Store;
use crate::{Status, DEFAULT_CLIENT_ID, DEFAULT_ISSUER, DEFAULT_SCOPE};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;

const GRANT_DEVICE: &str = "urn:ietf:params:oauth:grant-type:device_code";
/// RFC 8628 3.5: on slow_down the client adds five seconds to its interval.
const SLOW_DOWN_STEP: u64 = 5;

#[derive(Debug, Clone)]
pub struct Config {
    pub issuer: String,
    pub client_id: String,
    pub scope: String,
    /// The API the access token is for (JWT `aud`); the platform checks it. `WEBFOLD_AUTH_AUDIENCE`.
    pub audience: String,
}

impl Config {
    pub fn from_env() -> Self {
        let get = |k: &str, d: &str| {
            std::env::var(k)
                .ok()
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| d.into())
        };
        Config {
            issuer: get("WEBFOLD_AUTH_ISSUER", DEFAULT_ISSUER)
                .trim_end_matches('/')
                .to_string(),
            client_id: get("WEBFOLD_AUTH_CLIENT_ID", DEFAULT_CLIENT_ID),
            scope: get("WEBFOLD_AUTH_SCOPE", DEFAULT_SCOPE),
            audience: get("WEBFOLD_AUTH_AUDIENCE", crate::DEFAULT_AUDIENCE),
        }
    }

    /// Plain http is allowed only to a loopback issuer (a local test stack); everything else must be https.
    pub fn validate(&self) -> Result<(), Error> {
        let u = url::Url::parse(&self.issuer)
            .map_err(|_| Error::Protocol("issuer is not a URL".into()))?;
        let loopback = matches!(
            u.host_str(),
            Some("127.0.0.1" | "localhost" | "[::1]" | "::1")
        );
        match u.scheme() {
            "https" => Ok(()),
            "http" if loopback => Ok(()),
            _ => Err(Error::Protocol(
                "issuer must be https (http only for loopback)".into(),
            )),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.issuer.trim_end_matches('/'), path)
    }
}

#[derive(Debug)]
pub enum Error {
    /// No stored sign-in, or it can no longer be refreshed: run `webfold login`.
    NotSignedIn(String),
    /// The person pressed Deny.
    AccessDenied,
    /// The code expired before it was approved.
    Expired,
    /// The authorization server answered with an OAuth error.
    OAuth {
        code: String,
        description: String,
    },
    Http(String),
    Protocol(String),
    Store(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotSignedIn(why) => write!(f, "not signed in ({why}); run `webfold login`"),
            Error::AccessDenied => write!(f, "sign-in was denied in the browser"),
            Error::Expired => write!(
                f,
                "the code expired before it was approved; run `webfold login` again"
            ),
            Error::OAuth { code, description } => write!(f, "{code}: {description}"),
            Error::Http(m) | Error::Protocol(m) | Error::Store(m) => write!(f, "{m}"),
        }
    }
}
impl std::error::Error for Error {}

#[derive(Deserialize, Debug, Clone)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    #[serde(default)]
    pub verification_uri_complete: Option<String>,
    #[serde(default = "d_expires")]
    pub expires_in: u64,
    #[serde(default = "d_interval")]
    pub interval: u64,
}
fn d_expires() -> u64 {
    600
}
fn d_interval() -> u64 {
    5
}

/// What to show the person: where to go and which code to type.
#[derive(Debug, Clone)]
pub struct Prompt {
    pub verification_uri: String,
    pub verification_uri_complete: Option<String>,
    pub user_code: String,
    pub expires_in: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Tokens {
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    /// Unix seconds.
    pub expires_at: u64,
    #[serde(default)]
    pub scope: String,
}

impl fmt::Debug for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tokens")
            .field("access_token", &"<redacted>")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<redacted>"),
            )
            .field("expires_at", &self.expires_at)
            .field("scope", &self.scope)
            .finish()
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    id_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    scope: Option<String>,
}

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .redirects(0)
        .build()
}

/// POST a form; map a 4xx/5xx with an OAuth error body to `Error::OAuth`.
fn post_form(url: &str, form: &[(&str, &str)]) -> Result<serde_json::Value, Error> {
    match agent()
        .post(url)
        .set("accept", "application/json")
        .send_form(form)
    {
        Ok(r) => r
            .into_json()
            .map_err(|_| Error::Protocol("response was not JSON".into())),
        Err(ureq::Error::Status(_, r)) => {
            let v: serde_json::Value = r.into_json().unwrap_or(serde_json::Value::Null);
            let code = v
                .get("error")
                .and_then(|x| x.as_str())
                .unwrap_or("server_error")
                .to_string();
            let description = v
                .get("error_description")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            Err(Error::OAuth { code, description })
        }
        Err(ureq::Error::Transport(t)) => Err(Error::Http(format!(
            "could not reach the authorization server: {}",
            t.kind()
        ))),
    }
}

pub fn request_device_code(cfg: &Config) -> Result<DeviceCode, Error> {
    cfg.validate()?;
    let v = post_form(
        &cfg.url("/oauth2/device/auth"),
        &[
            ("client_id", &cfg.client_id),
            ("scope", &cfg.scope),
            ("audience", &cfg.audience),
        ],
    )?;
    serde_json::from_value(v)
        .map_err(|_| Error::Protocol("device authorization response is missing fields".into()))
}

fn tokens_from(
    v: serde_json::Value,
    now: u64,
    keep_refresh: Option<&str>,
) -> Result<Tokens, Error> {
    let r: TokenResponse = serde_json::from_value(v)
        .map_err(|_| Error::Protocol("token response is missing access_token".into()))?;
    Ok(Tokens {
        access_token: r.access_token,
        refresh_token: r.refresh_token.or_else(|| keep_refresh.map(str::to_string)),
        id_token: r.id_token,
        expires_at: now + r.expires_in.unwrap_or(3600),
        scope: r.scope.unwrap_or_default(),
    })
}

/// One token request for a device code. Public so tests (and the push tooling) can probe the raw answer.
pub fn exchange_device_code(cfg: &Config, device_code: &str, now: u64) -> Result<Tokens, Error> {
    let v = post_form(
        &cfg.url("/oauth2/token"),
        &[
            ("grant_type", GRANT_DEVICE),
            ("device_code", device_code),
            ("client_id", &cfg.client_id),
        ],
    )?;
    tokens_from(v, now, None)
}

/// Poll until approved. Waits `interval` first, adds 5 s on `slow_down`, stops at the code's lifetime.
pub fn poll_token(
    cfg: &Config,
    dc: &DeviceCode,
    sleep: &mut dyn FnMut(Duration),
    clock: &dyn Fn() -> u64,
) -> Result<Tokens, Error> {
    let deadline = clock() + dc.expires_in;
    let mut interval = dc.interval.max(1);
    loop {
        sleep(Duration::from_secs(interval));
        if clock() >= deadline {
            return Err(Error::Expired);
        }
        match exchange_device_code(cfg, &dc.device_code, clock()) {
            Ok(t) => return Ok(t),
            Err(Error::OAuth { code, .. }) if code == "authorization_pending" => {}
            Err(Error::OAuth { code, .. }) if code == "slow_down" => interval += SLOW_DOWN_STEP,
            Err(Error::OAuth { code, .. }) if code == "access_denied" => {
                return Err(Error::AccessDenied)
            }
            Err(Error::OAuth { code, .. }) if code == "expired_token" => {
                return Err(Error::Expired)
            }
            Err(e) => return Err(e),
        }
    }
}

pub fn login_with(
    cfg: &Config,
    st: &Store,
    show: &mut dyn FnMut(&Prompt),
    sleep: &mut dyn FnMut(Duration),
    clock: fn() -> u64,
) -> Result<Tokens, Error> {
    let dc = request_device_code(cfg)?;
    show(&Prompt {
        verification_uri: dc.verification_uri.clone(),
        verification_uri_complete: dc.verification_uri_complete.clone(),
        user_code: dc.user_code.clone(),
        expires_in: dc.expires_in,
    });
    let tokens = poll_token(cfg, &dc, sleep, &clock)?;
    st.save(&cfg.issuer, &cfg.client_id, &tokens)?;
    Ok(tokens)
}

pub fn refresh(cfg: &Config, refresh_token: &str, now: u64) -> Result<Tokens, Error> {
    let v = post_form(
        &cfg.url("/oauth2/token"),
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", &cfg.client_id),
        ],
    )
    .map_err(|e| match e {
        // The grant was revoked (device removed, token expired): nothing to retry, the person must sign in again.
        Error::OAuth { code, .. } if code == "invalid_grant" || code == "invalid_token" => {
            Error::NotSignedIn("the stored sign-in was revoked or expired".into())
        }
        other => other,
    })?;
    tokens_from(v, now, Some(refresh_token))
}

/// A usable access token, refreshing under the cross-process lock when it is within 60 s of expiry.
pub fn bearer_with(cfg: &Config, st: &Store, now: u64) -> Result<String, Error> {
    cfg.validate()?;
    let t = st
        .load(&cfg.issuer, &cfg.client_id)?
        .ok_or_else(|| Error::NotSignedIn("no stored sign-in".into()))?;
    if t.expires_at > now + 60 {
        return Ok(t.access_token);
    }
    let _lock = st.lock()?;
    // Another process may have refreshed while we waited for the lock.
    let t = st
        .load(&cfg.issuer, &cfg.client_id)?
        .ok_or_else(|| Error::NotSignedIn("no stored sign-in".into()))?;
    if t.expires_at > now + 60 {
        return Ok(t.access_token);
    }
    let rt = t
        .refresh_token
        .as_deref()
        .ok_or_else(|| Error::NotSignedIn("no refresh token".into()))?;
    match refresh(cfg, rt, now) {
        Ok(n) => {
            st.save(&cfg.issuer, &cfg.client_id, &n)?;
            Ok(n.access_token)
        }
        Err(e @ Error::NotSignedIn(_)) => {
            let _ = st.delete();
            Err(e)
        }
        Err(e) => Err(e),
    }
}

pub fn logout_with(cfg: &Config, st: &Store) -> Result<bool, Error> {
    if let Ok(Some(t)) = st.load(&cfg.issuer, &cfg.client_id) {
        if let Some(rt) = &t.refresh_token {
            // Best effort: a failure to reach the server must not leave the token on disk.
            let _ = post_form(
                &cfg.url("/oauth2/revoke"),
                &[
                    ("token", rt),
                    ("token_type_hint", "refresh_token"),
                    ("client_id", &cfg.client_id),
                ],
            );
        }
    }
    st.delete()
}

pub fn whoami_with(cfg: &Config, st: &Store, now: u64) -> Result<serde_json::Value, Error> {
    let token = bearer_with(cfg, st, now)?;
    match agent()
        .get(&cfg.url("/userinfo"))
        .set("authorization", &format!("Bearer {token}"))
        .call()
    {
        Ok(r) => r
            .into_json()
            .map_err(|_| Error::Protocol("userinfo was not JSON".into())),
        Err(ureq::Error::Status(c, _)) => Err(Error::Http(format!("userinfo answered {c}"))),
        Err(ureq::Error::Transport(t)) => Err(Error::Http(format!(
            "could not reach the authorization server: {}",
            t.kind()
        ))),
    }
}

pub fn status_with(cfg: &Config, st: &Store, now: u64) -> Status {
    let t = st.load(&cfg.issuer, &cfg.client_id).ok().flatten();
    Status {
        signed_in: t.is_some(),
        issuer: cfg.issuer.clone(),
        client_id: cfg.client_id.clone(),
        scope: t.as_ref().map(|t| t.scope.clone()),
        access_expires_in: t.as_ref().map(|t| t.expires_at.saturating_sub(now)),
        has_refresh_token: t.as_ref().is_some_and(|t| t.refresh_token.is_some()),
        store_path: st.path().display().to_string(),
        storage: st.backend().map(|b| b.label().to_string()),
    }
}
