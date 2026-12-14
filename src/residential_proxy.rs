//! `residential_proxy` — feature-flagged residential rotation resolver.
//!
//! W-2 v2: the W-2 (PR #54) shipped the `ProxyTarget` enum + the
//! `BrowserConfig::target_proxy()` builder, but only `Static` reached
//! the transport. The `Country` and `Zip` variants round-trip but
//! return `None` from `into_static_url()` because the actual
//! residential-rotation engine was feature-gated.
//!
//! This module is the rotation engine. It is gated behind the
//! `residential-proxy` Cargo feature (off by default). When the
//! feature is on, the buyer configures a provider + credentials,
//! and `resolve(target, config)` returns the single static URL the
//! transport can use for a `Country(code)` or `Zip { country, zip }`
//! ProxyTarget — the URL embeds the country/zip as a session
//! parameter the residential provider's edge node interprets.
//!
//! Provider wire-format notes (all three support country/zip via
//! username-suffix or session parameter; the URL formats below
//! are the patterns the buyer wires to their account):
//!
//! - **Bright Data**: `http://user-country-XX:CITY-zip-ZZZZ@zproxy.lum-superproxy.io:22225`
//! - **Oxylabs**:    `http://user-country-XX-...:pwd@pr.oxylabs.io:7777?session=...`
//! - **Smartproxy**: `http://user-zone-XX-country-...:pwd@gate.smartproxy.com:7000`
//!
//! The actual session parameters are provider-specific; this
//! module constructs the wire-format URL and leaves the per-provider
//! parameter encoding to the buyer (or to a follow-up PR that adds
//! per-provider helpers).
//!
//! Honest about scope: this is a *stub*. It builds the URL string;
//! it does not make API calls to the provider to validate the
//! credentials, request a sticky session, or check the IP pool. A
//! real rotation engine lives in a follow-up crate that owns the
//! provider SDKs and the session-lifecycle state machine. The
//! transport sees a single URL per request, exactly as it does
//! today, so the integration with the existing `fetch_via_transport`
//! code is the same one-line change.
//!
//! The minimum viable buyer surface is the `Provider` enum and the
//! `resolve()` function. Wire `ProxyTarget::Country("US")` against
//! `Provider::BrightData { user: "...", password: "..." }` and you
//! get back a URL the transport can use.

#![cfg_attr(
    not(feature = "residential-proxy"),
    doc = "W-2 v2 residential proxy is gated behind the `residential-proxy` Cargo feature."
)]

use std::fmt;

/// Residential proxy provider. The enum is the set of providers the
/// buyer can wire into; the wire-format per provider lives in
/// `url_for()`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Provider {
    /// No provider configured. `resolve()` returns `None`.
    None,
    /// Bright Data (https://brightdata.com). The wire-format is
    /// `http://user-country-XX-zip-ZZZZ:password@zproxy.lum-superproxy.io:22225`.
    BrightData { user: String, password: String },
    /// Oxylabs (https://oxylabs.io). The wire-format is
    /// `http://user:password@pr.oxylabs.io:7777?session=...`.
    Oxylabs { user: String, password: String },
    /// Smartproxy (https://smartproxy.com). The wire-format is
    /// `http://user:password@gate.smartproxy.com:7000`.
    Smartproxy { user: String, password: String },
}

impl Provider {
    /// The provider named by `kind` (`brightdata`, `oxylabs`, `smartproxy`, case-insensitive) with its credentials.
    /// `None` when `kind` is empty or unknown, or a credential is missing: never a half-configured provider.
    pub fn from_parts(kind: &str, user: &str, password: &str) -> Provider {
        let (user, password) = (user.trim().to_string(), password.trim().to_string());
        if user.is_empty() || password.is_empty() {
            return Provider::None;
        }
        match kind.trim().to_ascii_lowercase().as_str() {
            "brightdata" | "bright-data" | "brd" => Provider::BrightData { user, password },
            "oxylabs" => Provider::Oxylabs { user, password },
            "smartproxy" => Provider::Smartproxy { user, password },
            _ => Provider::None,
        }
    }

    /// From `WEBFOLD_RESIDENTIAL_PROVIDER`, `WEBFOLD_RESIDENTIAL_USER` and `WEBFOLD_RESIDENTIAL_PASSWORD` (or
    /// `WEBFOLD_RESIDENTIAL_PASSWORD_FILE`, so the secret need not sit in the environment).
    pub fn from_env() -> Provider {
        let var = |k: &str| std::env::var(k).unwrap_or_default();
        let password = match std::env::var("WEBFOLD_RESIDENTIAL_PASSWORD_FILE") {
            Ok(f) => std::fs::read_to_string(f).unwrap_or_default(),
            Err(_) => var("WEBFOLD_RESIDENTIAL_PASSWORD"),
        };
        Provider::from_parts(
            &var("WEBFOLD_RESIDENTIAL_PROVIDER"),
            &var("WEBFOLD_RESIDENTIAL_USER"),
            &password,
        )
    }
}

/// Country or country+zip geographic targeting. Mirrors
/// `webfold::headless::ProxyTarget`'s shape but lives outside the
/// fetch path so the rotation engine can be tested without touching
/// the transport. The buyer builds one `GeoTarget` per outbound
/// request and passes it to `resolve()` along with the provider.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GeoTarget {
    /// A specific static URL (the `Static` case in `ProxyTarget`).
    Static(String),
    /// ISO 3166-1 alpha-2 country code.
    Country(String),
    /// ISO 3166-1 alpha-2 + postal code (5-digit US, 4-digit AU,
    /// 5-digit DE, etc.).
    Zip { country: String, zip: String },
}

impl GeoTarget {
    /// Construct from a `webfold::headless::ProxyTarget`. This is
    /// the integration point: the buyer's `BrowserConfig::proxy_target`
    /// field is `ProxyTarget`; the rotation engine consumes it
    /// as `GeoTarget`.
    #[cfg(feature = "native")]
    pub fn from_proxy_target(target: &crate::headless::ProxyTarget) -> Self {
        match target {
            crate::headless::ProxyTarget::Static(url) => GeoTarget::Static(url.clone()),
            crate::headless::ProxyTarget::Country(code) => GeoTarget::Country(code.clone()),
            crate::headless::ProxyTarget::Zip { country, zip } => GeoTarget::Zip {
                country: country.clone(),
                zip: zip.clone(),
            },
        }
    }
}

/// Resolve a GeoTarget to a single URL string the transport can use.
/// `Provider::None` returns `None`; the rest construct the per-provider
/// wire-format URL with the country/zip baked in as a session parameter.
///
/// This is the W-2 v2 stub. The real rotation engine (sticky sessions,
/// IP-pool rotation, per-request credentials) lives in a follow-up crate
/// that owns the provider SDKs.
pub fn resolve(target: &GeoTarget, provider: &Provider) -> Option<String> {
    match (target, provider) {
        (GeoTarget::Static(url), _) => Some(url.clone()),
        // the country and ZIP are spliced into the proxy URL's username and query: anything that is not a plain code could
        // add userinfo, a host or a fragment and send the request (and the credentials) somewhere else, so it is refused
        (target, _) if !geo_codes_are_plain(target) => None,
        (_target, Provider::None) => None,
        (target, provider) => Some(build_url(target, provider)),
    }
}

/// Build the per-provider wire-format URL. The country/zip are
/// encoded as session parameters; the actual session lifecycle
/// (sticky / rotating / per-request) is a follow-up wire.
fn build_url(target: &GeoTarget, provider: &Provider) -> String {
    let (user, password, host, port) = match provider {
        Provider::BrightData { user, password } => (
            format!(
                "{user}-country-{}{}",
                country_suffix(target),
                zip_suffix(target)
            ),
            password.clone(),
            "zproxy.lum-superproxy.io".to_string(),
            22225,
        ),
        Provider::Oxylabs { user, password } => (
            format!(
                "{user}-country-{}{}",
                country_suffix(target),
                zip_suffix(target)
            ),
            password.clone(),
            "pr.oxylabs.io".to_string(),
            7777,
        ),
        Provider::Smartproxy { user, password } => (
            format!(
                "{user}-country-{}{}",
                country_suffix(target),
                zip_suffix(target)
            ),
            password.clone(),
            "gate.smartproxy.com".to_string(),
            7000,
        ),
        Provider::None => unreachable!("caller must handle Provider::None"),
    };
    let auth = format!("{user}:{password}");
    let query = geo_query_params(target);
    if query.is_empty() {
        format!("http://{auth}@{host}:{port}")
    } else {
        format!("http://{auth}@{host}:{port}?{query}")
    }
}

/// A country is 2 or 3 ASCII letters; a ZIP or postal code is 1 to 16 ASCII letters, digits, spaces or hyphens. Checked as given,
/// not trimmed: the URL builders use the value as given.
fn geo_codes_are_plain(target: &GeoTarget) -> bool {
    let country = |c: &str| matches!(c.len(), 2 | 3) && c.bytes().all(|b| b.is_ascii_alphabetic());
    let zip = |z: &str| {
        (1..=16).contains(&z.len())
            && z.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b' ' || b == b'-')
    };
    match target {
        GeoTarget::Static(_) => true,
        GeoTarget::Country(c) => country(c),
        GeoTarget::Zip { country: c, zip: z } => country(c) && zip(z),
    }
}

/// The country suffix the provider's edge node parses to pick a
/// residential IP. Format: `us`, `de`, `au`, etc. For `Zip`, the
/// zip is encoded separately.
fn country_suffix(target: &GeoTarget) -> String {
    match target {
        GeoTarget::Static(_) => "all".to_string(),
        GeoTarget::Country(code) | GeoTarget::Zip { country: code, .. } => {
            code.trim().to_ascii_lowercase()
        }
    }
}

/// `-zip-<code>` for a ZIP target, empty otherwise. Not checked against each provider's current docs: the form is the
/// username-suffix pattern Bright Data and Smartproxy document for geo targeting.
fn zip_suffix(target: &GeoTarget) -> String {
    match target {
        GeoTarget::Zip { zip, .. } if !zip.trim().is_empty() => format!("-zip-{}", zip.trim()),
        _ => String::new(),
    }
}

/// Per-provider query string for the geo parameters. The shape is
/// provider-specific; this stub produces a generic `country=XX&zip=ZZZZ`
/// that Oxylabs accepts. Bright Data and Smartproxy use the
/// username-suffix form (no query params); the URL still works but
/// the provider ignores the query string.
fn geo_query_params(target: &GeoTarget) -> String {
    let mut params: Vec<String> = Vec::new();
    match target {
        GeoTarget::Static(_) => {}
        GeoTarget::Country(code) => {
            params.push(format!("country={}", code.to_lowercase()));
        }
        GeoTarget::Zip { country, zip } => {
            params.push(format!("country={}", country.to_lowercase()));
            params.push(format!("zip={zip}"));
        }
    }
    params.join("&")
}

impl fmt::Display for Provider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Provider::None => write!(f, "none"),
            Provider::BrightData { .. } => write!(f, "brightdata"),
            Provider::Oxylabs { .. } => write!(f, "oxylabs"),
            Provider::Smartproxy { .. } => write!(f, "smartproxy"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(feature = "native")]
    use crate::headless::ProxyTarget;

    fn brd() -> Provider {
        Provider::BrightData {
            user: "user".to_string(),
            password: "pass".to_string(),
        }
    }

    fn oxylabs() -> Provider {
        Provider::Oxylabs {
            user: "customer".to_string(),
            password: "secret".to_string(),
        }
    }

    #[test]
    fn none_provider_returns_none_for_country() {
        let target = GeoTarget::Country("US".into());
        assert_eq!(resolve(&target, &Provider::None), None);
    }

    #[test]
    fn none_provider_returns_none_for_zip() {
        let target = GeoTarget::Zip {
            country: "US".into(),
            zip: "10001".into(),
        };
        assert_eq!(resolve(&target, &Provider::None), None);
    }

    #[test]
    fn static_target_passes_through_any_provider() {
        let target = GeoTarget::Static("http://existing-proxy:8080".into());
        assert_eq!(
            resolve(&target, &Provider::None),
            Some("http://existing-proxy:8080".into())
        );
        assert_eq!(
            resolve(&target, &brd()),
            Some("http://existing-proxy:8080".into())
        );
    }

    #[test]
    fn brightdata_country_url_has_country_suffix() {
        let target = GeoTarget::Country("US".into());
        let url = resolve(&target, &brd()).expect("brd + country produces url");
        assert!(
            url.contains("user-country-"),
            "expected user-country- in {url}"
        );
        assert!(url.contains(":pass@"));
        assert!(url.contains("zproxy.lum-superproxy.io:22225"));
    }

    #[test]
    fn oxylabs_country_url_uses_provider_format() {
        let target = GeoTarget::Country("DE".into());
        let url = resolve(&target, &oxylabs()).expect("oxylabs + country produces url");
        assert!(
            url.contains("customer-country-"),
            "expected customer-country- in {url}"
        );
        assert!(url.contains(":secret@"));
        assert!(url.contains("pr.oxylabs.io:7777"));
    }

    #[test]
    fn zip_target_includes_country_and_zip() {
        let target = GeoTarget::Zip {
            country: "US".into(),
            zip: "10001".into(),
        };
        let url = resolve(&target, &brd()).expect("brd + zip produces url");
        assert!(
            url.contains("country="),
            "expected country= query param in {url}"
        );
        assert!(url.contains("zip=10001"), "expected zip=10001 in {url}");
    }

    #[test]
    fn the_country_and_zip_are_in_the_username_not_all() {
        let c = resolve(&GeoTarget::Country("AU".into()), &brd()).unwrap();
        assert!(
            c.contains("user-country-au:")
                || c.contains("user-country-au@")
                || c.contains("user-country-au?"),
            "{c}"
        );
        assert!(
            !c.contains("country-all"),
            "a requested country is not the whole pool: {c}"
        );
        let z = resolve(
            &GeoTarget::Zip {
                country: "US".into(),
                zip: "10001".into(),
            },
            &brd(),
        )
        .unwrap();
        assert!(z.contains("user-country-us-zip-10001:"), "{z}");
    }

    #[test]
    fn a_country_or_zip_that_is_not_a_plain_code_is_refused() {
        for bad in [
            "us@evil.example:80#",
            "u:s",
            "us/",
            "u",
            "usaa",
            "",
            "us\n",
            "u s",
        ] {
            assert_eq!(
                resolve(&GeoTarget::Country(bad.into()), &brd()),
                None,
                "country {bad:?}"
            );
        }
        for bad in [
            "1@evil.example:80#",
            "10001?x=1",
            "",
            "1".repeat(17).as_str(),
            "10001/..",
            "a:b",
        ] {
            let t = GeoTarget::Zip {
                country: "US".into(),
                zip: bad.into(),
            };
            assert_eq!(resolve(&t, &brd()), None, "zip {bad:?}");
        }
        assert_eq!(
            resolve(
                &GeoTarget::Zip {
                    country: "US".into(),
                    zip: "10001".into()
                },
                &brd()
            )
            .is_some(),
            true
        );
        assert_eq!(
            resolve(
                &GeoTarget::Zip {
                    country: "gb".into(),
                    zip: "SW1A 1AA".into()
                },
                &brd()
            )
            .is_some(),
            true
        );
        assert_eq!(
            resolve(
                &GeoTarget::Zip {
                    country: "ca".into(),
                    zip: "K1A-0B1".into()
                },
                &brd()
            )
            .is_some(),
            true
        );
    }

    #[test]
    fn a_provider_needs_a_kind_a_user_and_a_password() {
        assert_eq!(
            Provider::from_parts("brightdata", "u", "p"),
            Provider::BrightData {
                user: "u".into(),
                password: "p".into()
            }
        );
        assert_eq!(
            Provider::from_parts("OXYLABS", " u ", " p "),
            Provider::Oxylabs {
                user: "u".into(),
                password: "p".into()
            }
        );
        for bad in [
            ("", "u", "p"),
            ("nope", "u", "p"),
            ("brightdata", "", "p"),
            ("brightdata", "u", ""),
        ] {
            assert_eq!(
                Provider::from_parts(bad.0, bad.1, bad.2),
                Provider::None,
                "{bad:?}"
            );
        }
    }

    #[cfg(feature = "native")]
    #[test]
    fn from_proxy_target_static() {
        let t = ProxyTarget::Static("http://p:1080".into());
        let g = GeoTarget::from_proxy_target(&t);
        assert_eq!(g, GeoTarget::Static("http://p:1080".into()));
    }

    #[cfg(feature = "native")]
    #[test]
    fn from_proxy_target_country() {
        let t = ProxyTarget::Country("US".into());
        let g = GeoTarget::from_proxy_target(&t);
        assert_eq!(g, GeoTarget::Country("US".into()));
    }

    #[cfg(feature = "native")]
    #[test]
    fn from_proxy_target_zip() {
        let t = ProxyTarget::Zip {
            country: "US".into(),
            zip: "10001".into(),
        };
        let g = GeoTarget::from_proxy_target(&t);
        assert_eq!(
            g,
            GeoTarget::Zip {
                country: "US".into(),
                zip: "10001".into()
            }
        );
    }

    #[test]
    fn provider_display() {
        assert_eq!(Provider::None.to_string(), "none");
        assert_eq!(brd().to_string(), "brightdata");
        assert_eq!(oxylabs().to_string(), "oxylabs");
    }
}
