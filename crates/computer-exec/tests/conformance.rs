#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The shared exec conformance suite, run against the WASM tier with real WAT guests.

mod common;

use common::*;
use computer_exec::conformance::Fixtures;
use computer_exec::ExecRequest;
use std::collections::HashMap;

/// The guests' digests, computed once from their bytes.
pub struct WasmFixtures {
    echo: String,
    mixed: String,
    spin: String,
    flood: String,
    hog: String,
    probe: String,
    exit: HashMap<i32, String>,
}

impl WasmFixtures {
    fn new() -> Self {
        let mut exit = HashMap::new();
        for c in [0, 1, 7, 42] {
            exit.insert(c, reference(&wasm(&exit_wat(c))));
        }
        Self {
            echo: reference(&wasm(ECHO)),
            mixed: reference(&wasm(MIXED)),
            spin: reference(&wasm(SPIN)),
            flood: reference(&wasm(FLOOD)),
            hog: reference(&wasm(HOG)),
            probe: reference(&wasm(PROBE)),
            exit,
        }
    }
}

impl Fixtures for WasmFixtures {
    fn echo(&self, input: &[u8]) -> Option<ExecRequest> {
        Some(ExecRequest::new(&[self.echo.as_str()]).with_stdin(input))
    }
    fn exit_code(&self, code: i32) -> Option<ExecRequest> {
        Some(ExecRequest::new(&[self.exit.get(&code)?.as_str()]))
    }
    fn mixed(&self) -> Option<ExecRequest> {
        Some(ExecRequest::new(&[self.mixed.as_str()]))
    }
    fn spin(&self) -> Option<ExecRequest> {
        Some(ExecRequest::new(&[self.spin.as_str()]))
    }
    fn flood(&self) -> Option<ExecRequest> {
        Some(ExecRequest::new(&[self.flood.as_str()]))
    }
    fn memory_hog(&self, limit_mib: u32) -> Option<ExecRequest> {
        let mut r = ExecRequest::new(&[self.hog.as_str()]);
        r.limits.memory_mib = Some(limit_mib);
        Some(r)
    }
    fn state_probe(&self, _tag: &str) -> Option<ExecRequest> {
        Some(ExecRequest::new(&[self.probe.as_str()]))
    }
}

/// Every guest the fixtures name, registered in a fresh backend's engine.
fn backend() -> computer_exec::wasm::WasmBackend {
    let b = backend_with(engine_cfg(), vec![]);
    for bytes in [
        wasm(ECHO),
        wasm(MIXED),
        wasm(SPIN),
        wasm(FLOOD),
        wasm(HOG),
        wasm(PROBE),
        wasm(&exit_wat(0)),
        wasm(&exit_wat(1)),
        wasm(&exit_wat(7)),
        wasm(&exit_wat(42)),
    ] {
        b.engine().put(&bytes).expect("registers");
    }
    b
}

computer_exec::exec_conformance!(backend(), WasmFixtures::new());

#[test]
fn the_tier_declares_what_it_is() {
    let b = backend();
    let caps = computer_exec::ExecBackend::caps(&b);
    assert_eq!(caps.tier, "wasm");
    assert!(!caps.display && !caps.pause && !caps.cwd);
    assert!(caps.fresh_state_per_exec);
    assert_eq!(
        caps.limit_ceilings.pids, None,
        "pids are not enforced by this tier"
    );
    assert_eq!(
        caps.limit_ceilings.file_size_mib, None,
        "file size is not enforced by this tier"
    );
}
