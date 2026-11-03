#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Hostile guests: every limit trips with the right error, every capability the profile does not
//! grant is absent, and malformed or oversized modules are refused before anything runs.

mod common;

use common::*;
use computer_exec::{CancelReason, ExecBackend, ExecEventBody, ExecRequest};
use computer_exec::wasm::engine::digest_of;
use computer_exec::wasm::Profile;
use std::time::{Duration, Instant};

fn exit_of(ev: &[computer_exec::ExecEvent]) -> Option<i32> {
    match terminal(ev) {
        ExecEventBody::Exit { code, .. } => code,
        _ => None,
    }
}

fn error_of(ev: &[computer_exec::ExecEvent]) -> Option<String> {
    match terminal(ev) {
        ExecEventBody::Error { code } => Some(code),
        _ => None,
    }
}

#[test]
fn an_infinite_loop_is_stopped_by_the_deadline_promptly() {
    let b = backend_with(engine_cfg(), vec![]);
    let d = b.engine().put(&wasm(SPIN)).unwrap();
    let t = Instant::now();
    let ev = run_req(&b, ExecRequest::new(&[d.as_str()]).with_timeout_ms(300)).unwrap();
    assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
    assert_eq!(
        terminal(&ev),
        ExecEventBody::Cancelled {
            reason: CancelReason::Timeout
        }
    );
}

#[test]
fn fuel_exhaustion_is_a_cpu_limit_not_a_timeout() {
    let mut cfg = engine_cfg();
    cfg.fuel_per_cpu_second = 1_000_000;
    let b = backend_with(cfg, vec![]);
    let d = b.engine().put(&wasm(SPIN)).unwrap();
    let mut r = ExecRequest::new(&[d.as_str()]).with_timeout_ms(60_000);
    r.limits.cpu_seconds = Some(1);
    let ev = run_req(&b, r).unwrap();
    assert_eq!(
        error_of(&ev).as_deref(),
        Some("limit_cpu"),
        "{:?}",
        terminal(&ev)
    );
}

#[test]
fn a_memory_bomb_is_refused_by_the_limiter_and_reported_as_memory() {
    let b = backend_with(engine_cfg(), vec![]);
    let d = b.engine().put(&wasm(HOG)).unwrap();
    let mut r = ExecRequest::new(&[d.as_str()]).with_timeout_ms(20_000);
    r.limits.memory_mib = Some(16);
    let ev = run_req(&b, r).unwrap();
    assert_eq!(
        error_of(&ev).as_deref(),
        Some("limit_memory"),
        "{:?}",
        terminal(&ev)
    );
}

#[test]
fn a_module_declaring_more_memory_than_the_limit_never_runs() {
    let b = backend_with(engine_cfg(), vec![]);
    // 16385 pages is 1 GiB, far above the 64 MiB slot size of the test engine. The pooling
    // allocator refuses it at compile time, which is the strongest refusal: the module is never
    // run. If a future wasmtime accepts it, the run must still end as a memory limit.
    let bytes = wasm(r#"(module (memory 16385) (func (export "_start")))"#);
    match b.engine().put(&bytes) {
        Err(e) => assert_eq!(e.code(), "artifact", "{e}"),
        Ok(d) => {
            let mut r = ExecRequest::new(&[d.as_str()]);
            r.limits.memory_mib = Some(16);
            let ev = run_req(&b, r).unwrap();
            assert_eq!(
                error_of(&ev).as_deref(),
                Some("limit_memory"),
                "{:?}",
                terminal(&ev)
            );
        }
    }
}

#[test]
fn unbounded_recursion_is_a_stack_limit() {
    let b = backend_with(engine_cfg(), vec![]);
    let d = b.engine().put(&wasm(RECURSE)).unwrap();
    let ev = run_req(&b, ExecRequest::new(&[d.as_str()])).unwrap();
    assert_eq!(
        error_of(&ev).as_deref(),
        Some("limit_stack"),
        "{:?}",
        terminal(&ev)
    );
}

#[test]
fn huge_output_is_cut_at_the_cap_and_the_guest_is_stopped() {
    let b = backend_with(engine_cfg(), vec![]);
    let d = b.engine().put(&wasm(FLOOD)).unwrap();
    let log = computer_exec::EventLog::new(computer_exec::LogConfig {
        max_output_bytes: 64 * 1024,
        retain_bytes: 8 << 20,
    });
    let ctx = computer_exec::ExecContext {
        tenant: "t".into(),
        exec_id: computer_exec::ExecId::random().unwrap(),
        token_id: "tok".into(),
        computer: None,
        epoch: 0,
    };
    let h = b
        .start(&ctx, ExecRequest::new(&[d.as_str()]), log.clone())
        .unwrap();
    assert!(h.wait(Duration::from_secs(10)), "guest was not stopped");
    let ev = log.read_from(0, 100_000).events;
    let out: u64 = ev
        .iter()
        .filter_map(|e| match &e.body {
            ExecEventBody::Stdout { data } => Some(data.len() as u64),
            _ => None,
        })
        .sum();
    assert!(out <= 64 * 1024, "{out} bytes");
    assert_eq!(
        terminal(&ev),
        ExecEventBody::Cancelled {
            reason: CancelReason::OutputLimit
        }
    );
}

#[test]
fn a_guest_gets_no_host_file_without_a_preopen() {
    let b = backend_with(engine_cfg(), vec![]);
    let d = b.engine().put(&wasm(OPEN_HOST_FILE)).unwrap();
    let ev = run_req(&b, ExecRequest::new(&[d.as_str()])).unwrap();
    // WASI errno 8 is EBADF: descriptor 3 is not a preopen, so there is no directory to open from.
    assert_eq!(exit_of(&ev), Some(8), "{:?}", terminal(&ev));
}

#[test]
fn the_host_environment_is_not_inherited() {
    std::env::set_var("COMPUTER_WASM_TEST_HOST_SECRET", "must-not-leak");
    let b = backend_with(engine_cfg(), vec![]);
    let d = b.engine().put(&wasm(ENV_COUNT)).unwrap();
    let ev = run_req(&b, ExecRequest::new(&[d.as_str()])).unwrap();
    assert_eq!(
        exit_of(&ev),
        Some(0),
        "host environment visible: {:?}",
        terminal(&ev)
    );
}

#[test]
fn only_the_environment_the_request_names_is_passed() {
    let b = backend_with(engine_cfg(), vec![]);
    let d = b.engine().put(&wasm(ENV_COUNT)).unwrap();
    let mut r = ExecRequest::new(&[d.as_str()]);
    r.env.insert("MODE".into(), "x".into());
    r.env.insert("LANG_HINT".into(), "y".into());
    let ev = run_req(&b, r).unwrap();
    assert_eq!(exit_of(&ev), Some(2));
}

#[test]
fn a_socket_import_is_refused_before_anything_is_instantiated() {
    let b = backend_with(engine_cfg(), vec![]);
    let d = b
        .engine()
        .put(&wasm(
            r#"(module
          (import "wasi_snapshot_preview1" "sock_accept" (func (param i32 i32) (result i32)))
          (memory 1) (func (export "_start")))"#,
        ))
        .unwrap();
    let log = computer_exec::EventLog::new(computer_exec::LogConfig::default());
    let ctx = computer_exec::ExecContext {
        tenant: "t".into(),
        exec_id: computer_exec::ExecId::random().unwrap(),
        token_id: "tok".into(),
        computer: None,
        epoch: 0,
    };
    let err = b
        .start(&ctx, ExecRequest::new(&[d.as_str()]), log.clone())
        .err()
        .unwrap();
    assert_eq!(err.code(), "artifact");
    assert_eq!(log.stats().next_seq, 0, "a refused module emits nothing");
}

#[test]
fn an_unknown_import_module_is_refused() {
    let b = backend_with(engine_cfg(), vec![]);
    let d = b
        .engine()
        .put(&wasm(
            r#"(module (import "env" "f" (func)) (memory 1) (func (export "_start")))"#,
        ))
        .unwrap();
    let e = run_req(&b, ExecRequest::new(&[d.as_str()])).err().unwrap();
    assert!(e.to_string().contains("env.f"), "{e}");
}

#[test]
fn a_module_without_start_is_refused() {
    let b = backend_with(engine_cfg(), vec![]);
    let d = b.engine().put(&wasm("(module (memory 1))")).unwrap();
    assert_eq!(
        run_req(&b, ExecRequest::new(&[d.as_str()]))
            .err()
            .unwrap()
            .code(),
        "artifact"
    );
}

#[test]
fn malformed_bytes_are_not_a_module() {
    let b = backend_with(engine_cfg(), vec![]);
    assert!(b.engine().put(&[0, 1, 2, 3]).is_err());
    assert!(b
        .engine()
        .put(b"\0asm\x01\0\0\0garbage that is not a section")
        .is_err());
}

#[test]
fn an_oversized_module_is_refused_before_it_is_compiled() {
    let mut cfg = engine_cfg();
    cfg.max_module_bytes = 1024;
    let b = backend_with(cfg, vec![]);
    // A valid module padded with a custom section past the cap.
    let mut bytes = wasm("(module)");
    bytes.push(0);
    bytes.push(0xff);
    bytes.push(0x0f);
    bytes.extend(std::iter::repeat_n(0u8, 2048));
    assert!(bytes.len() > 1024);
    let before = b.engine().compiles();
    assert!(b.engine().put(&bytes).is_err());
    assert_eq!(
        b.engine().compiles(),
        before,
        "compiled before the size check"
    );
}

#[test]
fn an_unknown_or_tampered_digest_is_not_run() {
    let b = backend_with(engine_cfg(), vec![]);
    let unknown = format!("sha256:{}", "0".repeat(64));
    assert_eq!(
        run_req(&b, ExecRequest::new(&[unknown.as_str()]))
            .err()
            .unwrap()
            .code(),
        "artifact"
    );
    let shell = ExecRequest::new(&["/bin/sh", "-c", "id"]);
    assert_eq!(run_req(&b, shell).err().unwrap().code(), "artifact");
}

#[test]
fn an_artifact_whose_bytes_do_not_match_its_name_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let good = wasm(&exit_wat(3));
    let name = digest_of(&good);
    let other = wasm(&exit_wat(4));
    std::fs::write(dir.path().join(format!("{name}.wasm")), &other).unwrap();
    let mut cfg = engine_cfg();
    cfg.artifact_dir = Some(dir.path().to_path_buf());
    let b = backend_with(cfg, vec![]);
    let r = ExecRequest::new(&[&format!("sha256:{name}")]);
    let e = run_req(&b, r).err().unwrap();
    assert!(e.to_string().contains("digest"), "{e}");
    assert_eq!(b.engine().compiles(), 0, "tampered bytes were compiled");
}

#[test]
fn a_content_addressed_artifact_on_disk_runs_once_then_is_cached() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = wasm(&exit_wat(5));
    let name = digest_of(&bytes);
    std::fs::write(dir.path().join(format!("{name}.wasm")), &bytes).unwrap();
    let mut cfg = engine_cfg();
    cfg.artifact_dir = Some(dir.path().to_path_buf());
    let b = backend_with(cfg, vec![]);
    let r = || ExecRequest::new(&[&format!("sha256:{name}")]);
    assert_eq!(exit_of(&run_req(&b, r()).unwrap()), Some(5));
    assert_eq!(exit_of(&run_req(&b, r()).unwrap()), Some(5));
    assert_eq!(b.engine().compiles(), 1, "the second run recompiled");
}

#[test]
fn an_unknown_profile_is_refused_and_a_profile_cannot_be_widened_by_the_request() {
    let b = backend_with(engine_cfg(), vec![Profile::none("quiet")]);
    let d = b.engine().put(&wasm(OPEN_HOST_FILE)).unwrap();
    let mut r = ExecRequest::new(&[d.as_str()]);
    r.profile = Some("root".into());
    assert_eq!(run_req(&b, r).err().unwrap().code(), "invalid_request");
    let mut r = ExecRequest::new(&[d.as_str()]);
    r.limits.memory_mib = Some(10_000);
    assert_eq!(run_req(&b, r).err().unwrap().code(), "unsupported");
}

#[test]
fn the_guest_cannot_fetch_without_an_egress_grant() {
    let b = backend_with(engine_cfg(), vec![]);
    let d = b
        .engine()
        .put(&wasm(&fetch_wat("http://api.example.com/")))
        .unwrap();
    // The fetch import is not granted, so the module is refused before it runs.
    assert_eq!(
        run_req(&b, ExecRequest::new(&[d.as_str()]))
            .err()
            .unwrap()
            .code(),
        "artifact"
    );
}

#[test]
fn an_exec_that_ignores_the_stop_signal_is_still_ended_by_the_deadline() {
    let b = backend_with(engine_cfg(), vec![]);
    let d = b.engine().put(&wasm(FLOOD)).unwrap();
    let t = Instant::now();
    let ev = run_req(&b, ExecRequest::new(&[d.as_str()]).with_timeout_ms(300)).unwrap();
    assert!(t.elapsed() < Duration::from_secs(5));
    assert!(matches!(terminal(&ev), ExecEventBody::Cancelled { .. }));
}

#[test]
fn a_wasi_module_that_does_not_export_memory_is_refused_before_it_runs() {
    let b = backend_with(engine_cfg(), vec![]);
    let d = b
        .engine()
        .put(&wasm(
            r#"(module
          (import "wasi_snapshot_preview1" "proc_exit" (func (param i32)))
          (func (export "_start") (call 0 (i32.const 0))))"#,
        ))
        .unwrap();
    let log = computer_exec::EventLog::new(computer_exec::LogConfig::default());
    let ctx = computer_exec::ExecContext {
        tenant: "t".into(),
        exec_id: computer_exec::ExecId::random().unwrap(),
        token_id: "tok".into(),
        computer: None,
        epoch: 0,
    };
    let err = b
        .start(&ctx, ExecRequest::new(&[d.as_str()]), log.clone())
        .err()
        .unwrap();
    assert_eq!(err.code(), "artifact");
    assert_eq!(log.stats().next_seq, 0);
}
