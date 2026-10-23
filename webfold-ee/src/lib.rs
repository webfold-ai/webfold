//! Enterprise Edition for webfold.
//!
//! The core (webfold + this crate) is GPL-3.0-or-later WITH the apeiron
//! exception. This crate is core *capability* — the OSINT face and the
//! privileged transports — gated by cargo features at build time, and
//! entitlement-gated a second time by the SaaS image at deploy time
//! (docs/EE-SCOPE.md §0.3). Neither gate alone is sufficient.
//!
//! The collection doctrine in docs/EE-SCOPE.md §3 is code, not prose: the
//! types below are the refusal points, and each has a test that goes red
//! when the rule is removed.

#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used)]

pub mod corpus;
pub mod policy;

#[cfg(feature = "osint")]
pub mod osint;

#[cfg(feature = "osint")]
pub mod mcp_osint;

#[cfg(feature = "osint")]
pub mod cli_osint;

#[cfg(feature = "tor")]
pub mod transport;

/// Which capability a request is asking for. A build cannot serve a
/// capability whose feature is off — the module simply does not exist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    /// The OSINT face: ip, phone, username, sites, calibrate. Moved here
    /// from webfold/src/osint so the doctrine that constrains it ships with
    /// the code that collects.
    Osint,
    /// Tor transport. Moved here from webfold/src/fetch_tor.rs.
    Tor,
}

impl Capability {
    /// The cargo feature that must be on for this capability to exist.
    pub const fn feature(self) -> &'static str {
        match self {
            Self::Osint => "osint",
            Self::Tor => "tor",
        }
    }

    /// Compile-time truth for this build. Entitlement is a second,
    /// independent gate applied at request time by the SaaS image; this
    /// one only says whether the code was compiled at all.
    pub const fn compiled_in(self) -> bool {
        (cfg!(feature = "osint") && matches!(self, Self::Osint))
            || (cfg!(feature = "tor") && matches!(self, Self::Tor))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_capability_is_compiled_in_by_default() {
        // default = ["ee"] only. Every capability is off, so an OSS build
        // cannot reach any privileged path even by accident. `scan`,
        // `scan-raw`, `sandbox`, `headless` and `cdp` are NOT here and
        // never were: they are core capabilities and stay in webfold.
        if cfg!(all(feature = "ee", not(feature = "osint"))) {
            assert!(!Capability::Osint.compiled_in());
            assert!(!Capability::Tor.compiled_in());
        }
    }

    #[test]
    fn feature_name_is_the_gate_name() {
        assert_eq!(Capability::Osint.feature(), "osint");
        assert_eq!(Capability::Tor.feature(), "tor");
    }
}