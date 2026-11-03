//! A private accessibility (AT-SPI2) bus for one sandbox Computer.
//!
//! A Computer's workload has to be observable and drivable through the accessibility tree, but
//! only by that Computer's own agent. [`A11yBus`] starts the three things that make an AT-SPI2
//! desktop (a session bus, `at-spi-bus-launcher` with its accessibility bus, and
//! `at-spi2-registryd`) inside one private `0700` directory, hands out the two addresses, and
//! removes every process and socket again.
//!
//! * The workload gets `DBUS_SESSION_BUS_ADDRESS` ([`A11yBus::workload_env`]). The accessibility bus
//!   address is not exported as `AT_SPI_BUS_ADDRESS` (Qt 6 then skips the session bus and never
//!   registers); the embedder publishes it as the `AT_SPI_BUS` property of the display's root
//!   window, as a desktop session does, and the session bus serves `org.a11y.Bus` as well.
//! * The host-side perception connects to the same accessibility bus **by address**
//!   (`atspi_perception::Perception::connect_address`), never through whatever session bus the
//!   gateway process happens to have.
//! * Two Computers have two buses with different addresses; neither tree is visible from the other.
//!
//! What this isolates, and what it does not, is written down in `docs/desktop/computers/a11y.md`.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod bus;
mod proc;

pub use bus::{
    find_nss_wrapper, reap_stale, A11yBus, A11yConfig, A11yError, ConfigureFn, Teardown,
};
