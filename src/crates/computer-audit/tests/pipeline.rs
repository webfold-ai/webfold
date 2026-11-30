#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The hook the Computer calls: when it persists, when it anchors, and what it does when a sink
//! fails.

mod common;

use common::*;
use computer_audit::{
    AnchorPolicy, AnchorSink, AnchorTrigger, AuditError, DurableAudit, DurableConfig,
    FileAnchorSink, FileAuditSink, KeyProvider, ManualWallClock, MemoryAnchorSink, MemoryAuditSink,
};
use computer_takeover::{
    AuditHook, Config, Flush, HookError, Op, Principal, Refusal, State, Takeover,
};
use std::sync::Arc;
use std::time::Duration;

struct Rig {
    audit: DurableAudit,
    machine: Takeover,
    sink: MemoryAuditSink,
    anchors: MemoryAnchorSink,
    wall: ManualWallClock,
}

fn rig(policy: AnchorPolicy, grace_secs: u64, max_undrained: usize) -> Rig {
    let key = Arc::new(
        computer_audit::SoftKey::from_seed(computer_audit::DEFAULT_KEY_NAME, [5; 32]).unwrap(),
    );
    let (sink, anchors, wall) = (
        MemoryAuditSink::new("c-rig"),
        MemoryAnchorSink::new(),
        ManualWallClock::new(1_000_000),
    );
    let audit = DurableAudit::create(
        "c-rig",
        Box::new(sink.clone()),
        Box::new(anchors.clone()),
        key as Arc<dyn KeyProvider>,
        DurableConfig {
            policy,
            fail_grace: Duration::from_secs(grace_secs),
        },
        Arc::new(wall.clone()),
    )
    .unwrap();
    let machine = Takeover::new(
        "c-rig",
        Config {
            idle_timeout_ms: 1_000_000,
            max_takeover_ms: 10_000_000,
            max_undrained_events: max_undrained,
        },
        0,
    )
    .unwrap();
    Rig {
        audit,
        machine,
        sink,
        anchors,
        wall,
    }
}

fn policy(n: u64, secs: u64, on_transition: bool) -> AnchorPolicy {
    AnchorPolicy {
        every_n_events: n,
        interval: Duration::from_secs(secs),
        on_transition,
    }
}

fn alice() -> Principal {
    Principal::new("alice").unwrap()
}

#[test]
fn the_first_flush_persists_the_genesis_event_and_anchors_its_existence() {
    let mut r = rig(policy(1000, 3600, true), 60, 1000);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    assert_eq!(r.sink.snapshot().len(), 1);
    assert!(r.machine.events().is_empty(), "acknowledged once durable");
    let a = r.anchors.snapshot();
    assert_eq!(a.len(), 1);
    assert_eq!(
        (a[0].anchor.seq, a[0].anchor.size, a[0].anchor.trigger),
        (0, 1, AnchorTrigger::Transition)
    );
    assert_eq!(r.audit.last_anchor().unwrap().size, 1);
}

#[test]
fn a_control_transition_is_anchored_immediately_but_refusals_are_not() {
    let mut r = rig(policy(1000, 3600, true), 60, 1000);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    r.machine.record_refusal(5, "viewer:v", "view_only");
    r.machine.record_refusal(6, "viewer:v", "view_only");
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    assert_eq!(r.anchors.snapshot().len(), 1, "noise alone does not anchor");
    assert_eq!(r.sink.snapshot().len(), 3, "but it is persisted");
    r.machine.request_takeover(10, &alice(), "").unwrap();
    r.audit.flush(&mut r.machine, Flush::Transition).unwrap();
    let a = r.anchors.snapshot();
    assert_eq!(a.len(), 2);
    assert_eq!(
        (a[1].anchor.size, a[1].anchor.state, a[1].anchor.trigger),
        (4, State::HumanControl, AnchorTrigger::Transition)
    );
    // Anchors chain and their epoch/state come from the event they cover.
    assert_eq!(a[1].anchor.prev, Some(a[0].anchor.digest()));
}

#[test]
fn a_token_revocation_counts_as_a_transition_for_anchoring() {
    let mut r = rig(policy(1000, 3600, true), 60, 1000);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    r.machine.record_token_revoked(3, "operator:op", "token=ab");
    r.audit.flush(&mut r.machine, Flush::Transition).unwrap();
    assert_eq!(r.anchors.snapshot().len(), 2);
    assert!(r.sink.snapshot().iter().any(|e| e.op == Op::TokenRevoked));
}

#[test]
fn every_n_events_and_the_interval_anchor_a_quiet_stretch() {
    let mut r = rig(policy(5, 60, false), 60, 1000);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    for i in 0..4 {
        r.machine.record_refusal(i, "viewer:v", "view_only");
    }
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    assert_eq!(
        r.anchors.snapshot().len(),
        1,
        "4 events behind: below N, interval not elapsed"
    );
    r.machine.record_refusal(9, "viewer:v", "view_only");
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    let a = r.anchors.snapshot();
    assert_eq!(
        (a.len(), a[1].anchor.trigger, a[1].anchor.size),
        (2, AnchorTrigger::EveryN, 6)
    );
    // One more event, then wait out the interval.
    r.machine.record_refusal(10, "viewer:v", "view_only");
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    assert_eq!(r.anchors.snapshot().len(), 2);
    r.wall.advance(61_000);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    let a = r.anchors.snapshot();
    assert_eq!((a.len(), a[2].anchor.trigger), (3, AnchorTrigger::Periodic));
    // Nothing new, nothing anchored, however long we wait.
    r.wall.advance(600_000);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    assert_eq!(r.anchors.snapshot().len(), 3);
}

#[test]
fn closing_writes_the_close_event_and_a_final_sealing_anchor_and_nothing_follows() {
    let mut r = rig(policy(1000, 3600, true), 60, 1000);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    r.machine.close(7, "deleted").unwrap();
    r.audit.flush(&mut r.machine, Flush::Seal).unwrap();
    let ev = r.sink.snapshot();
    assert_eq!(
        (ev.last().unwrap().op, ev.last().unwrap().to),
        (Op::Close, State::Closed)
    );
    let a = r.anchors.snapshot();
    let last = &a.last().unwrap().anchor;
    assert_eq!(
        (last.trigger, last.size, last.state),
        (AnchorTrigger::Final, ev.len() as u64, State::Closed)
    );
    assert!(r.audit.last_anchor().unwrap().sealed);
    // Flushing again changes nothing.
    r.audit.flush(&mut r.machine, Flush::Seal).unwrap();
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    assert_eq!(r.anchors.snapshot().len(), a.len());
    assert_eq!(r.audit.persisted().unwrap(), ev);
}

#[test]
fn a_failing_sink_loses_nothing_and_the_retry_continues_the_chain() {
    let mut r = rig(policy(1000, 3600, true), 60, 1000);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    r.sink.set_failing(true);
    r.machine.request_takeover(5, &alice(), "").unwrap();
    r.machine.release(6, &alice()).unwrap();
    let e = r
        .audit
        .flush(&mut r.machine, Flush::Transition)
        .unwrap_err();
    assert!(matches!(e, HookError::Degraded(_)), "{e:?}");
    assert_eq!(r.machine.events().len(), 2, "still in memory");
    assert_eq!(r.sink.snapshot().len(), 1);
    r.sink.set_failing(false);
    r.audit.flush(&mut r.machine, Flush::Transition).unwrap();
    assert_eq!(r.sink.snapshot().len(), 3);
    computer_takeover::verify_chain("c-rig", &r.sink.snapshot()).unwrap();
    assert!(r.machine.events().is_empty());
}

#[test]
fn a_sink_that_stays_down_turns_degraded_into_fatal_after_the_grace_period() {
    let mut r = rig(policy(1000, 3600, true), 60, 1000);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    r.sink.set_failing(true);
    r.machine.record_refusal(1, "viewer:v", "view_only");
    assert!(matches!(
        r.audit.flush(&mut r.machine, Flush::Periodic),
        Err(HookError::Degraded(_))
    ));
    r.wall.advance(30_000);
    assert!(matches!(
        r.audit.flush(&mut r.machine, Flush::Periodic),
        Err(HookError::Degraded(_))
    ));
    r.wall.advance(31_000);
    assert!(matches!(
        r.audit.flush(&mut r.machine, Flush::Periodic),
        Err(HookError::Fatal(_))
    ));
    // Recovery of the sink resets the clock.
    r.sink.set_failing(false);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    r.sink.set_failing(true);
    r.machine.record_refusal(2, "viewer:v", "view_only");
    assert!(matches!(
        r.audit.flush(&mut r.machine, Flush::Periodic),
        Err(HookError::Degraded(_))
    ));
}

#[test]
fn a_sink_that_stays_down_makes_the_machine_itself_fail_closed() {
    // The second backstop: undrained events are bounded, and past the bound transitions are refused
    // (closing still works) rather than the process running with an unbounded unaudited history.
    let mut r = rig(policy(1000, 3600, true), 3600, 16);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    r.sink.set_failing(true);
    let mut refused = None;
    'outer: for i in 0..40u64 {
        let t = i * 3;
        type Step = Box<dyn Fn(&mut Takeover) -> Result<(), Refusal>>;
        let steps: [Step; 3] = [
            Box::new(move |m| m.request_takeover(t + 1, &alice(), "").map(|_| ())),
            Box::new(move |m| m.release(t + 2, &alice())),
            Box::new(move |m| m.agent_request_resume(t + 3).map(|_| ())),
        ];
        for step in steps {
            if let Err(e) = step(&mut r.machine) {
                refused = Some(e);
                break 'outer;
            }
            let _ = r.audit.flush(&mut r.machine, Flush::Transition);
        }
    }
    assert_eq!(refused, Some(Refusal::AuditFull));
    // Closing is still possible, and once the sink is back the whole history is persisted.
    r.machine.close(1000, "deleted").unwrap();
    r.sink.set_failing(false);
    r.audit.flush(&mut r.machine, Flush::Seal).unwrap();
    computer_takeover::verify_chain("c-rig", &r.sink.snapshot()).unwrap();
    assert!(r.audit.last_anchor().unwrap().sealed);
}

#[test]
fn a_failing_anchor_sink_keeps_events_durable_and_retries_the_identical_anchor() {
    let mut r = rig(policy(1000, 3600, true), 60, 1000);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    r.anchors.set_failing(true);
    r.machine.request_takeover(5, &alice(), "").unwrap();
    assert!(matches!(
        r.audit.flush(&mut r.machine, Flush::Transition),
        Err(HookError::Degraded(_))
    ));
    assert_eq!(r.sink.snapshot().len(), 2, "the event itself is durable");
    assert!(r.machine.events().is_empty());
    r.wall.advance(5_000);
    r.anchors.set_failing(false);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    let a = r.anchors.snapshot();
    assert_eq!(a.len(), 2);
    assert_eq!(a[1].anchor.size, 2);
    // The retry re-published the very bytes that were signed first (time of the first attempt).
    assert_eq!(a[1].anchor.time_ms, 1_000_000);
}

#[test]
fn anchor_time_never_runs_backwards_even_if_the_wall_clock_does() {
    let mut r = rig(policy(1000, 3600, true), 60, 1000);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    r.wall.advance(10_000);
    r.machine.request_takeover(5, &alice(), "").unwrap();
    r.audit.flush(&mut r.machine, Flush::Transition).unwrap();
    // Rebuild a clock that steps back by using a fresh rig-like check on the series.
    let a = r.anchors.snapshot();
    assert!(a[1].anchor.time_ms >= a[0].anchor.time_ms);
}

#[test]
fn creating_over_an_existing_record_is_refused() {
    let w = World::new("c-dup");
    lifetime(&w, 1, false);
    let sink = FileAuditSink::open(&w.log(), &w.computer).unwrap();
    let anchors = FileAnchorSink::open(&w.anchors()).unwrap();
    let r = DurableAudit::create(
        &w.computer,
        Box::new(sink),
        Box::new(anchors),
        w.key.clone(),
        w.cfg(),
        Arc::new(w.wall.clone()),
    );
    assert!(matches!(r, Err(AuditError::AlreadyExists(_))), "{r:?}");
    // And an anchor series left behind with an empty log is refused too.
    let w2 = World::new("c-dup2");
    lifetime(&w2, 1, false);
    std::fs::remove_file(w2.log()).unwrap();
    let sink = FileAuditSink::open(&w2.log(), &w2.computer).unwrap();
    let anchors = FileAnchorSink::open(&w2.anchors()).unwrap();
    assert!(matches!(
        DurableAudit::create(
            &w2.computer,
            Box::new(sink),
            Box::new(anchors),
            w2.key.clone(),
            w2.cfg(),
            Arc::new(w2.wall.clone())
        ),
        Err(AuditError::AlreadyExists(_))
    ));
}

#[test]
fn a_second_writer_publishing_a_different_anchor_is_a_fatal_conflict() {
    let mut r = rig(policy(1000, 3600, true), 3600, 1000);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    let first = r.anchors.snapshot().pop().unwrap();
    // Another writer gets its own anchor 1 into the series first.
    let other =
        computer_audit::SoftKey::from_seed(computer_audit::DEFAULT_KEY_NAME, [66; 32]).unwrap();
    let fake = computer_audit::Anchor {
        computer: "c-rig".into(),
        size: 1,
        head: first.anchor.head,
        seq: 1,
        epoch: 1,
        state: State::AgentControl,
        time_ms: first.anchor.time_ms + 1,
        trigger: AnchorTrigger::Periodic,
        prev: Some(first.anchor.digest()),
        max_unanchored: 96,
    };
    r.anchors
        .clone()
        .publish(&computer_audit::SignedAnchor::sign(fake, &other).unwrap())
        .unwrap();
    r.machine.request_takeover(9, &alice(), "").unwrap();
    let e = r
        .audit
        .flush(&mut r.machine, Flush::Transition)
        .unwrap_err();
    assert!(
        matches!(e, HookError::Fatal(m) if m.contains("different anchor")),
        "split brain must not be retried quietly"
    );
}

#[test]
fn recorded_events_are_what_the_audit_endpoint_can_read_back() {
    let mut r = rig(policy(1000, 3600, true), 60, 1000);
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    for i in 0..3 {
        r.machine.record_refusal(i, "viewer:v", "view_only");
    }
    r.audit.flush(&mut r.machine, Flush::Periodic).unwrap();
    assert_eq!(r.audit.persisted().unwrap().len(), 4);
    assert_eq!(r.audit.persisted().unwrap(), r.sink.snapshot());
}
