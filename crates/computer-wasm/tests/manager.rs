#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The WASM tier under the shared manager: audit, idempotency and the watchdog all apply unchanged.

mod common;

use common::*;
use computer_exec::audit::{verify_chain, AuditBody, MemoryAudit};
use computer_exec::{Admit, AuditDetail, Auditor, ExecManager, ExecRequest, ManagerConfig};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn an_exec_through_the_manager_is_audited_by_hash_and_the_chain_verifies() {
    let b = backend_with(engine_cfg(), vec![]);
    let d = b.engine().put(&wasm(ECHO)).unwrap();
    let sink = MemoryAudit::new();
    let auditor = Arc::new(Auditor::new(
        "wasm-test",
        Box::new(sink.clone()),
        AuditDetail::Hash,
    ));
    let m = ExecManager::new(Arc::new(b), auditor, ManagerConfig::default());
    let who = Admit {
        tenant: "acme".into(),
        token_id: "tok1".into(),
        computer: None,
        epoch: 0,
    };
    let s = m
        .submit(
            &who,
            ExecRequest::new(&[d.as_str()]).with_stdin("secret-program-input"),
        )
        .unwrap();
    let v = m.get("acme", &s.exec_id).unwrap();
    v.log.wait_done(Duration::from_secs(10)).expect("finished");
    for _ in 0..200 {
        if sink.records().len() >= 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let recs = sink.records();
    assert_eq!(recs.len(), 2);
    verify_chain("wasm-test", &recs).unwrap();
    match &recs[0].body {
        AuditBody::ExecStarted {
            tier, stdin_len, ..
        } => {
            assert_eq!(tier, "wasm");
            assert_eq!(*stdin_len, "secret-program-input".len() as u64);
        }
        other => panic!("{other:?}"),
    }
    let text = serde_json::to_string(&recs).unwrap();
    assert!(
        !text.contains("secret-program-input"),
        "stdin content was audited"
    );
    assert!(
        !text.contains(&d),
        "the program reference was audited verbatim"
    );
}
