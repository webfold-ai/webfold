//! The in-guest side: the agent that runs as (or under) PID 1 in the micro-VM.
//!
//! It depends on `computer-display::x11` and `computer-display` only, so it builds as a small static binary:
//! `cargo build --release -p computer-microvm --no-default-features --bin computer-guest-agent
//! --target x86_64-unknown-linux-musl`.

pub mod agent;
pub mod config;
pub mod exec;
pub mod init;

pub use agent::{only_loopback, Agent, AgentError, AgentOptions};
pub use config::{ExitMode, GuestConfig, BLOCK_LEN};
