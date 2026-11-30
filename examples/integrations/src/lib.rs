//! Optional adapters for Webfold integrations whose dependency trees do not belong in the
//! default Webfold package. Enable the `tor` feature to compile the retained Arti adapter; this
//! feature uses the public Arti 0.27 crates. Live network behavior requires separate verification.

/// The public Webfold fetch contract used by adapter modules in this package.
pub mod fetch {
    pub use webfold::fetch::{FetchBackend, FetchOptions, FetchResponse};
}

/// Optional Tor fetch backend. The root Webfold crate does not compile or expose it.
#[cfg(feature = "tor")]
pub mod fetch_tor;
