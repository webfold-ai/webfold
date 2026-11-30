//! The micro-VM tier of sandbox Computers.
//!
//! A `MicroVmBackend` is a `computer_session::ComputerBackend` whose desktops run inside a
//! hardware-virtualised guest: its own kernel, its own Xvfb and workloads, **no network device**
//! unless the operator opts in, reached from the host only over a vsock carrying the typed protocol
//! in [`proto`]. The host keeps the RFB server, so the gateway, noVNC and takeover are unchanged:
//! frames and input cross the vsock; everything else stays where it was.
//!
//! * [`proto`] and [`guest`]: the wire protocol and the in-guest agent (no `host` feature needed).
//! * `host`: the VMM drivers (Firecracker, cloud-hypervisor, Kata) behind [`host::VmmDriver`], the
//!   jailer plan, the guest link, and the backend.
//! * `fake`: a strict fake VMM for tests (`test-support`).
//!
//! See `docs/desktop/computers/microvm.md` for what is enforced and tested, and what is not.
#![deny(unsafe_code)]
#![warn(missing_docs)]

pub mod guest;
pub mod mux;
pub mod proto;
pub mod stream;
mod vsock;

#[cfg(feature = "host")]
pub mod host;

#[cfg(feature = "test-support")]
pub mod fake;
