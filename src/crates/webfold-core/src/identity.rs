//! Bot Identity mode — the honest, verifiable counterpart to `stealth`. See
//! `docs/BOT-IDENTITY-DESIGN.md` for the full design rationale (grounded in a direct source-level
//! read of Lightpanda's `Config.validateUserAgent` enforcement, and the current, in-production
//! Web Bot Auth standard for cryptographic verifiability — see `webbotauth.rs`).
//!
//! Where `StealthConfig` tries to make webfold's traffic look like Chrome, `BotIdentityConfig`
//! does the opposite on purpose: it never claims to be a browser, and (optionally) proves who's
//! actually sending the request. The two are mutually exclusive by construction — see
//! [`BotIdentityConfig::check_not_also_stealth`].

use crate::stealth::StealthConfig;
use crate::webbotauth::{sign_request, SignedHeaders, SigningKey};

/// Enforces Lightpanda's exact `Config.validateUserAgent` rule (`src/Config.zig:707-716` in the
/// Lightpanda source): reject any value containing the case-insensitive substring `"mozilla"`
/// (the shared marker every real browser UA carries, deliberately never claimed here), and reject
/// any non-printable byte (closes the header-injection/smuggling class of bug Lightpanda's own
/// test suite covers, including a colon-smuggling variant).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvalidBotName {
    ContainsMozilla,
    NonPrintable,
    Empty,
}

pub fn validate_bot_name(name: &str) -> Result<(), InvalidBotName> {
    if name.is_empty() {
        return Err(InvalidBotName::Empty);
    }
    if !name.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
        return Err(InvalidBotName::NonPrintable);
    }
    if name.to_ascii_lowercase().contains("mozilla") {
        return Err(InvalidBotName::ContainsMozilla);
    }
    Ok(())
}

/// A verifiable-identity key: the [`SigningKey`] plus where its public JWK is served. Presence of
/// this (vs. `None`) is what distinguishes "honest UA, unverifiable" from "honest UA,
/// cryptographically provable" — see the design doc's "signing: None is a supported
/// configuration" note.
#[derive(Debug, Clone)]
pub struct WebBotAuthKey {
    pub key: SigningKey,
    /// The operator's own HTTPS origin + well-known path, e.g.
    /// `"https://mycompany.com/.well-known/http-message-signatures-directory"`. webfold does not
    /// serve this itself — the operator publishes it on infrastructure they control, per the Web
    /// Bot Auth model of key discovery via the request's own claimed origin.
    pub key_directory_url: String,
}

#[derive(Debug, Clone)]
pub struct BotIdentityConfig {
    bot_name: String,
    operator_contact_url: String,
    /// Whether robots.txt compliance is mandatory for requests made under this identity.
    /// Defaults to `true` — Lightpanda defaults its equivalent (`--obey-robots`) to *off*; this
    /// mode inverts that default deliberately, since claiming to be an honest, auditable bot
    /// while ignoring a site's stated crawl policy undercuts the point of the mode. Set `false`
    /// only when there's a real reason robots.txt doesn't apply (e.g. an explicit agreement with
    /// the target site that supersedes it) — not as a convenience default.
    pub obey_robots: bool,
    pub signing: Option<WebBotAuthKey>,
}

impl BotIdentityConfig {
    /// `bot_name` and `operator_contact_url` are validated eagerly, not deferred to
    /// request-time — a config that can't build a valid UA shouldn't exist at all rather than
    /// fail later on the first fetch.
    pub fn new(
        bot_name: impl Into<String>,
        operator_contact_url: impl Into<String>,
    ) -> Result<Self, InvalidBotName> {
        let bot_name = bot_name.into();
        validate_bot_name(&bot_name)?;
        let operator_contact_url = operator_contact_url.into();
        if operator_contact_url.is_empty() {
            return Err(InvalidBotName::Empty);
        }
        Ok(Self {
            bot_name,
            operator_contact_url,
            obey_robots: true,
            signing: None,
        })
    }

    pub fn with_signing(mut self, signing: WebBotAuthKey) -> Self {
        self.signing = Some(signing);
        self
    }

    /// The literal `User-Agent` header value: `"<bot_name> (+<contact_url>)"`. Mirrors the
    /// convention already in use by Googlebot/GPTBot/ClaudeBot — an operator-contact URL is
    /// mandatory here (see `new`), not left to the caller to remember to add.
    pub fn user_agent(&self) -> String {
        format!("{} (+{})", self.bot_name, self.operator_contact_url)
    }

    /// `Some` iff a `StealthConfig` has any flag enabled — the two identities are mutually
    /// exclusive: claiming to be an honest, auditable bot while also running canvas/WebGL/TLS
    /// impersonation is a contradiction, not a combinable pair of settings. Call this at
    /// construction time (see `BrowserConfig` in `headless.rs`), not lazily at fetch time.
    pub fn check_not_also_stealth(&self, stealth: &StealthConfig) -> Result<(), &'static str> {
        if stealth.is_enabled() {
            return Err(
                "BotIdentityConfig and an enabled StealthConfig cannot both be set on the same \
                 request path: a request claiming to honestly identify as a bot must not also \
                 run browser-impersonation spoofing. Disable one or the other.",
            );
        }
        Ok(())
    }

    /// Web Bot Auth headers for this request, if `signing` is configured. `authority` is the
    /// target request's Host (e.g. `"example.com"`); `now_unix` is the current Unix timestamp.
    /// Returns `None` (not an error) when `signing` is unset — UA-only identity is a supported,
    /// honest configuration, just an unverifiable one.
    pub fn sign(&self, authority: &str, now_unix: u64) -> Option<SignedHeaders> {
        let signing = self.signing.as_ref()?;
        Some(sign_request(
            &signing.key,
            authority,
            &signing.key_directory_url,
            now_unix,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_mozilla_case_insensitively() {
        assert_eq!(validate_bot_name("MyBot/1.0"), Ok(()));
        assert_eq!(
            validate_bot_name("Mozilla/5.0 (compatible; MyBot/1.0)"),
            Err(InvalidBotName::ContainsMozilla)
        );
        assert_eq!(
            validate_bot_name("MOZILLA-lookalike"),
            Err(InvalidBotName::ContainsMozilla)
        );
        assert_eq!(
            validate_bot_name("mozillabot"),
            Err(InvalidBotName::ContainsMozilla)
        );
    }

    #[test]
    fn rejects_non_printable_and_empty() {
        assert_eq!(
            validate_bot_name("Bot\x01/1.0"),
            Err(InvalidBotName::NonPrintable)
        );
        assert_eq!(validate_bot_name(""), Err(InvalidBotName::Empty));
    }

    #[test]
    fn user_agent_bakes_in_contact_url() {
        let cfg = BotIdentityConfig::new("MyCompanyBot/1.0", "https://mycompany.com/bots").unwrap();
        assert_eq!(
            cfg.user_agent(),
            "MyCompanyBot/1.0 (+https://mycompany.com/bots)"
        );
    }

    #[test]
    fn obey_robots_defaults_true() {
        let cfg = BotIdentityConfig::new("MyCompanyBot/1.0", "https://mycompany.com/bots").unwrap();
        assert!(cfg.obey_robots);
    }

    #[test]
    fn mutually_exclusive_with_enabled_stealth() {
        let cfg = BotIdentityConfig::new("MyCompanyBot/1.0", "https://mycompany.com/bots").unwrap();
        let mut stealth = StealthConfig::new();
        assert!(
            cfg.check_not_also_stealth(&stealth).is_ok(),
            "empty stealth config is fine"
        );
        stealth.enable_all();
        assert!(
            cfg.check_not_also_stealth(&stealth).is_err(),
            "enabled stealth must conflict"
        );
    }

    #[test]
    fn sign_is_none_without_a_key() {
        let cfg = BotIdentityConfig::new("MyCompanyBot/1.0", "https://mycompany.com/bots").unwrap();
        assert!(cfg.sign("example.com", 1_700_000_000).is_none());
    }

    #[test]
    fn sign_is_some_with_a_key() {
        let cfg = BotIdentityConfig::new("MyCompanyBot/1.0", "https://mycompany.com/bots")
            .unwrap()
            .with_signing(WebBotAuthKey {
                key: SigningKey::from_seed([3u8; 32]),
                key_directory_url:
                    "https://mycompany.com/.well-known/http-message-signatures-directory".into(),
            });
        assert!(cfg.sign("example.com", 1_700_000_000).is_some());
    }
}
