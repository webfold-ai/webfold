#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The Computer's audit hook and token administration, against a mock desktop and a mock hook.

mod support;

use computer_session::*;
use computer_takeover::{
    verify_chain, AnchorSummary, AuditHook, Event, Flush, HookError, Op, Refusal, State, Takeover,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use support::*;

const HOUR: Duration = Duration::from_secs(3600);

#[derive(Default)]
struct Store {
    events: Vec<Event>,
    whys: Vec<Flush>,
    fail: Option<bool>, // Some(false) = degraded, Some(true) = fatal
}

struct MockHook(Arc<Mutex<Store>>);

impl AuditHook for MockHook {
    fn flush(&mut self, machine: &mut Takeover, why: Flush) -> Result<(), HookError> {
        let mut s = self.0.lock().unwrap();
        s.whys.push(why);
        match s.fail {
            Some(false) => return Err(HookError::Degraded("sink down".into())),
            Some(true) => return Err(HookError::Fatal("sink gone".into())),
            None => {}
        }
        let n = machine.events().len();
        let batch = machine.events().to_vec();
        s.events.extend(batch);
        machine.acknowledge(n);
        Ok(())
    }
    fn persisted(&self) -> Result<Vec<Event>, HookError> {
        Ok(self.0.lock().unwrap().events.clone())
    }
    fn last_anchor(&self) -> Option<AnchorSummary> {
        None
    }
}

struct Factory(Arc<Mutex<Store>>);

impl AuditFactory for Factory {
    fn open(
        &self,
        _: &ComputerId,
        _: &TenantId,
    ) -> Result<Box<dyn computer_takeover::AuditHook>, String> {
        Ok(Box::new(MockHook(self.0.clone())))
    }
}

struct Rig {
    mgr: ComputerManager,
    backend: Arc<MockBackend>,
    clock: Arc<ManualClock>,
    store: Arc<Mutex<Store>>,
    c: Computer,
}

fn rig() -> Rig {
    let backend = MockBackend::new();
    let clock = Arc::new(ManualClock::new(1_000));
    let store = Arc::new(Mutex::new(Store::default()));
    let mgr = manager(backend.clone(), clock.clone()).with_audit(Arc::new(Factory(store.clone())));
    let c = mgr
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    Rig {
        mgr,
        backend,
        clock,
        store,
        c,
    }
}

fn auth(c: &Computer, scope: Scope) -> (Verified, String) {
    let t = c.mint_token(scope, HOUR).unwrap();
    (c.authenticate(&t.token, &[scope]).unwrap(), t.token)
}

#[test]
fn the_existence_of_a_computer_is_durable_before_it_is_returned() {
    let r = rig();
    let s = r.store.lock().unwrap();
    assert_eq!(s.events.len(), 1);
    assert_eq!(s.events[0].op, Op::Create);
    assert_eq!(s.whys[0], Flush::Transition);
    assert!(r.c.status().audit.durable);
}

#[test]
fn a_computer_whose_first_record_cannot_be_made_durable_is_not_started() {
    let backend = MockBackend::new();
    let store = Arc::new(Mutex::new(Store {
        fail: Some(true),
        ..Store::default()
    }));
    let clock = Arc::new(ManualClock::new(0));
    let mgr = manager(backend.clone(), clock).with_audit(Arc::new(Factory(store)));
    let e = mgr
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap_err();
    assert!(
        matches!(e, ManagerError::Computer(ComputerError::Audit(_))),
        "{e:?}"
    );
    assert_eq!(mgr.live(), 0);
    assert!(
        *backend.destroyed.lock().unwrap(),
        "the desktop that was started is torn down again"
    );
}

#[test]
fn every_transition_is_flushed_inline_and_the_chain_is_unbroken() {
    let r = rig();
    let (ctl, _) = auth(&r.c, Scope::Control);
    let (op, _) = auth(&r.c, Scope::Operator);
    r.c.takeover(&ctl, "look").unwrap();
    assert_eq!(
        r.store.lock().unwrap().events.last().unwrap().op,
        Op::RequestTakeover,
        "durable before takeover() returned"
    );
    r.c.handback(&ctl).unwrap();
    r.c.suspend(&op, "freeze").unwrap();
    r.c.unsuspend(&op, "thaw").unwrap();
    let ops: Vec<Op> = r
        .store
        .lock()
        .unwrap()
        .events
        .iter()
        .map(|e| e.op)
        .collect();
    assert_eq!(
        ops,
        [
            Op::Create,
            Op::TokenMinted,
            Op::TokenMinted,
            Op::RequestTakeover,
            Op::Release,
            Op::Suspend,
            Op::Unsuspend
        ]
    );
    verify_chain(r.c.id().as_str(), &r.store.lock().unwrap().events).unwrap();
}

#[test]
fn closing_flushes_the_close_event_with_the_seal_and_it_is_the_last_thing() {
    let r = rig();
    r.c.close("deleted");
    let s = r.store.lock().unwrap();
    assert_eq!(s.whys.last(), Some(&Flush::Seal));
    let last = s.events.last().unwrap();
    assert_eq!(
        (last.op, last.to, last.detail.as_str()),
        (Op::Close, State::Closed, "deleted")
    );
    drop(s);
    r.c.close("again"); // idempotent: no second seal
    assert_eq!(
        r.store
            .lock()
            .unwrap()
            .whys
            .iter()
            .filter(|w| **w == Flush::Seal)
            .count(),
        1
    );
}

#[test]
fn dropping_an_unclosed_computer_still_seals_its_record() {
    let r = rig();
    let Rig { mgr, store, c, .. } = r;
    drop(c);
    drop(mgr); // the manager held the last clone
    let s = store.lock().unwrap();
    assert_eq!(s.events.last().unwrap().op, Op::Close);
    assert_eq!(s.whys.last(), Some(&Flush::Seal));
}

#[test]
fn a_hook_that_is_fatal_at_a_tick_closes_the_computer_instead_of_running_unaudited() {
    let r = rig();
    assert!(!r.c.tick());
    r.store.lock().unwrap().fail = Some(false);
    assert!(!r.c.tick(), "degraded: keep running, retry");
    let st = r.c.status();
    assert!(st.audit.degraded.as_deref().unwrap().contains("sink down"));
    r.store.lock().unwrap().fail = Some(true);
    assert!(r.c.tick());
    assert_eq!(r.c.status().closed.as_deref(), Some("audit_unavailable"));
    assert!(r.c.is_closed());
}

#[test]
fn the_audit_export_is_what_is_durable_plus_what_is_not_yet() {
    let r = rig();
    let (ctl, _) = auth(&r.c, Scope::Control);
    r.store.lock().unwrap().fail = Some(false);
    r.c.takeover(&ctl, "x").unwrap(); // recorded, flush fails
    let a = r.c.audit();
    assert!(a.durable);
    assert_eq!(a.events.len(), 3, "create, the mint, the takeover");
    assert_eq!(r.store.lock().unwrap().events.len(), 2);
    assert_eq!(r.c.status().audit.unflushed_events, 1);
    verify_chain(&a.context, &a.events).unwrap();
    r.store.lock().unwrap().fail = None;
    r.c.tick();
    assert_eq!(
        r.store.lock().unwrap().events.len(),
        3,
        "the next tick retried"
    );
    assert_eq!(r.c.status().audit.degraded, None);
}

// ---- tokens -----------------------------------------------------------------------------------

#[test]
fn revoke_token_as_requires_a_live_operator_token_of_this_computer() {
    let r = rig();
    let (op, _) = auth(&r.c, Scope::Operator);
    let (view, _) = auth(&r.c, Scope::View);
    let (agent, _) = auth(&r.c, Scope::Agent);
    let (ctl, _) = auth(&r.c, Scope::Control);
    for not_op in [&view, &agent, &ctl] {
        assert!(matches!(
            r.c.revoke_token_as(not_op, &view.id),
            Err(ComputerError::WrongScope)
        ));
        assert!(matches!(
            r.c.revoke_all_tokens_as(not_op, true),
            Err(ComputerError::WrongScope)
        ));
        assert!(matches!(
            r.c.list_tokens(not_op),
            Err(ComputerError::WrongScope)
        ));
    }
    // A Verified value made for another Computer is worthless here, even with the right scope.
    let other = r
        .mgr
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    let (foreign_op, _) = auth(&other, Scope::Operator);
    assert!(matches!(
        r.c.revoke_token_as(&foreign_op, &view.id),
        Err(ComputerError::Token(_))
    ));
    assert_eq!(
        r.c.revoke_token_as(&op, &view.id).unwrap(),
        RevokeOutcome::Revoked
    );
    assert_eq!(
        r.c.revoke_token_as(&op, &view.id).unwrap(),
        RevokeOutcome::AlreadyRevoked
    );
    assert_eq!(
        r.c.revoke_token_as(&op, "0000000000000000").unwrap(),
        RevokeOutcome::Unknown
    );
    // Once revoked, the operator token itself stops working for administration.
    r.c.revoke_token_as(&op, &op.id).unwrap();
    assert!(matches!(
        r.c.revoke_token_as(&op, &view.id),
        Err(ComputerError::Token(_))
    ));
    // After the Computer closes: gone.
    let (op2, _) = auth(&r.c, Scope::Operator);
    r.c.close("x");
    assert!(matches!(
        r.c.revoke_token_as(&op2, &view.id),
        Err(ComputerError::Closed)
    ));
}

#[test]
fn an_expired_operator_token_cannot_revoke() {
    let r = rig();
    let t =
        r.c.mint_token(Scope::Operator, Duration::from_secs(10))
            .unwrap();
    let op = r.c.authenticate(&t.token, &[Scope::Operator]).unwrap();
    r.clock.advance(11_000);
    assert!(matches!(
        r.c.revoke_token_as(&op, "0000000000000000"),
        Err(ComputerError::Token(TokenError::Expired))
    ));
}

#[test]
fn revoking_the_holders_token_hands_control_back_and_audits_both() {
    let r = rig();
    let (ctl, _) = auth(&r.c, Scope::Control);
    let (op, _) = auth(&r.c, Scope::Operator);
    r.c.takeover(&ctl, "x").unwrap();
    r.c.revoke_token_as(&op, &ctl.id).unwrap();
    assert_eq!(r.c.status().state, State::Handback);
    let ops: Vec<Op> = r
        .store
        .lock()
        .unwrap()
        .events
        .iter()
        .map(|e| e.op)
        .collect();
    assert_eq!(&ops[ops.len() - 2..], [Op::TokenRevoked, Op::Release]);
    assert!(matches!(r.c.handback(&ctl), Err(ComputerError::Token(_))));
}

#[test]
fn revoke_all_keeps_the_caller_unless_asked_and_records_one_event() {
    let r = rig();
    let (op, _) = auth(&r.c, Scope::Operator);
    let (op2, _) = auth(&r.c, Scope::Operator);
    let (v, _) = auth(&r.c, Scope::View);
    let done = r.c.revoke_all_tokens_as(&op, false).unwrap();
    let mut got = done.revoked.clone();
    got.sort();
    let mut want = vec![op2.id.clone(), v.id.clone()];
    want.sort();
    assert_eq!(got, want);
    assert!(r
        .c
        .revoke_all_tokens_as(&op, false)
        .unwrap()
        .revoked
        .is_empty());
    let n = r
        .store
        .lock()
        .unwrap()
        .events
        .iter()
        .filter(|e| e.op == Op::TokenRevoked)
        .count();
    assert_eq!(n, 1);
    assert_eq!(
        r.c.revoke_all_tokens_as(&op, true).unwrap().revoked,
        vec![op.id.clone()]
    );
}

#[test]
fn the_listing_shows_revoked_tokens_until_expiry_without_any_secret() {
    let r = rig();
    let (op, tok) = auth(&r.c, Scope::Operator);
    let short = r.c.mint_token(Scope::View, Duration::from_secs(5)).unwrap();
    r.c.revoke_token_as(&op, &short.id).unwrap();
    let list = r.c.list_tokens(&op).unwrap();
    assert_eq!(list.len(), 2);
    assert!(list.iter().any(|t| t.id == short.id && t.revoked));
    let dbg = format!("{list:?}");
    assert!(!dbg.contains(tok.rsplit('.').next().unwrap()));
    r.clock.advance(6_000);
    assert_eq!(
        r.c.list_tokens(&op).unwrap().len(),
        1,
        "expired tombstones disappear"
    );
}

#[test]
fn agent_resume_and_guard_need_an_agent_token_and_follow_the_arbiter() {
    let r = rig();
    let (agent, _) = auth(&r.c, Scope::Agent);
    let (ctl, _) = auth(&r.c, Scope::Control);
    let (op, _) = auth(&r.c, Scope::Operator);
    for t in [&ctl, &op] {
        assert!(matches!(
            r.c.agent_resume(t),
            Err(ComputerError::WrongScope)
        ));
        assert!(matches!(
            r.c.agent_guard(t, None),
            Err(ComputerError::WrongScope)
        ));
    }
    let g = r.c.agent_guard(&agent, None).unwrap();
    assert!(g.may_inject && g.reason.is_none() && g.state == State::AgentControl);
    r.c.takeover(&ctl, "x").unwrap();
    let g = r.c.agent_guard(&agent, Some(1)).unwrap();
    assert_eq!(
        (g.may_inject, g.reason, g.holder.is_some()),
        (false, Some("human_holds"), true)
    );
    assert!(matches!(
        r.c.agent_resume(&agent),
        Err(ComputerError::Refused(Refusal::HumanHolds))
    ));
    r.c.handback(&ctl).unwrap();
    let grant = r.c.agent_resume(&agent).unwrap();
    assert_eq!((grant.state, grant.epoch), (State::AgentControl, 4));
    // The in-process guard (AgentHandle) agrees with what the remote agent was told.
    let h = r.c.agent_handle().unwrap();
    assert_eq!(h.epoch(), 4);
    assert!(h.guarded(|| ()).is_ok());
    let g = r.c.agent_guard(&agent, Some(2)).unwrap();
    assert_eq!(g.reason, Some("stale_epoch"));
    // A timeout that fires while querying is applied and audited, not hidden.
    let ev = r.store.lock().unwrap().events.clone();
    assert!(ev
        .iter()
        .any(|e| e.op == Op::AgentResume && e.detail.starts_with("token=")));
    let _ = (&r.backend, &r.mgr);
}

#[test]
fn guard_queries_leave_the_audit_trail_alone() {
    let r = rig();
    let (agent, _) = auth(&r.c, Scope::Agent);
    let before = r.c.status().audit_events;
    for e in 0..100 {
        let _ = r.c.agent_guard(&agent, Some(e)).unwrap();
    }
    assert_eq!(r.c.status().audit_events, before);
}

// ---- minting is audited ------------------------------------------------------------------------

#[test]
fn every_mint_is_an_audit_event_with_who_token_scope_and_ttl_and_no_secret() {
    let r = rig();
    let t =
        r.c.mint_token_as("tenant:acme/alice@example.test", Scope::Control, HOUR)
            .unwrap();
    let ev = r.store.lock().unwrap().events.clone();
    let e = ev
        .iter()
        .find(|e| e.op == Op::TokenMinted)
        .expect("the mint is in the durable record");
    assert_eq!(e.actor, "tenant:acme/alice@example.test");
    assert_eq!(
        e.detail,
        format!("token={} scope=control ttl_secs=3600", t.id)
    );
    // The chain context names the Computer; the event itself carries no secret.
    let secret = t.token.rsplit('.').next().unwrap();
    let all = serde_json::to_string(&ev).unwrap();
    assert!(
        !all.contains(secret),
        "the token secret must never be logged"
    );
    assert!(!all.contains(&t.token));
    verify_chain(r.c.id().as_str(), &ev).unwrap();
    // The state and epoch are untouched by a mint.
    assert_eq!((e.from, e.to), (State::AgentControl, State::AgentControl));
    // The plain mint is audited too, as `internal`: there is no un-audited path.
    let t2 = r.c.mint_token(Scope::View, HOUR).unwrap();
    let ev = r.store.lock().unwrap().events.clone();
    assert!(ev
        .iter()
        .any(|e| e.op == Op::TokenMinted && e.actor == "internal" && e.detail.contains(&t2.id)));
    // The mint was flushed before the token came back.
    assert!(r.store.lock().unwrap().whys.contains(&Flush::Transition));
}

#[test]
fn a_minter_name_cannot_forge_the_log_line() {
    let r = rig();
    r.c.mint_token_as("x\n\"},{\"op\":\"close\"", Scope::View, HOUR)
        .unwrap();
    r.c.mint_token_as(&"a".repeat(1000), Scope::View, HOUR)
        .unwrap();
    r.c.mint_token_as("", Scope::View, HOUR).unwrap();
    let ev = r.store.lock().unwrap().events.clone();
    let minted: Vec<_> = ev.iter().filter(|e| e.op == Op::TokenMinted).collect();
    assert_eq!(minted.len(), 3);
    assert_eq!(minted[0].actor, "x______op_:_close_");
    assert_eq!(minted[1].actor.len(), 96);
    assert_eq!(minted[2].actor, "unknown");
}

#[test]
fn a_token_whose_mint_cannot_be_made_durable_does_not_exist() {
    let r = rig();
    r.store.lock().unwrap().fail = Some(false);
    let r1 = r.c.mint_token_as("tenant:acme", Scope::Operator, HOUR);
    assert!(matches!(r1, Err(ComputerError::Audit(_))), "{r1:?}");
    r.store.lock().unwrap().fail = None;
    // The withdrawn token was never handed out; the attempt and the withdrawal are recorded once
    // the sink is back, and nothing is left alive.
    r.c.tick();
    let _ = r.c.mint_token(Scope::View, HOUR).unwrap();
    let ev = r.store.lock().unwrap().events.clone();
    assert!(ev.iter().any(|e| e.op == Op::TokenMinted));
    assert!(ev
        .iter()
        .any(|e| e.op == Op::TokenRevoked && e.detail.contains("withdrawn=audit_not_durable")));
    let (op, _) = auth(&r.c, Scope::Operator);
    let live: Vec<_> =
        r.c.list_tokens(&op)
            .unwrap()
            .into_iter()
            .filter(|t| !t.revoked)
            .collect();
    assert_eq!(
        live.len(),
        2,
        "only the two tokens minted with a working sink"
    );
}
