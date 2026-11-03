#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A hundred execs at once, each with its own input, each seeing only its own output, and each
//! ending cleanly. Different tenants, one engine.

mod common;

use common::*;
use computer_exec::{ExecBackend, ExecEventBody, ExecRequest};
use std::sync::Arc;

#[test]
fn one_hundred_parallel_execs_are_isolated() {
    let b = Arc::new(backend_with(engine_cfg(), vec![]));
    let d = b.engine().put(&wasm(ECHO)).unwrap();
    let mut hs = Vec::new();
    for i in 0..100 {
        let b = b.clone();
        let d = d.clone();
        hs.push(std::thread::spawn(move || {
            let input = format!("exec-{i}-{}", "p".repeat(i * 97)).into_bytes();
            let ev = run_req(
                &b,
                ExecRequest::new(&[d.as_str()]).with_stdin(input.clone()),
            )
            .unwrap();
            let out: Vec<u8> = ev
                .iter()
                .filter_map(|e| match &e.body {
                    ExecEventBody::Stdout { data } => Some(data.clone()),
                    _ => None,
                })
                .flatten()
                .collect();
            assert_eq!(out, input, "exec {i} saw someone else's bytes");
            assert!(matches!(
                ev.last().unwrap().body,
                ExecEventBody::Exit { code: Some(0), .. }
            ));
        }));
    }
    for h in hs {
        h.join().unwrap();
    }
    let _ = b.caps();
}
