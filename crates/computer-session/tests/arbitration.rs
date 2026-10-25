#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Computer-level behaviour against a mock desktop: arbitration, scopes, tenant isolation, expiry.

mod support;

use computer_session::*;
use computer_takeover::{verify_chain, Op, Outcome, Refusal, State};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;
use support::*;

const HOUR: Duration = Duration::from_secs(3600);

struct Rig {
    mgr: ComputerManager,
    backend: Arc<MockBackend>,
    clock: Arc<ManualClock>,
    computer: Computer,
}

fn rig() -> Rig {
    let backend = MockBackend::new();
    let clock = Arc::new(ManualClock::new(1_000));
    let mgr = manager(backend.clone(), clock.clone());
    let computer = mgr
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    Rig {
        mgr,
        backend,
        clock,
        computer,
    }
}

fn auth(c: &Computer, scope: Scope) -> Verified {
    let t = c.mint_token(scope, HOUR).unwrap();
    c.authenticate(&t.token, &[scope]).unwrap()
}

#[test]
fn agent_acts_until_a_takeover_then_is_refused_until_it_resumes() {
    let r = rig();
    let agent = r.computer.agent_handle().unwrap();
    let ctl = auth(&r.computer, Scope::Control);
    let mut done = 0;
    assert_eq!(agent.guarded(|| done += 1), Ok(()));
    assert_eq!(done, 1);

    let stale_epoch = agent.epoch();
    r.computer.takeover(&ctl, "look").unwrap();
    assert_eq!(agent.guarded(|| done += 1), Err(Refusal::HumanHolds));
    assert_eq!(
        agent.guarded_with(stale_epoch, || done += 1),
        Err(Refusal::HumanHolds)
    );
    assert_eq!(agent.resume(), Err(Refusal::HumanHolds));
    assert_eq!(done, 1, "refused actions must not run");

    r.computer.handback(&ctl).unwrap();
    // Handback alone does not return control: the agent must re-sync first.
    assert_eq!(agent.guarded(|| done += 1), Err(Refusal::PendingResync));
    let new_epoch = agent.resume().unwrap();
    assert!(new_epoch > stale_epoch);
    assert_eq!(agent.guarded(|| done += 1), Ok(()));
    // The pre-takeover epoch is dead for good.
    assert!(matches!(
        agent.guarded_with(stale_epoch, || done += 1),
        Err(Refusal::StaleEpoch { .. })
    ));
    assert_eq!(done, 2);
    let m = r.computer.metrics();
    assert_eq!(
        m.agent_accepted.load(std::sync::atomic::Ordering::Relaxed),
        2
    );
    assert_eq!(
        m.agent_refused.load(std::sync::atomic::Ordering::Relaxed),
        4
    );
}

#[test]
fn human_input_needs_a_control_token_and_the_takeover() {
    let r = rig();
    let ctl = auth(&r.computer, Scope::Control);
    let key = |c: &Computer, v: &Verified| c.human_input(v, |s| s.key(true, 0x61));

    // No takeover yet: refused, nothing injected.
    assert_eq!(
        key(&r.computer, &ctl),
        Err(InputError::Refused(Refusal::AgentHolds))
    );
    assert!(r.backend.rec.take().is_empty());

    r.computer.takeover(&ctl, "").unwrap();
    assert_eq!(key(&r.computer, &ctl), Ok(()));
    assert_eq!(r.backend.rec.take(), vec![Injected::Key(true, 0x61)]);

    // A second control token is not the holder.
    let other = auth(&r.computer, Scope::Control);
    assert_eq!(
        key(&r.computer, &other),
        Err(InputError::Refused(Refusal::NotHolder))
    );
    assert!(matches!(
        r.computer.takeover(&other, ""),
        Err(ComputerError::Refused(Refusal::AlreadyHeld))
    ));
    assert!(r.backend.rec.take().is_empty());
}

#[test]
fn view_tokens_never_inject_and_every_drop_is_audited() {
    let r = rig();
    let ctl = auth(&r.computer, Scope::Control);
    r.computer.takeover(&ctl, "").unwrap();
    let view = auth(&r.computer, Scope::View);
    let ops = auth(&r.computer, Scope::Operator);
    for v in [&view, &ops] {
        assert_eq!(
            r.computer.human_input(v, |s| s.key(true, 1)),
            Err(InputError::ViewOnly)
        );
        assert_eq!(
            r.computer.human_input(v, |s| s.pointer(1, 1, 1)),
            Err(InputError::ViewOnly)
        );
    }
    assert!(
        r.backend.rec.take().is_empty(),
        "nothing may reach the desktop"
    );
    let audit = r.computer.audit();
    assert!(audit.events.iter().any(|e| e.op == Op::InputRefused
        && e.outcome == Outcome::Denied("view_only".into())
        && e.actor == format!("viewer:{}", view.id)));
    assert_eq!(
        verify_chain(&audit.context, &audit.events).unwrap(),
        audit.head
    );
    // A view token cannot take over, and a control token cannot use operator actions.
    assert!(matches!(
        r.computer.takeover(&view, ""),
        Err(ComputerError::WrongScope)
    ));
    assert!(matches!(
        r.computer.force_revoke(&ctl, ""),
        Err(ComputerError::WrongScope)
    ));
    assert!(matches!(
        r.computer.handback(&view),
        Err(ComputerError::WrongScope)
    ));
}

#[test]
fn handback_and_revoke_release_every_key_the_human_held() {
    let r = rig();
    let ctl = auth(&r.computer, Scope::Control);
    r.computer.takeover(&ctl, "").unwrap();
    r.computer
        .human_input(&ctl, |s| s.key(true, 0xffe1))
        .unwrap();
    r.backend.rec.take();
    r.computer.handback(&ctl).unwrap();
    assert_eq!(r.backend.rec.take(), vec![Injected::ReleaseAll]);

    // Operator revoke does the same.
    r.computer.takeover(&ctl, "again").unwrap();
    r.computer
        .human_input(&ctl, |s| s.key(true, 0xffe1))
        .unwrap();
    r.backend.rec.take();
    let ops = auth(&r.computer, Scope::Operator);
    r.computer.force_revoke(&ops, "abuse").unwrap();
    assert_eq!(r.backend.rec.take(), vec![Injected::ReleaseAll]);
    assert_eq!(
        r.computer.human_input(&ctl, |s| s.key(true, 1)),
        Err(InputError::Refused(Refusal::NotHolder))
    );
    let st = r.computer.status();
    assert_eq!(st.state, State::Handback);
}

#[test]
fn takeover_idle_timeout_releases_input_and_blocks_the_human() {
    let r = rig();
    let ctl = auth(&r.computer, Scope::Control);
    r.computer.takeover(&ctl, "").unwrap();
    r.computer.human_input(&ctl, |s| s.key(true, 5)).unwrap();
    r.backend.rec.take();
    r.clock.advance(5 * 60 * 1000 + 1);
    assert_eq!(
        r.computer.human_input(&ctl, |s| s.key(true, 6)),
        Err(InputError::Refused(Refusal::NotHolder))
    );
    assert_eq!(r.backend.rec.take(), vec![Injected::ReleaseAll]);
    assert_eq!(r.computer.status().state, State::Handback);
}

#[test]
fn a_new_holder_after_a_timeout_does_not_inherit_the_old_holders_keys() {
    let r = rig();
    let a = auth(&r.computer, Scope::Control);
    let b = auth(&r.computer, Scope::Control);
    r.computer.takeover(&a, "").unwrap();
    r.computer.human_input(&a, |s| s.key(true, 0xffe1)).unwrap();
    r.backend.rec.take();
    r.clock.advance(5 * 60 * 1000 + 1);
    // B takes over after A timed out; A's held Shift must be released first.
    r.computer.takeover(&b, "").unwrap();
    assert_eq!(r.backend.rec.take(), vec![Injected::ReleaseAll]);
}

#[test]
fn suspend_freezes_everyone_and_unsuspend_lands_in_handback() {
    let r = rig();
    let agent = r.computer.agent_handle().unwrap();
    let ctl = auth(&r.computer, Scope::Control);
    let ops = auth(&r.computer, Scope::Operator);
    r.computer.suspend(&ops, "incident").unwrap();
    assert_eq!(agent.guarded(|| ()), Err(Refusal::Suspended));
    assert!(matches!(
        r.computer.takeover(&ctl, ""),
        Err(ComputerError::Refused(Refusal::Suspended))
    ));
    r.computer.unsuspend(&ops, "cleared").unwrap();
    assert_eq!(agent.guarded(|| ()), Err(Refusal::PendingResync));
    agent.resume().unwrap();
    assert_eq!(agent.guarded(|| ()), Ok(()));
}

#[test]
fn audit_contains_every_transition_and_verifies() {
    let r = rig();
    let agent = r.computer.agent_handle().unwrap();
    let ctl = auth(&r.computer, Scope::Control);
    let ops = auth(&r.computer, Scope::Operator);
    r.computer.takeover(&ctl, "x").unwrap();
    r.computer.handback(&ctl).unwrap();
    agent.resume().unwrap();
    r.computer.suspend(&ops, "s").unwrap();
    r.computer.unsuspend(&ops, "u").unwrap();
    agent.resume().unwrap();
    r.computer.close("done");
    let audit = r.computer.audit();
    // The two tokens minted above are audit events too (who/scope/ttl; see audit_hook.rs for
    // their content); they are notes, not transitions.
    assert_eq!(
        audit
            .events
            .iter()
            .filter(|e| e.op == Op::TokenMinted)
            .count(),
        2
    );
    let applied: Vec<Op> = audit
        .events
        .iter()
        .filter(|e| e.outcome == Outcome::Applied && e.op != Op::TokenMinted)
        .map(|e| e.op)
        .collect();
    assert_eq!(
        applied,
        vec![
            Op::Create,
            Op::RequestTakeover,
            Op::Release,
            Op::AgentResume,
            Op::Suspend,
            Op::Unsuspend,
            Op::AgentResume,
            Op::Close
        ]
    );
    assert_eq!(
        verify_chain(&audit.context, &audit.events).unwrap(),
        audit.head
    );
    assert_eq!(audit.context, r.computer.id().as_str());
}

#[test]
fn a_takeover_cannot_land_between_an_authorisation_and_its_injection() {
    // The agent's injection is blocked inside `guarded`. A takeover started meanwhile must wait for
    // it: decision and injection are one critical section.
    let r = rig();
    let agent = r.computer.agent_handle().unwrap();
    let ctl = auth(&r.computer, Scope::Control);
    let (entered_tx, entered_rx) = mpsc::channel();
    let (go_tx, go_rx) = mpsc::channel::<()>();
    let a = std::thread::spawn({
        let agent = agent.clone();
        move || {
            agent
                .guarded(|| {
                    entered_tx.send(()).unwrap();
                    go_rx.recv().unwrap();
                })
                .unwrap();
        }
    });
    entered_rx.recv().unwrap();
    let t = std::thread::spawn({
        let c = r.computer.clone();
        let ctl = ctl.clone();
        move || c.takeover(&ctl, "race").unwrap()
    });
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !t.is_finished(),
        "the takeover must wait for the in-flight injection"
    );
    go_tx.send(()).unwrap();
    a.join().unwrap();
    let grant = t.join().unwrap();
    assert!(grant.epoch > 1);
    // And the next agent action is refused.
    assert_eq!(agent.guarded(|| ()), Err(Refusal::HumanHolds));
}

#[test]
fn concurrent_agent_and_human_never_both_inject_in_one_epoch() {
    use std::sync::Mutex;
    let r = rig();
    let agent = r.computer.agent_handle().unwrap();
    let ctl = auth(&r.computer, Scope::Control);
    // A stress test (the deterministic proof is the blocking test above): the agent hammers
    // `guarded` while a human repeatedly takes over and hands back. Inside "[ ... ]" no agent
    // injection may appear.
    let log: Arc<Mutex<Vec<char>>> = Arc::new(Mutex::new(Vec::new()));
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let a = std::thread::spawn({
        let agent = agent.clone();
        let log = log.clone();
        let stop = stop.clone();
        move || {
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                if agent.guarded(|| log.lock().unwrap().push('A')).is_err() {
                    let _ = agent.resume();
                }
            }
        }
    });
    let h = std::thread::spawn({
        let c = r.computer.clone();
        let ctl = ctl.clone();
        let log = log.clone();
        move || {
            for _ in 0..200 {
                if c.takeover(&ctl, "").is_ok() {
                    log.lock().unwrap().push('[');
                    for _ in 0..5 {
                        let _ = c.human_input(&ctl, |_| {
                            log.lock().unwrap().push('H');
                            Ok(())
                        });
                    }
                    log.lock().unwrap().push(']');
                    let _ = c.handback(&ctl);
                }
            }
        }
    });
    h.join().unwrap();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    a.join().unwrap();
    // Within "[ ... ]" only 'H' may appear.
    let log = log.lock().unwrap();
    let mut inside = false;
    for ch in log.iter() {
        match ch {
            '[' => inside = true,
            ']' => inside = false,
            'A' => assert!(
                !inside,
                "an agent injection happened inside a human takeover"
            ),
            _ => {}
        }
    }
    drop(log);
    let audit = r.computer.audit();
    assert_eq!(
        verify_chain(&audit.context, &audit.events).unwrap(),
        audit.head
    );
}

// ---- tokens at the Computer level ------------------------------------------------------------

#[test]
fn tokens_expire_and_can_be_revoked_and_streams_notice() {
    let r = rig();
    let t = r
        .computer
        .mint_token(Scope::View, Duration::from_secs(10))
        .unwrap();
    let v = r.computer.authenticate(&t.token, &[Scope::View]).unwrap();
    assert!(r.computer.revalidate(&v).is_ok());
    r.clock.advance(10_001);
    assert!(matches!(
        r.computer.revalidate(&v),
        Err(ComputerError::Token(TokenError::Expired))
    ));
    assert!(matches!(
        r.computer.authenticate(&t.token, &[Scope::View]),
        Err(ComputerError::Token(TokenError::Expired))
    ));
    let t2 = r.computer.mint_token(Scope::View, HOUR).unwrap();
    let v2 = r.computer.authenticate(&t2.token, &[Scope::View]).unwrap();
    assert!(r.computer.revoke_token(&v2.id));
    assert!(matches!(
        r.computer.revalidate(&v2),
        Err(ComputerError::Token(TokenError::Revoked))
    ));
}

#[test]
fn a_token_only_works_with_its_own_scope_and_its_own_computer() {
    let r = rig();
    let other = r
        .mgr
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    let t = r.computer.mint_token(Scope::Control, HOUR).unwrap();
    assert!(matches!(
        r.computer.authenticate(&t.token, &[Scope::View]),
        Err(ComputerError::WrongScope)
    ));
    assert!(r
        .computer
        .authenticate(&t.token, &[Scope::View, Scope::Control])
        .is_ok());
    // Replay on a sibling Computer of the same tenant.
    assert!(matches!(
        other.authenticate(&t.token, &[Scope::Control]),
        Err(ComputerError::Token(_))
    ));
}

// ---- lifecycle -------------------------------------------------------------------------------

#[test]
fn max_lifetime_idle_timeout_and_a_dead_desktop_close_the_computer() {
    // max lifetime
    let r = rig();
    let t = r.computer.mint_token(Scope::View, HOUR).unwrap();
    r.clock.advance(4 * 3600 * 1000);
    assert!(r.computer.tick());
    assert!(r.computer.is_closed());
    assert!(
        *r.backend.destroyed.lock().unwrap(),
        "the instance must be destroyed"
    );
    assert!(matches!(
        r.computer.authenticate(&t.token, &[Scope::View]),
        Err(ComputerError::Closed)
    ));

    // idle timeout: activity resets it
    let r = rig();
    let t = r.computer.mint_token(Scope::View, HOUR).unwrap();
    r.clock.advance(29 * 60 * 1000);
    r.computer.authenticate(&t.token, &[Scope::View]).unwrap(); // activity
    r.clock.advance(29 * 60 * 1000);
    assert!(!r.computer.tick());
    r.clock.advance(2 * 60 * 1000);
    assert!(r.computer.tick());
    assert_eq!(r.computer.status().closed.as_deref(), Some("idle"));

    // desktop died
    let r = rig();
    *r.backend.alive.lock().unwrap() = false;
    assert!(r.computer.tick());
    assert_eq!(r.computer.status().closed.as_deref(), Some("desktop_died"));
}

#[test]
fn close_revokes_tokens_releases_input_and_audits() {
    let r = rig();
    let ctl = auth(&r.computer, Scope::Control);
    r.computer.takeover(&ctl, "").unwrap();
    r.computer.human_input(&ctl, |s| s.key(true, 1)).unwrap();
    r.backend.rec.take();
    r.computer.close("operator_request");
    assert_eq!(r.backend.rec.take(), vec![Injected::ReleaseAll]);
    assert!(r.computer.is_closed());
    assert_eq!(
        r.computer.human_input(&ctl, |s| s.key(true, 1)),
        Err(InputError::Closed)
    );
    let agent_after = r.computer.audit();
    assert!(agent_after.events.last().unwrap().op == Op::Close);
    r.computer.close("again"); // idempotent
}

#[test]
fn dropping_the_last_handle_destroys_the_desktop() {
    let backend = MockBackend::new();
    let clock = Arc::new(ManualClock::new(0));
    let mgr = manager(backend.clone(), clock);
    let c = mgr
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    drop(c);
    drop(mgr); // manager drop closes everything
    assert!(*backend.destroyed.lock().unwrap());
}

// ---- manager: tenant boundary and limits -----------------------------------------------------

#[test]
fn another_tenants_computer_does_not_exist() {
    let r = rig();
    let id = r.computer.id().clone();
    assert!(r.mgr.get(&tenant("acme"), &id).is_ok());
    assert!(matches!(
        r.mgr.get(&tenant("evil"), &id),
        Err(ManagerError::NotFound)
    ));
    assert!(r.mgr.list(&tenant("evil")).is_empty());
    assert!(matches!(
        r.mgr.destroy(&tenant("evil"), &id, "x"),
        Err(ManagerError::NotFound)
    ));
    assert!(
        !r.computer.is_closed(),
        "a foreign destroy must not close it"
    );
    assert_eq!(r.mgr.list(&tenant("acme")).len(), 1);
}

#[test]
fn per_tenant_and_total_limits_hold_and_closing_frees_room() {
    let backend = MockBackend::new();
    let clock = Arc::new(ManualClock::new(0));
    let mgr = ComputerManager::with_clock(
        backend,
        ManagerLimits {
            max_total: 3,
            max_per_tenant: 2,
        },
        clock,
    );
    let spec = ComputerSpec::default();
    let a1 = mgr.create(&tenant("a"), &spec, None).unwrap();
    let _a2 = mgr.create(&tenant("a"), &spec, None).unwrap();
    assert!(matches!(
        mgr.create(&tenant("a"), &spec, None),
        Err(ManagerError::Limit(_))
    ));
    let _b1 = mgr.create(&tenant("b"), &spec, None).unwrap();
    assert!(matches!(
        mgr.create(&tenant("c"), &spec, None),
        Err(ManagerError::Limit(_))
    ));
    mgr.destroy(&tenant("a"), a1.id(), "bye").unwrap();
    assert!(mgr.create(&tenant("c"), &spec, None).is_ok());
    assert_eq!(mgr.live(), 3);
    // Closed Computers (by timeout) are swept and free room too.
    mgr.close_all("test");
    assert_eq!(mgr.live(), 0);
}

#[test]
fn tick_closes_expired_computers_and_forgets_them() {
    let r = rig();
    r.clock.advance(5 * 3600 * 1000);
    assert_eq!(r.mgr.tick(), 0);
    assert!(r.computer.is_closed());
    assert!(matches!(
        r.mgr.get(&tenant("acme"), r.computer.id()),
        Err(ManagerError::NotFound)
    ));
}

#[test]
fn invalid_specs_and_workloads_are_refused_before_anything_starts() {
    let r = rig();
    let spec = ComputerSpec {
        width: 1,
        ..ComputerSpec::default()
    };
    assert!(r.mgr.create(&tenant("acme"), &spec, None).is_err());
    let mut w = WorkloadSpec::new("/bin/true", &[]);
    w.env = vec![("LD_PRELOAD".into(), "/x".into())];
    assert!(r
        .mgr
        .create(&tenant("acme"), &ComputerSpec::default(), Some(&w))
        .is_err());
    assert_eq!(r.mgr.live(), 1, "only the rig's own Computer exists");
}

#[test]
fn a_revoked_or_expired_holder_token_hands_control_back_at_once() {
    // Revoked while holding.
    let r = rig();
    let ctl = auth(&r.computer, Scope::Control);
    r.computer.takeover(&ctl, "").unwrap();
    r.computer
        .human_input(&ctl, |s| s.key(true, 0xffe1))
        .unwrap();
    r.backend.rec.take();
    assert!(r.computer.revoke_token(&ctl.id));
    assert_eq!(r.computer.status().state, State::Handback);
    assert_eq!(r.backend.rec.take(), vec![Injected::ReleaseAll]);
    assert_eq!(
        r.computer.human_input(&ctl, |s| s.key(true, 1)),
        Err(InputError::Token(TokenError::Revoked))
    );
    assert!(r.backend.rec.take().is_empty());

    // Expired while holding: the next input is refused, and a tick frees the Computer.
    let r = rig();
    let short = r
        .computer
        .mint_token(Scope::Control, Duration::from_secs(20))
        .unwrap();
    let ctl = r
        .computer
        .authenticate(&short.token, &[Scope::Control])
        .unwrap();
    r.computer.takeover(&ctl, "").unwrap();
    r.clock.advance(21_000);
    assert_eq!(
        r.computer.human_input(&ctl, |s| s.key(true, 1)),
        Err(InputError::Token(TokenError::Expired))
    );
    assert_eq!(
        r.computer.status().state,
        State::Handback,
        "the arbiter must not keep a dead holder"
    );
    assert!(r
        .backend
        .rec
        .take()
        .iter()
        .all(|e| *e == Injected::ReleaseAll));

    // A tick alone also notices.
    let r = rig();
    let short = r
        .computer
        .mint_token(Scope::Control, Duration::from_secs(20))
        .unwrap();
    let ctl = r
        .computer
        .authenticate(&short.token, &[Scope::Control])
        .unwrap();
    r.computer.takeover(&ctl, "").unwrap();
    r.clock.advance(21_000);
    r.computer.tick();
    assert_eq!(r.computer.status().state, State::Handback);
}

#[test]
fn close_does_not_wait_for_an_injector_stuck_on_a_wedged_display() {
    // A thread holds the Computer's lock inside an injection that can only finish once the display
    // is killed. `close` must kill the display first, without the lock, or it would wait forever;
    // `tick` must not wait either.
    let r = rig();
    let ctl = auth(&r.computer, Scope::Control);
    r.computer.takeover(&ctl, "").unwrap();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (unblock_tx, unblock_rx) = mpsc::channel::<()>();
    let unblock_tx = std::sync::Mutex::new(unblock_tx);
    *r.backend.on_terminate.lock().unwrap() = Some(Box::new(move || {
        let _ = unblock_tx.lock().unwrap().send(());
    }));
    let stuck = std::thread::spawn({
        let c = r.computer.clone();
        let ctl = ctl.clone();
        move || {
            let _ = c.human_input(&ctl, |_| {
                entered_tx.send(()).unwrap();
                let _ = unblock_rx.recv_timeout(Duration::from_secs(20));
                Ok(())
            });
        }
    });
    entered_rx.recv().unwrap();
    // tick() returns immediately instead of queueing behind the stuck injector.
    let t0 = std::time::Instant::now();
    assert!(!r.computer.tick());
    assert!(t0.elapsed() < Duration::from_millis(500));
    // close() unblocks the injector by killing the display, then completes.
    let closer = std::thread::spawn({
        let c = r.computer.clone();
        move || c.close("wedged")
    });
    let t0 = std::time::Instant::now();
    closer.join().unwrap();
    stuck.join().unwrap();
    assert!(
        t0.elapsed() < Duration::from_secs(5),
        "close took {:?}",
        t0.elapsed()
    );
    assert!(r.computer.is_closed());
    assert!(*r.backend.destroyed.lock().unwrap());
}

#[test]
fn a_display_wedged_inside_an_injection_is_detected_and_the_computer_killed() {
    // The injector never returns until the display is killed. After the wedge threshold the tick
    // closes the Computer (which kills the display and frees the injector) instead of waiting.
    let r = rig();
    let ctl = auth(&r.computer, Scope::Control);
    r.computer.takeover(&ctl, "").unwrap();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (unblock_tx, unblock_rx) = mpsc::channel::<()>();
    let unblock_tx = std::sync::Mutex::new(unblock_tx);
    *r.backend.on_terminate.lock().unwrap() = Some(Box::new(move || {
        let _ = unblock_tx.lock().unwrap().send(());
    }));
    let stuck = std::thread::spawn({
        let c = r.computer.clone();
        let ctl = ctl.clone();
        move || {
            let _ = c.human_input(&ctl, |_| {
                entered_tx.send(()).unwrap();
                let _ = unblock_rx.recv_timeout(Duration::from_secs(20));
                Ok(())
            });
        }
    });
    entered_rx.recv().unwrap();
    // Not yet wedged: a quick injection in progress is not a reason to close.
    r.clock.advance(1_500);
    assert!(!r.computer.tick());
    assert!(
        !r.computer.is_closed(),
        "is_closed must not wait for the lock"
    );
    // Past the threshold the tick pulls the plug.
    r.clock.advance(1_000);
    let t0 = std::time::Instant::now();
    assert!(r.computer.tick());
    stuck.join().unwrap();
    assert!(t0.elapsed() < Duration::from_secs(5));
    assert!(r.computer.is_closed());
    assert_eq!(
        r.computer.status().closed.as_deref(),
        Some("wedged_display")
    );
}
