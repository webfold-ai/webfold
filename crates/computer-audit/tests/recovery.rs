#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Restart behaviour: resume from the durable record, seal what a crash left open, and refuse to
//! continue a record that is shorter than (or contradicts) its external anchors.

mod common;

use common::*;
use computer_audit::{
    is_quarantined, recover_and_seal, recover_directory, verify_files, AuditError, AuditSink,
    FileAnchorSink, FileAuditSink, KeyProvider, RecoveryOutcome, RecoverySetup, VerifyError,
    VerifyOptions, RECOVERY_CLOSE_REASON,
};
use computer_takeover::{Config, Op, State};
use std::sync::Arc;

fn setup(w: &World) -> RecoverySetup {
    RecoverySetup {
        trust: None,
        trusted: w.trusted(),
        key: w.key.clone() as Arc<dyn KeyProvider>,
        cfg: w.cfg(),
        wall: Arc::new(w.wall.clone()),
        takeover: Config::default(),
    }
}

fn recover(w: &World) -> Result<RecoveryOutcome, AuditError> {
    let anchors = FileAnchorSink::open_repairing(&w.anchors()).unwrap().0;
    recover_and_seal(&w.computer, &w.log(), Box::new(anchors), &setup(w))
}

fn strict(w: &World) -> VerifyOptions {
    let mut o = VerifyOptions::new(w.trusted());
    o.require_sealed = true;
    o
}

fn cause(e: AuditError) -> VerifyError {
    match e {
        AuditError::TamperSuspected(t) => t.cause,
        other => panic!("expected TamperSuspected, got {other:?}"),
    }
}

#[test]
fn a_crash_with_the_computer_still_open_is_sealed_on_restart() {
    let w = World::new("c-crash");
    let before = lifetime(&w, 2, false); // took over, handed back... and the process died
    match recover(&w).unwrap() {
        RecoveryOutcome::Sealed {
            appended_events,
            repaired,
            ..
        } => {
            assert_eq!(appended_events, 1);
            assert!(repaired.is_none());
        }
        other => panic!("{other:?}"),
    }
    let r = verify_files(&w.log(), &w.anchors(), &strict(&w)).unwrap();
    assert!(r.sealed);
    let after = FileAuditSink::open(&w.log(), &w.computer)
        .unwrap()
        .read_all()
        .unwrap();
    assert_eq!(&after[..before.len()], &before[..], "recovery only appends");
    let close = after.last().unwrap();
    assert_eq!(
        (close.op, close.to, close.detail.as_str()),
        (Op::Close, State::Closed, RECOVERY_CLOSE_REASON)
    );
    assert!(close.at_ms >= before.last().unwrap().at_ms);
}

#[test]
fn a_crash_in_the_middle_of_a_human_takeover_is_sealed_too() {
    let w = World::new("c-human");
    let mut m = machine(&w.computer);
    let mut a = w.audit();
    use computer_takeover::{AuditHook, Flush, Principal};
    a.flush(&mut m, Flush::Transition).unwrap();
    m.request_takeover(5, &Principal::new("alice").unwrap(), "")
        .unwrap();
    a.flush(&mut m, Flush::Transition).unwrap();
    drop(a);
    let events = FileAuditSink::open(&w.log(), &w.computer)
        .unwrap()
        .read_all()
        .unwrap();
    assert_eq!(events.last().unwrap().to, State::HumanControl);
    recover(&w).unwrap();
    verify_files(&w.log(), &w.anchors(), &strict(&w)).unwrap();
}

#[test]
fn a_torn_final_record_is_repaired_and_reported_then_the_record_is_sealed() {
    let w = World::new("c-torn");
    lifetime(&w, 2, false);
    let mut bytes = std::fs::read(w.log()).unwrap();
    bytes.extend_from_slice(b"{\"seq\":99,\"at_ms\":1,\"op\":\"input_ref");
    std::fs::write(w.log(), &bytes).unwrap();
    match recover(&w).unwrap() {
        RecoveryOutcome::Sealed {
            repaired: Some(rep),
            ..
        } => {
            assert!(rep.report_path.exists());
            assert!(rep.dropped_bytes > 0);
        }
        other => panic!("{other:?}"),
    }
    verify_files(&w.log(), &w.anchors(), &strict(&w)).unwrap();
}

#[test]
fn a_crash_between_the_close_event_and_the_final_anchor_only_needs_the_anchor() {
    let w = World::new("c-nofinal");
    lifetime(&w, 1, true);
    let mut l = lines(&w.anchors());
    l.pop(); // the final anchor never made it
    write_lines(&w.anchors(), &l);
    let log_before = std::fs::read(w.log()).unwrap();
    match recover(&w).unwrap() {
        RecoveryOutcome::Sealed {
            appended_events, ..
        } => assert_eq!(appended_events, 0),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        std::fs::read(w.log()).unwrap(),
        log_before,
        "no event is added to a record that already ends in Close"
    );
    verify_files(&w.log(), &w.anchors(), &strict(&w)).unwrap();
}

#[test]
fn an_already_sealed_record_is_left_exactly_as_it_is() {
    let w = World::new("c-done");
    lifetime(&w, 1, true);
    let (log, anchors) = (
        std::fs::read(w.log()).unwrap(),
        std::fs::read(w.anchors()).unwrap(),
    );
    assert!(matches!(
        recover(&w).unwrap(),
        RecoveryOutcome::AlreadySealed(_)
    ));
    assert_eq!(std::fs::read(w.log()).unwrap(), log);
    assert_eq!(std::fs::read(w.anchors()).unwrap(), anchors);
}

#[test]
fn a_log_shorter_than_the_last_anchor_is_tamper_suspected_and_nothing_is_appended() {
    let w = World::new("c-cut");
    lifetime(&w, 3, false);
    let mut l = lines(&w.log());
    l.truncate(l.len() - 2); // two anchored events vanished
    write_lines(&w.log(), &l);
    let (log, anchors) = (
        std::fs::read(w.log()).unwrap(),
        std::fs::read(w.anchors()).unwrap(),
    );
    let e = recover(&w).unwrap_err();
    assert!(
        matches!(cause(e), VerifyError::LogShorterThanAnchor { anchors_beyond, .. } if anchors_beyond >= 1),
        "typed evidence"
    );
    assert_eq!(
        std::fs::read(w.log()).unwrap(),
        log,
        "the chain was not continued"
    );
    assert_eq!(
        std::fs::read(w.anchors()).unwrap(),
        anchors,
        "no anchor was published over it"
    );
    // The refusal survives a restart, even if somebody 'fixes' the log in the meantime.
    assert!(is_quarantined(&w.log()));
    assert!(matches!(recover(&w), Err(AuditError::Quarantined(_))));
}

#[test]
fn a_rewritten_history_is_tamper_suspected() {
    let w = World::new("c-rewrite");
    lifetime(&w, 2, false);
    let mut b = ChainBuilder::new(&w.computer);
    b.extend(30, "x");
    let mut l = vec![lines(&w.log())[0].clone()];
    for e in &b.events {
        l.push(format!("{}\n", serde_json::to_string(e).unwrap()));
    }
    write_lines(&w.log(), &l);
    let c = cause(recover(&w).unwrap_err());
    assert!(
        matches!(
            c,
            VerifyError::AnchorHeadMismatch { .. } | VerifyError::AnchorStateMismatch { .. }
        ),
        "{c}"
    );
}

#[test]
fn a_damaged_middle_record_is_tamper_suspected_not_repaired() {
    let w = World::new("c-flip");
    lifetime(&w, 2, false);
    let mut bytes = std::fs::read(w.log()).unwrap();
    let nl = bytes
        .iter()
        .enumerate()
        .filter(|(_, b)| **b == b'\n')
        .nth(3)
        .unwrap()
        .0;
    bytes[nl - 7] ^= 0x01;
    std::fs::write(w.log(), &bytes).unwrap();
    let c = cause(recover(&w).unwrap_err());
    assert!(
        matches!(
            c,
            VerifyError::LogUnreadable { .. } | VerifyError::LogChainBroken { .. }
        ),
        "{c}"
    );
    assert_eq!(std::fs::read(w.log()).unwrap(), bytes);
}

#[test]
fn a_forged_anchor_series_is_tamper_suspected() {
    let w = World::new("c-forge");
    lifetime(&w, 2, false);
    let mut s = setup(&w);
    let evil =
        computer_audit::SoftKey::from_seed(computer_audit::DEFAULT_KEY_NAME, [66; 32]).unwrap();
    s.trusted = vec![evil.verifier().unwrap()];
    let anchors = FileAnchorSink::open(&w.anchors()).unwrap();
    let e = recover_and_seal(&w.computer, &w.log(), Box::new(anchors), &s).unwrap_err();
    assert!(matches!(cause(e), VerifyError::AnchorSignature { .. }));
}

#[test]
fn anchors_with_no_log_at_all_are_tamper_suspected() {
    let w = World::new("c-gone");
    lifetime(&w, 2, false);
    std::fs::remove_file(w.log()).unwrap();
    let c = cause(recover(&w).unwrap_err());
    assert!(
        matches!(c, VerifyError::LogShorterThanAnchor { log_events: 0, .. }),
        "{c}"
    );
}

#[test]
fn a_log_with_no_anchors_at_all_is_tamper_suspected() {
    let w = World::new("c-noanch");
    lifetime(&w, 2, false);
    std::fs::write(w.anchors(), b"").unwrap();
    let c = cause(recover(&w).unwrap_err());
    assert!(matches!(c, VerifyError::NoAnchors { .. }), "{c}");
}

#[test]
fn a_log_that_belongs_to_another_computer_is_tamper_suspected() {
    let w = World::new("c-mine");
    lifetime(&w, 1, false);
    let other = World::new("c-theirs");
    lifetime(&other, 1, false);
    std::fs::copy(other.log(), w.log()).unwrap();
    let c = cause(recover(&w).unwrap_err());
    assert!(matches!(c, VerifyError::ContextMismatch { .. }), "{c}");
}

#[test]
fn after_recovery_the_same_id_can_never_be_created_again() {
    let w = World::new("c-reuse");
    lifetime(&w, 1, false);
    recover(&w).unwrap();
    let sink = FileAuditSink::open(&w.log(), &w.computer).unwrap();
    let anchors = FileAnchorSink::open(&w.anchors()).unwrap();
    assert!(matches!(
        computer_audit::DurableAudit::create(
            &w.computer,
            Box::new(sink),
            Box::new(anchors),
            w.key.clone(),
            w.cfg(),
            Arc::new(w.wall.clone())
        ),
        Err(AuditError::AlreadyExists(_))
    ));
}

#[test]
fn a_record_held_by_a_live_writer_is_not_touched() {
    let w = World::new("c-live");
    let mut m = machine(&w.computer);
    let mut a = w.audit();
    use computer_takeover::{AuditHook, Flush};
    a.flush(&mut m, Flush::Transition).unwrap();
    let out = recover_directory(&w.audit_dir(), &w.anchor_dir(), &setup(&w));
    assert!(out.sealed.is_empty() && out.suspect.is_empty());
    assert!(
        matches!(out.errors.as_slice(), [(id, AuditError::Locked { .. })] if id == "c-live"),
        "a live writer is reported, not tampered with: {:?}",
        out.errors
    );
    // Even with the anchor side free, the log lock alone stops recovery.
    let anchors = FileAnchorSink::open(&w.dir.path().join("elsewhere/anchors.log")).unwrap();
    let e = recover_and_seal(&w.computer, &w.log(), Box::new(anchors), &setup(&w)).unwrap_err();
    assert!(matches!(e, AuditError::Locked { .. }), "{e:?}");
    drop(a);
    recover(&w).unwrap();
}

#[test]
fn recovering_a_directory_sorts_every_computer_into_the_right_bucket() {
    // One shared world directory: several Computers under one audit dir and one anchor dir.
    let base = World::new("c-ok-open");
    let mk = |id: &str| -> World {
        World {
            dir: tempfile::tempdir().unwrap(),
            computer: id.to_string(),
            key: base.key.clone(),
            wall: base.wall.clone(),
        }
    };
    // Build each Computer in its own temp world, then copy into the shared layout.
    let shared = tempfile::tempdir().unwrap();
    let (audit_dir, anchor_dir) = (shared.path().join("audit"), shared.path().join("anchors"));
    type Tamper = fn(&World);
    let plan: [(&str, Tamper); 5] = [
        ("c-open", |_| {}),
        ("c-sealed", |_| {}),
        ("c-cut", |w| {
            let mut l = lines(&w.log());
            l.truncate(l.len() - 2);
            write_lines(&w.log(), &l);
        }),
        ("c-nolog", |w| std::fs::remove_file(w.log()).unwrap()),
        ("c-fork", |w| {
            let mut b = ChainBuilder::new(&w.computer);
            b.extend(20, "x");
            let mut l = vec![lines(&w.log())[0].clone()];
            for e in &b.events {
                l.push(format!("{}\n", serde_json::to_string(e).unwrap()));
            }
            write_lines(&w.log(), &l);
        }),
    ];
    for (id, tamper) in plan {
        let w = mk(id);
        lifetime(&w, 2, id == "c-sealed");
        tamper(&w);
        for (from, to_dir) in [(w.audit_dir(), &audit_dir), (w.anchor_dir(), &anchor_dir)] {
            if from.join(id).exists() {
                std::fs::create_dir_all(to_dir).unwrap();
                std::fs::rename(from.join(id), to_dir.join(id)).unwrap();
            }
        }
    }
    use std::os::unix::fs::PermissionsExt;
    for d in [&audit_dir, &anchor_dir] {
        std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let s = RecoverySetup {
        trust: None,
        trusted: base.trusted(),
        key: base.key.clone() as Arc<dyn KeyProvider>,
        cfg: base.cfg(),
        wall: Arc::new(base.wall.clone()),
        takeover: Config::default(),
    };
    let out = recover_directory(&audit_dir, &anchor_dir, &s);
    assert_eq!(out.sealed, vec!["c-open".to_string()]);
    assert_eq!(out.already_sealed, vec!["c-sealed".to_string()]);
    let mut suspects: Vec<&str> = out.suspect.iter().map(|(id, _)| id.as_str()).collect();
    suspects.sort_unstable();
    assert_eq!(suspects, vec!["c-cut", "c-fork", "c-nolog"]);
    assert!(out.errors.is_empty(), "{:?}", out.errors);
    assert!(out.has_suspects());
    // A second pass is stable: sealed stay sealed, the suspects stay quarantined.
    let again = recover_directory(&audit_dir, &anchor_dir, &s);
    assert_eq!(again.sealed.len(), 0);
    assert_eq!(again.already_sealed.len(), 2);
    assert_eq!(again.suspect.len(), 3);
}
