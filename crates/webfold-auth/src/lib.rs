//! Platform sign-in for local Webfold software, by the OAuth 2.0 Device Authorization Grant (RFC 8628), like
//! `claude login` or `codex login`. The platform never reaches into the local machine: local software signs in
//! to the platform, then pushes only what its user chooses.
//!
//! One home for the capability. `webfold login|logout|whoami|status` call these functions, and telos-hook,
//! conduit and peregrine call [`bearer`] to get a current access token. Tokens go to the OS keyring, else a kleis-sealed
//! store, else (labelled last resort) a 0600 file in a 0700 directory (`$WEBFOLD_CONFIG_DIR`, else
//! `$XDG_CONFIG_HOME/webfold`, else `~/.config/webfold`; see `store`) and are never printed:
//! [`Tokens`] has a redacting `Debug` and no `Display`.

pub mod device;
pub mod push;
pub mod store;

pub use device::{Config, DeviceCode, Error, Prompt, Tokens};

/// The issuer, client and scope used unless overridden by `WEBFOLD_AUTH_ISSUER` / `WEBFOLD_AUTH_CLIENT_ID` /
/// `WEBFOLD_AUTH_SCOPE`.
pub const DEFAULT_ISSUER: &str = "https://auth.webfold.ai";
pub const DEFAULT_CLIENT_ID: &str = "webfold-cli";
/// The audience of the platform API access token.
pub const DEFAULT_AUDIENCE: &str = "webfold-api";
/// `webfold:device` registers the device; `.usage` and `.sessions` are what the consent page shows as pushes.
pub const DEFAULT_SCOPE: &str =
    "openid offline_access webfold:device webfold:device.usage webfold:device.sessions";

/// A current access token for the platform API, refreshed (and the refresh stored) when it is within a minute of
/// expiry. `Err(Error::NotSignedIn)` when the user never ran `webfold login`. Never logs the token.
pub fn bearer() -> Result<String, Error> {
    let cfg = Config::from_env();
    device::bearer_with(&cfg, &store::Store::default_location()?, device::now())
}

/// Run the whole login: request a code, hand it to `show` (print the URL and code), poll until the person approves
/// in the browser, store the tokens. Blocks up to the code's lifetime.
pub fn login(cfg: &Config, show: &mut dyn FnMut(&Prompt)) -> Result<Tokens, Error> {
    let st = store::Store::default_location()?;
    device::login_with(cfg, &st, show, &mut std::thread::sleep, device::now)
}

/// Revoke the refresh token at the platform (best effort) and delete the local file.
pub fn logout(cfg: &Config) -> Result<bool, Error> {
    let st = store::Store::default_location()?;
    device::logout_with(cfg, &st)
}

/// Who the platform says the stored token belongs to (`/userinfo`), without printing any token.
pub fn whoami(cfg: &Config) -> Result<serde_json::Value, Error> {
    let st = store::Store::default_location()?;
    device::whoami_with(cfg, &st, device::now())
}

/// What is stored, with no secret in it.
pub fn status(cfg: &Config) -> Result<Status, Error> {
    let st = store::Store::default_location()?;
    Ok(device::status_with(cfg, &st, device::now()))
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Status {
    pub signed_in: bool,
    pub issuer: String,
    pub client_id: String,
    pub scope: Option<String>,
    /// Seconds until the access token expires (0 when expired; it is refreshed on the next `bearer()`).
    pub access_expires_in: Option<u64>,
    pub has_refresh_token: bool,
    pub store_path: String,
    /// Where the tokens are held: the OS keyring, the kleis-sealed store, or (last resort) the plain 0600 file.
    pub storage: Option<String>,
}
