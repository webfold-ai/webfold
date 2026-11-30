#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The manager over the reference backend: admission, idempotency, tenant boundary, audit, watchdog.

use computer_exec::audit::{verify_chain, AuditBody, MemoryAudit};
use computer_exec::sim::{Flaws, SimBackend};
use computer_exec::{
    Admit, AuditDetail, Auditor, CancelReason, ExecError, ExecEventBody, ExecId, ExecManager,
    ExecRequest, ManagerConfig,
};
use std::sync::Arc;
use std::time::Duration;

fn who(t: &str) -> Admit {
    Admit {
        tenant: t.into(),
        token_id: "tok1".into(),
        computer: None,
        epoch: 0,
    }
}

fn mgr_with(flaws: Flaws, cfg: ManagerConfig) -> (ExecManager, MemoryAudit) {
    let sink = MemoryAudit::new();
    let auditor = Arc::new(Auditor::new(
        "test",
        Box::new(sink.clone()),
        AuditDetail::Hash,
    ));
    (
        ExecManager::new(Arc::new(SimBackend::with_flaws(flaws)), auditor, cfg),
        sink,
    )
}

fn mgr() -> (ExecManager, MemoryAudit) {
    mgr_with(Flaws::default(), ManagerConfig::default())
}

fn run_to_end(m: &ExecManager, t: &str, id: &ExecId) -> Vec<computer_exec::ExecEvent> {
    let v = m.get(t, id).unwrap();
    v.log.wait_done(Duration::from_secs(10)).expect("finished");
    v.log.read_from(0, 10_000).events
}

fn settle(sink: &MemoryAudit, n: usize) {
    for _ in 0..200 {
        if sink.records().len() >= n {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn an_exec_runs_and_the_audit_chain_records_start_and_exit_without_content() {
    let (m, sink) = mgr();
    let s = m
        .submit(
            &who("acme"),
            ExecRequest::new(&["/sim/echo"]).with_stdin("top secret code"),
        )
        .unwrap();
    let ev = run_to_end(&m, "acme", &s.exec_id);
    assert!(matches!(
        ev.last().unwrap().body,
        ExecEventBody::Exit { code: Some(0), .. }
    ));
    settle(&sink, 2);
    let recs = sink.records();
    assert_eq!(recs.len(), 2);
    assert!(matches!(
        recs[0].body,
        AuditBody::ExecStarted { stdin_len: 15, .. }
    ));
    assert!(matches!(
        recs[1].body,
        AuditBody::ExecExited {
            code: Some(0),
            stdout_bytes: 15,
            ..
        }
    ));
    verify_chain("test", &recs).unwrap();
    let text = serde_json::to_string(&recs).unwrap();
    assert!(
        !text.contains("top secret"),
        "content must not be audited by default"
    );
}

#[test]
fn another_tenant_cannot_see_or_cancel_an_exec() {
    let (m, _) = mgr();
    let s = m
        .submit(&who("a"), ExecRequest::new(&["/sim/spin"]))
        .unwrap();
    assert_eq!(m.get("b", &s.exec_id).err(), Some(ExecError::NotFound));
    assert_eq!(
        m.cancel("b", &s.exec_id, CancelReason::Client),
        Err(ExecError::NotFound)
    );
    m.cancel("a", &s.exec_id, CancelReason::Client).unwrap();
    let ev = run_to_end(&m, "a", &s.exec_id);
    assert!(matches!(
        ev.last().unwrap().body,
        ExecEventBody::Cancelled {
            reason: CancelReason::Client
        }
    ));
}

#[test]
fn client_ref_is_idempotent_per_tenant_and_conflicts_on_a_different_request() {
    let (m, _) = mgr();
    let mut r = ExecRequest::new(&["/sim/spin"]);
    r.client_ref = Some("job-1".into());
    let a = m.submit(&who("a"), r.clone()).unwrap();
    let again = m.submit(&who("a"), r.clone()).unwrap();
    assert_eq!(again.exec_id, a.exec_id);
    assert!(again.existing && !a.existing);
    let other_tenant = m.submit(&who("b"), r.clone()).unwrap();
    assert_ne!(other_tenant.exec_id, a.exec_id, "the key is per tenant");
    let mut different = r.clone();
    different.stdin = b"x".to_vec();
    assert_eq!(
        m.submit(&who("a"), different).err(),
        Some(ExecError::ClientRefConflict)
    );
    m.shutdown(Duration::from_secs(5));
}

#[test]
fn concurrency_limits_per_tenant_and_in_total_free_up_when_execs_end() {
    let cfg = ManagerConfig {
        max_per_tenant: 2,
        max_total: 3,
        ..ManagerConfig::default()
    };
    let (m, _) = mgr_with(Flaws::default(), cfg);
    let spin = || ExecRequest::new(&["/sim/spin"]);
    let a1 = m.submit(&who("a"), spin()).unwrap();
    let _a2 = m.submit(&who("a"), spin()).unwrap();
    assert!(matches!(
        m.submit(&who("a"), spin()),
        Err(ExecError::Busy(_))
    ));
    let _b1 = m.submit(&who("b"), spin()).unwrap();
    assert!(
        matches!(m.submit(&who("c"), spin()), Err(ExecError::Busy(_))),
        "global cap"
    );
    m.cancel("a", &a1.exec_id, CancelReason::Client).unwrap();
    run_to_end(&m, "a", &a1.exec_id);
    for _ in 0..100 {
        if m.stats().active < 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    m.submit(&who("c"), spin()).unwrap();
    assert!(m.stats().busy >= 2);
    m.shutdown(Duration::from_secs(5));
}

#[test]
fn a_request_the_tier_cannot_honour_is_refused_before_anything_is_audited() {
    let (m, sink) = mgr();
    let mut r = ExecRequest::new(&["/sim/echo"]);
    r.display = true;
    assert!(matches!(
        m.submit(&who("a"), r),
        Err(ExecError::Unsupported(_))
    ));
    let mut r = ExecRequest::new(&["/sim/echo"]);
    r.limits.pids = Some(4);
    assert!(matches!(
        m.submit(&who("a"), r),
        Err(ExecError::Unsupported(_))
    ));
    assert!(matches!(
        m.submit(
            &who("a"),
            ExecRequest::new(&["/sim/echo"]).with_timeout_ms(10_000_000)
        ),
        Err(ExecError::Invalid { .. })
    ));
    assert!(sink.records().is_empty());
}

#[test]
fn an_exec_is_not_started_when_its_audit_cannot_be_written() {
    let (m, sink) = mgr();
    sink.set_failing(true);
    assert_eq!(
        m.submit(&who("a"), ExecRequest::new(&["/sim/echo"])).err(),
        Some(ExecError::AuditUnavailable)
    );
    assert_eq!(m.stats().active, 0);
    assert_eq!(m.stats().started, 0);
    sink.set_failing(false);
    m.submit(&who("a"), ExecRequest::new(&["/sim/echo"]))
        .unwrap();
}

#[test]
fn a_backend_failure_to_start_is_audited_and_frees_the_slot_and_the_client_ref() {
    let (m, sink) = mgr();
    let mut r = ExecRequest::new(&["/nope"]);
    r.client_ref = Some("k".into());
    assert!(matches!(
        m.submit(&who("a"), r.clone()),
        Err(ExecError::Artifact(_))
    ));
    let recs = sink.records();
    assert_eq!(recs.len(), 2);
    assert!(
        matches!(&recs[1].body, AuditBody::ExecExited { error: Some(e), .. } if e == "artifact")
    );
    r.argv = vec!["/sim/echo".into()];
    m.submit(&who("a"), r).unwrap();
}

#[test]
fn paused_and_resumed_events_become_frozen_and_thawed_audit_records() {
    let (m, sink) = mgr();
    let s = m
        .submit(&who("a"), ExecRequest::new(&["/sim/pause"]))
        .unwrap();
    run_to_end(&m, "a", &s.exec_id);
    settle(&sink, 4);
    let kinds: Vec<_> = sink
        .records()
        .iter()
        .map(|r| match r.body {
            AuditBody::ExecStarted { .. } => "started",
            AuditBody::ExecFrozen { epoch: 7 } => "frozen",
            AuditBody::ExecThawed { epoch: 7 } => "thawed",
            AuditBody::ExecExited { .. } => "exited",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["started", "frozen", "thawed", "exited"]);
}

#[test]
fn the_watchdog_forces_an_end_when_a_backend_ignores_cancel_and_timeout() {
    let cfg = ManagerConfig {
        watchdog_grace: Duration::from_millis(300),
        ..ManagerConfig::default()
    };
    let (m, sink) = mgr_with(
        Flaws {
            ignore_cancel: true,
            ignore_timeout: true,
            ..Flaws::default()
        },
        cfg,
    );
    let s = m
        .submit(
            &who("a"),
            ExecRequest::new(&["/sim/spin"]).with_timeout_ms(200),
        )
        .unwrap();
    let ev = run_to_end(&m, "a", &s.exec_id);
    assert!(
        matches!(&ev.last().unwrap().body, ExecEventBody::Error { code } if code == "watchdog")
    );
    assert!(m.stats().watchdog_fired >= 1);
    settle(&sink, 2);
    assert!(
        matches!(&sink.records()[1].body, AuditBody::ExecExited { error: Some(e), .. } if e == "watchdog")
    );
}

#[test]
fn finished_execs_are_retained_then_dropped() {
    let cfg = ManagerConfig {
        retain_finished: 2,
        ..ManagerConfig::default()
    };
    let (m, _) = mgr_with(Flaws::default(), cfg);
    let mut ids = Vec::new();
    for _ in 0..5 {
        let s = m
            .submit(&who("a"), ExecRequest::new(&["/sim/echo"]))
            .unwrap();
        run_to_end(&m, "a", &s.exec_id);
        std::thread::sleep(Duration::from_millis(30));
        ids.push(s.exec_id);
    }
    m.submit(&who("a"), ExecRequest::new(&["/sim/echo"]))
        .unwrap(); // triggers the purge
    assert!(m.get("a", &ids[0]).is_err());
    assert!(m.get("a", &ids[4]).is_ok());
}

#[test]
fn a_hundred_concurrent_execs_each_see_only_their_own_data() {
    let cfg = ManagerConfig {
        max_total: 200,
        max_per_tenant: 200,
        ..ManagerConfig::default()
    };
    let (m, _) = mgr_with(Flaws::default(), cfg);
    let mut hs = Vec::new();
    for i in 0..100 {
        let m = m.clone();
        hs.push(std::thread::spawn(move || {
            let input = format!("tenant-{i}-data").into_bytes();
            let s = m
                .submit(
                    &who(&format!("t{}", i % 7)),
                    ExecRequest::new(&["/sim/echo"]).with_stdin(input.clone()),
                )
                .unwrap();
            let ev = run_to_end(&m, &format!("t{}", i % 7), &s.exec_id);
            let out: Vec<u8> = ev
                .iter()
                .filter_map(|e| match &e.body {
                    ExecEventBody::Stdout { data } => Some(data.clone()),
                    _ => None,
                })
                .flatten()
                .collect();
            assert_eq!(out, input);
        }));
    }
    for h in hs {
        h.join().unwrap();
    }
}
