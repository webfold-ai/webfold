#![allow(dead_code)]

// This is an extraction harness, not an independent model. Charon follows the
// path attributes and translates the actual runtime definitions in core.rs
// and coordinator.rs.
#[path = "../src/acquisition/core.rs"]
mod core;
#[path = "../src/acquisition/coordinator.rs"]
mod coordinator;

pub use core::{action_eligible, reserve_action};
pub use coordinator::{select_strategy, ResponseKind, RuntimeCapability, Strategy};
