#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The suite passes on the correct reference backend and fails, by name, on each deliberate flaw.

use computer_exec::conformance::{run_all, Fixtures, Patience, Verdict};
use computer_exec::sim::{Flaws, SimBackend};
use computer_exec::ExecRequest;
use std::time::Duration;

pub struct SimFixtures;

impl Fixtures for SimFixtures {
    fn echo(&self, input: &[u8]) -> Option<ExecRequest> {
        Some(ExecRequest::new(&["/sim/echo"]).with_stdin(input))
    }
    fn exit_code(&self, code: i32) -> Option<ExecRequest> {
        Some(ExecRequest::new(&["/sim/exit", &code.to_string()]))
    }
    fn mixed(&self) -> Option<ExecRequest> {
        Some(ExecRequest::new(&["/sim/mixed"]))
    }
    fn spin(&self) -> Option<ExecRequest> {
        Some(ExecRequest::new(&["/sim/spin"]))
    }
    fn flood(&self) -> Option<ExecRequest> {
        Some(ExecRequest::new(&["/sim/flood"]))
    }
    fn memory_hog(&self, limit_mib: u32) -> Option<ExecRequest> {
        let mut r = ExecRequest::new(&["/sim/hog"]);
        r.limits.memory_mib = Some(limit_mib);
        Some(r)
    }
    fn state_probe(&self, _tag: &str) -> Option<ExecRequest> {
        Some(ExecRequest::new(&["/sim/probe"]))
    }
}

computer_exec::exec_conformance!(SimBackend::new(), SimFixtures);

fn failing(flaws: Flaws) -> Vec<&'static str> {
    let p = Patience {
        cancel: Duration::from_millis(700),
        finish: Duration::from_millis(1500),
    };
    run_all(&SimBackend::with_flaws(flaws), &SimFixtures, p)
        .into_iter()
        .filter(|(_, r)| r.is_err())
        .map(|(n, _)| n)
        .collect()
}

#[test]
fn every_check_ran_none_skipped_on_the_reference() {
    for (n, r) in run_all(&SimBackend::new(), &SimFixtures, Patience::default()) {
        assert_eq!(r, Ok(Verdict::Pass), "{n}");
    }
}

#[test]
fn the_suite_catches_each_deliberate_flaw() {
    let cases: [(&str, Flaws, &str); 7] = [
        (
            "ignore_cancel",
            Flaws {
                ignore_cancel: true,
                ..Flaws::default()
            },
            "cancellation",
        ),
        (
            "leak_state",
            Flaws {
                leak_state: true,
                ..Flaws::default()
            },
            "no_state_bleed",
        ),
        (
            "skip_validation",
            Flaws {
                skip_validation: true,
                ..Flaws::default()
            },
            "hostile_inputs",
        ),
        (
            "ignore_output_stop",
            Flaws {
                ignore_output_stop: true,
                ..Flaws::default()
            },
            "output_cap",
        ),
        (
            "ignore_timeout",
            Flaws {
                ignore_timeout: true,
                ..Flaws::default()
            },
            "timeout",
        ),
        (
            "corrupt_echo",
            Flaws {
                corrupt_echo: true,
                ..Flaws::default()
            },
            "io_and_exit_codes",
        ),
        (
            "ignore_memory_limit",
            Flaws {
                ignore_memory_limit: true,
                ..Flaws::default()
            },
            "memory_limit",
        ),
    ];
    for (name, flaws, expect) in cases {
        let f = failing(flaws);
        assert!(
            f.contains(&expect),
            "{name}: expected {expect} to fail, failing: {f:?}"
        );
    }
}
