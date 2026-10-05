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

pub mod policy;

#[cfg(feature = "osint")]
pub mod osint;

#[cfg(feature = "tor")]
pub mod transport;

/// Which capability a request is asking for. A build cannot serve a
/// capability whose feature is off — the module simply does not exist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    Osint,
    Tor,
    ScanRaw,
    Sandbox,
    Headless,
}

impl Capability {
    /// The cargo feature that must be on for this capability to exist.
    pub const fn feature(self) -> &'static str {
        match self {
            Self::Osint => "osint",
            Self::Tor => "tor",
            Self::ScanRaw => "scan-raw",
            Self::Sandbox => "sandbox",
            Self::Headless => "headless",
        }
    }

    /// Compile-time truth for this build. Entitlement is a second,
    /// independent gate applied at request time by the SaaS image; this
    /// one only says whether the code was compiled at all.
    pub const fn compiled_in(self) -> bool {
        cfg!(feature = "osint") && matches!(self, Self::Osint)
            || cfg!(feature = "tor") && matches!(self, Self::Tor)
            || cfg!(feature = "scan-raw") && matches!(self, Self::ScanRaw)
            || cfg!(feature = "sandbox") && matches!(self, Self::Sandbox)
            || cfg!(feature = "headless") && matches!(self, Self::Headless)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_capability_is_compiled_in_by_default() {
        // default = ["ee"] only. Every capability is off, so an OSS build
        // cannot reach any privileged path even by accident.
        if cfg!(all(feature = "ee", not(feature = "osint"))) {
            assert!(!Capability::Osint.compiled_in());
            assert!(!Capability::Tor.compiled_in());
            assert!(!Capability::ScanRaw.compiled_in());
            assert!(!Capability::Sandbox.compiled_in());
            assert!(!Capability::Headless.compiled_in());
        }
    }

    #[test]
    fn feature_name_is_the_gate_name() {
        assert_eq!(Capability::ScanRaw.feature(), "scan-raw");
        assert_eq!(Capability::Osint.feature(), "osint");
    }
}