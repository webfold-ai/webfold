//! The Computer gateway: an HTTP/WebSocket service in front of `computer-session`.
//!
//! ```text
//!  browser (noVNC) ──wss──▶ platform proxy ──(tenant header)──▶ computer-gateway
//!                                                                   │
//!        REST: create / status / delete / tokens / takeover / handback / audit
//!        WS:   /v1/computers/{id}/stream?token=…  (RFB in binary frames)
//!                                                                   ▼
//!                                       computer-session (arbiter + injector + audit)
//!                                          │                     │
//!                                   computer-display            computer-display::x11 ── Xvfb
//! ```
//!
//! The gateway authenticates **before** it bridges: the RFB security type is "None" because by the
//! time bytes reach the RFB code the connection has passed the peer, tenant, Origin, token and limit
//! checks in [`app`] and [`stream`].
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(feature = "a11y")]
pub mod a11y;
pub mod app;
pub mod audit;
pub mod backends;
pub mod config;
pub mod exec;
pub mod limits;
pub mod metrics;
pub mod mobile;
pub mod revocations;
pub mod server;
pub mod settings;
pub mod stream;
pub mod viewport;

pub use app::{router, AppState, Peer};
pub use config::{GatewayConfig, WorkloadPreset};
