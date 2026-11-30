use super::*;

type Edit = Box<dyn Fn(&mut Event)>;

fn p(s: &str) -> Principal {
    Principal::new(s).unwrap()
}

fn machine() -> Takeover {
    Takeover::new(
        "computer-1",
        Config {
            idle_timeout_ms: 1_000,
            max_takeover_ms: 10_000,
            max_undrained_events: 64,
        },
        0,
    )
    .unwrap()
}

fn human(s: &str) -> Actor {
    Actor::Human(p(s))
}

// ---- the transition table ------------------------------------------------------------------

#[test]
fn transition_table_is_pinned() {
    use Op::*;
    use State::*;
    // Every (state, op) pair, spelled out. A change to `next_state` must change this table.
    let expected: &[(State, Op, Option<State>)] = &[
        (AgentControl, Create, None),
        (AgentControl, RequestTakeover, Some(HumanControl)),
        (AgentControl, Release, None),
        (AgentControl, AgentResume, None),
        (AgentControl, ForceRevoke, None),
        (AgentControl, Suspend, Some(Suspended)),
        (AgentControl, Unsuspend, None),
        (AgentControl, IdleTimeout, None),
        (AgentControl, MaxDuration, None),
        (AgentControl, Close, Some(Closed)),
        (AgentControl, InputRefused, None),
        (AgentControl, TokenRevoked, None),
        (AgentControl, TokenMinted, None),
        (AgentControl, DeviceRotated, None),
        (AgentControl, AppInstalled, None),
        (AgentControl, UrlOpened, None),
        (AgentControl, StateCleared, None),
        (AgentControl, NetworkSet, None),
        (AgentControl, SettingsChanged, None),
        (HumanControl, Create, None),
        (HumanControl, RequestTakeover, None),
        (HumanControl, Release, Some(Handback)),
        (HumanControl, AgentResume, None),
        (HumanControl, ForceRevoke, Some(Handback)),
        (HumanControl, Suspend, Some(Suspended)),
        (HumanControl, Unsuspend, None),
        (HumanControl, IdleTimeout, Some(Handback)),
        (HumanControl, MaxDuration, Some(Handback)),
        (HumanControl, Close, Some(Closed)),
        (HumanControl, InputRefused, None),
        (HumanControl, TokenRevoked, None),
        (HumanControl, TokenMinted, None),
        (HumanControl, DeviceRotated, None),
        (HumanControl, AppInstalled, None),
        (HumanControl, UrlOpened, None),
        (HumanControl, StateCleared, None),
        (HumanControl, NetworkSet, None),
        (HumanControl, SettingsChanged, None),
        (Handback, Create, None),
        (Handback, RequestTakeover, Some(HumanControl)),
        (Handback, Release, None),
        (Handback, AgentResume, Some(AgentControl)),
        (Handback, ForceRevoke, None),
        (Handback, Suspend, Some(Suspended)),
        (Handback, Unsuspend, None),
        (Handback, IdleTimeout, None),
        (Handback, MaxDuration, None),
        (Handback, Close, Some(Closed)),
        (Handback, InputRefused, None),
        (Handback, TokenRevoked, None),
        (Handback, TokenMinted, None),
        (Handback, DeviceRotated, None),
        (Handback, AppInstalled, None),
        (Handback, UrlOpened, None),
        (Handback, StateCleared, None),
        (Handback, NetworkSet, None),
        (Handback, SettingsChanged, None),
        (Suspended, Create, None),
        (Suspended, RequestTakeover, None),
        (Suspended, Release, None),
        (Suspended, AgentResume, None),
        (Suspended, ForceRevoke, None),
        (Suspended, Suspend, None),
        (Suspended, Unsuspend, Some(Handback)),
        (Suspended, IdleTimeout, None),
        (Suspended, MaxDuration, None),
        (Suspended, Close, Some(Closed)),
        (Suspended, InputRefused, None),
        (Suspended, TokenRevoked, None),
        (Suspended, TokenMinted, None),
        (Suspended, DeviceRotated, None),
        (Suspended, AppInstalled, None),
        (Suspended, UrlOpened, None),
        (Suspended, StateCleared, None),
        (Suspended, NetworkSet, None),
        (Suspended, SettingsChanged, None),
    ];
    for &(from, op, to) in expected {
        assert_eq!(next_state(from, op), to, "{from:?} --{op:?}-->");
    }
    // Closed is terminal for every op.
    for op in Op::ALL {
        assert_eq!(next_state(State::Closed, op), None, "Closed --{op:?}-->");
    }
    // The table is total: every pair was listed exactly once.
    assert_eq!(
        expected.len() + Op::ALL.len(),
        State::ALL.len() * Op::ALL.len()
    );
}

// ---- who may inject -------------------------------------------------------------------------

#[test]
fn agent_is_authorised_only_with_the_current_epoch() {
    let mut m = machine();
    let epoch = m.epoch();
    assert_eq!(m.authorize_input(1, &Actor::Agent, epoch), Ok(()));
    assert_eq!(
        m.authorize_input(1, &Actor::Agent, epoch + 1),
        Err(Refusal::StaleEpoch {
            presented: epoch + 1,
            current: epoch
        })
    );
    assert_eq!(
        m.authorize_input(1, &Actor::Agent, 0),
        Err(Refusal::StaleEpoch {
            presented: 0,
            current: epoch
        })
    );
}

#[test]
fn slow_agent_action_issued_before_a_takeover_is_refused_after_it() {
    let mut m = machine();
    let agent_epoch = m.epoch();
    assert_eq!(m.authorize_input(1, &Actor::Agent, agent_epoch), Ok(()));
    let grant = m.request_takeover(2, &p("alice"), "debugging").unwrap();
    assert!(grant.epoch > agent_epoch);
    // The agent's in-flight action carries the old epoch and is refused: the human holds control.
    assert_eq!(
        m.authorize_input(3, &Actor::Agent, agent_epoch),
        Err(Refusal::HumanHolds)
    );
    // Even with the human's epoch the agent is refused.
    assert_eq!(
        m.authorize_input(3, &Actor::Agent, grant.epoch),
        Err(Refusal::HumanHolds)
    );
    m.release(4, &p("alice")).unwrap();
    // After handback the old agent epoch is refused as pending re-sync, not as a stale epoch alone.
    assert_eq!(
        m.authorize_input(5, &Actor::Agent, agent_epoch),
        Err(Refusal::PendingResync)
    );
    let resumed = m.agent_request_resume(6).unwrap();
    assert!(resumed.epoch > grant.epoch);
    // The pre-takeover epoch stays dead forever.
    assert_eq!(
        m.authorize_input(7, &Actor::Agent, agent_epoch),
        Err(Refusal::StaleEpoch {
            presented: agent_epoch,
            current: resumed.epoch
        })
    );
    assert_eq!(m.authorize_input(7, &Actor::Agent, resumed.epoch), Ok(()));
}

#[test]
fn human_needs_the_grant_the_epoch_and_to_be_the_holder() {
    let mut m = machine();
    assert_eq!(
        m.authorize_input(0, &human("alice"), m.epoch()),
        Err(Refusal::AgentHolds)
    );
    let g = m.request_takeover(1, &p("alice"), "").unwrap();
    assert_eq!(m.authorize_input(2, &human("alice"), g.epoch), Ok(()));
    assert_eq!(
        m.authorize_input(2, &human("mallory"), g.epoch),
        Err(Refusal::NotHolder)
    );
    assert_eq!(
        m.authorize_input(2, &human("alice"), g.epoch - 1),
        Err(Refusal::StaleEpoch {
            presented: g.epoch - 1,
            current: g.epoch
        })
    );
    assert_eq!(
        m.authorize_input(2, &human("alice"), g.epoch + 1),
        Err(Refusal::StaleEpoch {
            presented: g.epoch + 1,
            current: g.epoch
        })
    );
}

#[test]
fn human_cannot_inject_after_release_even_with_the_old_epoch() {
    let mut m = machine();
    let g = m.request_takeover(1, &p("alice"), "").unwrap();
    m.release(2, &p("alice")).unwrap();
    assert_eq!(
        m.authorize_input(3, &human("alice"), g.epoch),
        Err(Refusal::NotHolder)
    );
    // Retaking issues a new epoch; the old one stays dead.
    let g2 = m.request_takeover(4, &p("alice"), "again").unwrap();
    assert!(g2.epoch > g.epoch);
    assert!(m.authorize_input(5, &human("alice"), g.epoch).is_err());
    assert_eq!(m.authorize_input(5, &human("alice"), g2.epoch), Ok(()));
}

#[test]
fn nobody_may_inject_in_handback_suspended_or_closed() {
    let mut m = machine();
    let op = p("ops");
    let g = m.request_takeover(1, &p("alice"), "").unwrap();
    m.force_revoke(2, &op, "abuse").unwrap();
    assert_eq!(m.state(), State::Handback);
    for epoch in [0, g.epoch, m.epoch(), m.epoch() + 1] {
        assert!(m.authorize_input(3, &Actor::Agent, epoch).is_err());
        assert!(m.authorize_input(3, &human("alice"), epoch).is_err());
    }
    m.suspend(4, &op, "incident").unwrap();
    assert_eq!(m.state(), State::Suspended);
    for epoch in [0, m.epoch(), m.epoch() + 1] {
        assert_eq!(
            m.authorize_input(5, &Actor::Agent, epoch),
            Err(Refusal::Suspended)
        );
        assert_eq!(
            m.authorize_input(5, &human("alice"), epoch),
            Err(Refusal::Suspended)
        );
    }
    assert_eq!(m.agent_request_resume(6), Err(Refusal::Suspended));
    assert_eq!(
        m.request_takeover(6, &p("alice"), ""),
        Err(Refusal::Suspended)
    );
    m.unsuspend(7, &op, "cleared").unwrap();
    assert_eq!(m.state(), State::Handback);
    m.close(8, "done").unwrap();
    for epoch in [0, m.epoch(), m.epoch() + 1] {
        assert_eq!(
            m.authorize_input(9, &Actor::Agent, epoch),
            Err(Refusal::Closed)
        );
        assert_eq!(
            m.authorize_input(9, &human("alice"), epoch),
            Err(Refusal::Closed)
        );
    }
    assert_eq!(m.close(10, "again"), Err(Refusal::Closed));
    assert_eq!(m.agent_request_resume(10), Err(Refusal::Closed));
}

// ---- operations -----------------------------------------------------------------------------

#[test]
fn second_takeover_is_refused_while_held() {
    let mut m = machine();
    m.request_takeover(1, &p("alice"), "").unwrap();
    assert_eq!(
        m.request_takeover(2, &p("bob"), ""),
        Err(Refusal::AlreadyHeld)
    );
    assert_eq!(
        m.request_takeover(2, &p("alice"), ""),
        Err(Refusal::AlreadyHeld)
    );
    assert_eq!(m.holder(), Some(&p("alice")));
}

#[test]
fn only_the_holder_can_release() {
    let mut m = machine();
    assert_eq!(m.release(1, &p("alice")), Err(Refusal::NothingToRelease));
    m.request_takeover(1, &p("alice"), "").unwrap();
    assert_eq!(m.release(2, &p("bob")), Err(Refusal::NotHolder));
    assert_eq!(m.state(), State::HumanControl);
    m.release(3, &p("alice")).unwrap();
    assert_eq!(m.state(), State::Handback);
    assert_eq!(m.holder(), None);
}

#[test]
fn agent_cannot_resume_while_human_holds() {
    let mut m = machine();
    m.request_takeover(1, &p("alice"), "").unwrap();
    assert_eq!(m.agent_request_resume(2), Err(Refusal::HumanHolds));
    assert_eq!(m.state(), State::HumanControl);
}

#[test]
fn agent_resume_in_agent_control_is_idempotent_and_does_not_bump_the_epoch() {
    let mut m = machine();
    let e = m.epoch();
    let n = m.event_count();
    assert_eq!(m.agent_request_resume(1).unwrap().epoch, e);
    assert_eq!(m.epoch(), e);
    assert_eq!(m.event_count(), n);
}

#[test]
fn human_can_retake_from_handback_before_the_agent_resumes() {
    let mut m = machine();
    m.request_takeover(1, &p("alice"), "").unwrap();
    m.release(2, &p("alice")).unwrap();
    let g = m.request_takeover(3, &p("bob"), "").unwrap();
    assert_eq!(m.state(), State::HumanControl);
    assert_eq!(m.authorize_input(4, &human("bob"), g.epoch), Ok(()));
}

#[test]
fn force_revoke_needs_a_holder() {
    let mut m = machine();
    assert_eq!(
        m.force_revoke(1, &p("ops"), "x"),
        Err(Refusal::NothingToRevoke)
    );
    m.request_takeover(1, &p("alice"), "").unwrap();
    m.force_revoke(2, &p("ops"), "abuse").unwrap();
    assert_eq!(m.state(), State::Handback);
    let last = m
        .events()
        .iter()
        .rev()
        .find(|e| e.op == Op::ForceRevoke)
        .unwrap();
    assert_eq!(last.actor, "operator:ops");
    assert_eq!(last.detail, "abuse");
}

#[test]
fn unsuspend_only_from_suspended() {
    let mut m = machine();
    assert!(matches!(
        m.unsuspend(1, &p("ops"), ""),
        Err(Refusal::InvalidTransition { .. })
    ));
}

#[test]
fn suspending_a_human_takeover_drops_the_holder() {
    let mut m = machine();
    m.request_takeover(1, &p("alice"), "").unwrap();
    m.suspend(2, &p("ops"), "freeze").unwrap();
    assert_eq!(m.holder(), None);
    m.unsuspend(3, &p("ops"), "").unwrap();
    assert_eq!(m.holder(), None);
}

#[test]
fn invalid_text_is_rejected_before_anything_changes() {
    let mut m = machine();
    let n = m.event_count();
    assert!(Principal::new("").is_err());
    assert!(Principal::new("a\nb").is_err());
    assert!(Principal::new("x".repeat(MAX_PRINCIPAL_LEN + 1)).is_err());
    assert!(Principal::new("x".repeat(MAX_PRINCIPAL_LEN)).is_ok());
    assert!(m
        .request_takeover(1, &p("a"), &"r".repeat(MAX_REASON_LEN + 1))
        .is_err());
    assert!(m.request_takeover(1, &p("a"), "bad\u{0}reason").is_err());
    assert_eq!(m.state(), State::AgentControl);
    assert_eq!(m.event_count(), n);
    let bad: Result<Principal, _> = serde_json::from_str("\"a\\nb\"");
    assert!(bad.is_err());
}

// ---- timeouts -------------------------------------------------------------------------------

#[test]
fn idle_takeover_times_out_without_a_tick() {
    let mut m = machine(); // idle 1000
    let g = m.request_takeover(100, &p("alice"), "").unwrap();
    assert_eq!(m.authorize_input(1_099, &human("alice"), g.epoch), Ok(()));
    // Activity at 1_099 moved the idle deadline to 2_099.
    assert_eq!(m.authorize_input(2_098, &human("alice"), g.epoch), Ok(()));
    // 1_000 ms of silence: refused although nobody called tick().
    assert_eq!(
        m.authorize_input(3_098, &human("alice"), g.epoch),
        Err(Refusal::NotHolder)
    );
    assert_eq!(m.state(), State::Handback);
    assert!(m.events().iter().any(|e| e.op == Op::IdleTimeout));
}

#[test]
fn takeover_ends_at_max_duration_even_if_the_human_stays_active() {
    let mut m = machine(); // idle 1000, max 10_000
    let g = m.request_takeover(0, &p("alice"), "").unwrap();
    let mut t = 0;
    while t < 9_000 {
        t += 500;
        assert_eq!(
            m.authorize_input(t, &human("alice"), g.epoch),
            Ok(()),
            "t={t}"
        );
    }
    assert_eq!(g.hard_deadline_ms, Some(10_000));
    t = 10_000;
    assert!(m.authorize_input(t, &human("alice"), g.epoch).is_err());
    assert_eq!(m.state(), State::Handback);
    assert!(m.events().iter().any(|e| e.op == Op::MaxDuration));
    // The agent must still resync after a timeout.
    assert_eq!(
        m.authorize_input(t, &Actor::Agent, m.epoch()),
        Err(Refusal::PendingResync)
    );
}

#[test]
fn tick_reports_what_fired_and_agent_control_never_times_out() {
    let mut m = machine();
    assert_eq!(m.tick(10_000_000), None);
    assert_eq!(m.state(), State::AgentControl);
    m.request_takeover(10_000_000, &p("alice"), "").unwrap();
    assert_eq!(m.tick(10_000_500), None);
    assert_eq!(m.tick(10_001_000), Some(Op::IdleTimeout));
    assert_eq!(m.state(), State::Handback);
}

#[test]
fn the_clock_never_runs_backwards() {
    let mut m = machine();
    m.request_takeover(5_000, &p("alice"), "").unwrap();
    // A caller passing an older time must not rewind the idle deadline or panic.
    assert_eq!(m.tick(0), None);
    assert!(m.events().windows(2).all(|w| w[0].at_ms <= w[1].at_ms));
}

#[test]
fn timeout_still_revokes_when_the_audit_log_is_full() {
    let mut m = Takeover::new(
        "c",
        Config {
            idle_timeout_ms: 100,
            max_takeover_ms: 10_000,
            max_undrained_events: 16,
        },
        0,
    )
    .unwrap();
    // Fill the log with applied transitions (each takeover/release pair adds two events).
    let mut t = 0;
    while m.events().len() < 15 {
        t += 1;
        m.request_takeover(t, &p("alice"), "").unwrap();
        t += 1;
        m.release(t, &p("alice")).unwrap();
    }
    // One more takeover fits (the 16th event), then the log is full.
    t += 1;
    let g = m.request_takeover(t, &p("alice"), "").unwrap();
    assert_eq!(m.events().len(), 16);
    // Further transitions fail closed ...
    assert_eq!(m.release(t + 1, &p("alice")), Err(Refusal::AuditFull));
    // ... but the idle timeout still takes the human off the desktop.
    assert!(m
        .authorize_input(t + 500, &human("alice"), g.epoch)
        .is_err());
    assert_eq!(m.state(), State::Handback);
}

// ---- audit log ------------------------------------------------------------------------------

fn busy_machine() -> Takeover {
    let mut m = machine();
    let op = p("ops");
    m.request_takeover(1, &p("alice"), "look").unwrap();
    let _ = m.authorize_input(2, &Actor::Agent, 1); // refused, recorded
    m.release(3, &p("alice")).unwrap();
    m.agent_request_resume(4).unwrap();
    m.request_takeover(5, &p("bob"), "").unwrap();
    m.force_revoke(6, &op, "no").unwrap();
    m.suspend(7, &op, "hold").unwrap();
    m.unsuspend(8, &op, "ok").unwrap();
    m.agent_request_resume(9).unwrap();
    m.close(10, "bye").unwrap();
    m
}

#[test]
fn every_transition_is_in_the_log_and_the_chain_verifies() {
    let m = busy_machine();
    let ops: Vec<Op> = m
        .events()
        .iter()
        .filter(|e| e.outcome == Outcome::Applied)
        .map(|e| e.op)
        .collect();
    assert_eq!(
        ops,
        vec![
            Op::Create,
            Op::RequestTakeover,
            Op::Release,
            Op::AgentResume,
            Op::RequestTakeover,
            Op::ForceRevoke,
            Op::Suspend,
            Op::Unsuspend,
            Op::AgentResume,
            Op::Close
        ]
    );
    assert!(m
        .events()
        .iter()
        .any(|e| e.op == Op::InputRefused && e.outcome == Outcome::Denied("human_holds".into())));
    let head = verify_chain("computer-1", m.events()).unwrap();
    assert_eq!(head, m.head());
}

#[test]
fn chain_is_bound_to_its_context() {
    let m = busy_machine();
    let e = verify_chain("computer-2", m.events()).unwrap_err();
    assert_eq!(e.index, 0);
}

#[test]
fn tampering_with_any_field_is_detected() {
    let m = busy_machine();
    let original = m.events().to_vec();
    let n = original.len();
    assert!(n > 8);
    for i in 0..n {
        let edits: Vec<Edit> = vec![
            Box::new(|e| e.at_ms += 1),
            Box::new(|e| e.actor.push('x')),
            Box::new(|e| e.detail.push('x')),
            Box::new(|e| e.epoch += 1),
            Box::new(|e| e.seq += 1),
            Box::new(|e| {
                e.to = if e.to == State::Closed {
                    State::AgentControl
                } else {
                    State::Closed
                }
            }),
            Box::new(|e| e.outcome = Outcome::Denied("x".into())),
            Box::new(|e| {
                e.op = if e.op == Op::Close {
                    Op::Create
                } else {
                    Op::Close
                }
            }),
        ];
        for (k, edit) in edits.iter().enumerate() {
            let mut events = original.clone();
            edit(&mut events[i]);
            assert!(
                verify_chain("computer-1", &events).is_err(),
                "edit {k} at {i} went undetected"
            );
        }
    }
}

#[test]
fn removing_reordering_or_inserting_events_is_detected() {
    let m = busy_machine();
    let original = m.events().to_vec();
    for i in 0..original.len() - 1 {
        let mut removed = original.clone();
        removed.remove(i);
        assert!(verify_chain("computer-1", &removed).is_err(), "remove {i}");
        let mut swapped = original.clone();
        swapped.swap(i, i + 1);
        assert!(verify_chain("computer-1", &swapped).is_err(), "swap {i}");
        let mut dup = original.clone();
        dup.insert(i, original[i].clone());
        assert!(verify_chain("computer-1", &dup).is_err(), "dup {i}");
    }
}

#[test]
fn a_forger_who_recomputes_hashes_is_still_caught_by_semantic_checks() {
    let m = busy_machine();
    let mut events = m.events().to_vec();
    // Pretend the Release never bumped the epoch, then re-chain every hash.
    let i = events.iter().position(|e| e.op == Op::Release).unwrap();
    events[i].epoch -= 1;
    let mut prev = genesis("computer-1");
    for e in events.iter_mut() {
        e.prev = prev;
        e.hash = e.compute_hash();
        prev = e.hash;
    }
    let err = verify_chain("computer-1", &events).unwrap_err();
    assert!(err.reason.contains("epoch"), "{err}");
}

#[test]
fn truncating_the_tail_is_only_visible_against_the_anchored_head() {
    let m = busy_machine();
    let mut events = m.events().to_vec();
    events.pop();
    let head = verify_chain("computer-1", &events).unwrap();
    assert_ne!(head, m.head(), "the anchored head exposes the truncation");
}

#[test]
fn drained_segments_chain_together() {
    let mut m = machine();
    m.request_takeover(1, &p("alice"), "").unwrap();
    let first = m.drain_events();
    let head1 = verify_segment(genesis("computer-1"), 0, &first).unwrap();
    assert!(m.events().is_empty());
    m.release(2, &p("alice")).unwrap();
    m.agent_request_resume(3).unwrap();
    let second = m.drain_events();
    let head2 = verify_segment(head1, first.len() as u64, &second).unwrap();
    assert_eq!(head2, m.head());
    // The wrong anchor is refused.
    assert!(verify_segment(Digest::ZERO, first.len() as u64, &second).is_err());
    // Seq keeps counting across drains.
    assert_eq!(m.event_count(), (first.len() + second.len()) as u64);
}

#[test]
fn events_round_trip_through_json_and_still_verify() {
    let m = busy_machine();
    let json = serde_json::to_string(m.events()).unwrap();
    let back: Vec<Event> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, m.events());
    verify_chain("computer-1", &back).unwrap();
    assert!(Digest::from_hex("zz").is_none());
    assert!(Digest::from_hex(&"g".repeat(64)).is_none());
}

#[test]
fn hostile_repetition_cannot_flood_the_log() {
    let mut m = machine();
    m.request_takeover(1, &p("alice"), "").unwrap();
    for i in 0..10_000u64 {
        let _ = m.authorize_input(2, &Actor::Agent, i);
        let _ = m.request_takeover(2, &p("mallory"), "spam");
    }
    assert!(m.events().len() < 64, "log grew to {}", m.events().len());
    assert!(m.suppressed_records() > 19_000);
    // The summary lands on the next real transition.
    m.release(3, &p("alice")).unwrap();
    let last = m.events().last().unwrap();
    assert!(
        last.detail.contains("suppressed_records="),
        "{}",
        last.detail
    );
    verify_chain("computer-1", m.events()).unwrap();
}

#[test]
fn audit_full_fails_closed_but_close_still_works() {
    let mut m = Takeover::new(
        "c",
        Config {
            idle_timeout_ms: 1_000_000,
            max_takeover_ms: 1_000_000,
            max_undrained_events: 16,
        },
        0,
    )
    .unwrap();
    let mut t = 0;
    loop {
        t += 1;
        match m.request_takeover(t, &p("a"), "") {
            Ok(_) => {}
            Err(Refusal::AuditFull) => break,
            Err(other) => panic!("unexpected {other:?}"),
        }
        t += 1;
        match m.release(t, &p("a")) {
            Ok(()) => {}
            Err(Refusal::AuditFull) => break,
            Err(other) => panic!("unexpected {other:?}"),
        }
    }
    // Fail closed: nothing that changes who may inject is accepted ...
    assert_eq!(m.suspend(t, &p("ops"), ""), Err(Refusal::AuditFull));
    // ... until the log is drained.
    let drained = m.drain_events();
    assert!(!drained.is_empty());
    assert!(m.suspend(t + 1, &p("ops"), "").is_ok());
    // Close is always accepted.
    let mut full = Takeover::new(
        "c",
        Config {
            max_undrained_events: 16,
            ..Config::default()
        },
        0,
    )
    .unwrap();
    for i in 0..40u64 {
        let _ = full.request_takeover(i, &p("a"), "");
        let _ = full.release(i, &p("a"));
    }
    assert_eq!(full.close(100, "x"), Ok(()));
    assert_eq!(full.state(), State::Closed);
}

#[test]
fn epoch_exhaustion_fails_closed_and_close_takes_the_last_value() {
    let mut m = machine();
    m.set_epoch_for_test(u64::MAX - 1);
    assert_eq!(
        m.request_takeover(1, &p("a"), ""),
        Err(Refusal::EpochExhausted)
    );
    assert_eq!(m.state(), State::AgentControl);
    m.close(2, "").unwrap();
    assert_eq!(m.epoch(), u64::MAX);
    assert_eq!(
        m.authorize_input(3, &Actor::Agent, u64::MAX),
        Err(Refusal::Closed)
    );
}

#[test]
fn bad_config_is_rejected() {
    for cfg in [
        Config {
            idle_timeout_ms: 0,
            ..Config::default()
        },
        Config {
            max_takeover_ms: 0,
            ..Config::default()
        },
        Config {
            max_undrained_events: 1,
            ..Config::default()
        },
    ] {
        assert!(Takeover::new("c", cfg, 0).is_err());
    }
    assert!(Takeover::new("", Config::default(), 0).is_err());
}

// ---- property-style tests -------------------------------------------------------------------

/// splitmix64: a tiny deterministic generator, so failures reproduce from the seed.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const NAMES: [&str; 3] = ["alice", "bob", "carol"];

/// How many distinct actors would be authorised right now, probing a clone so the real machine is
/// not disturbed. Probes the current epoch for everyone plus a spread of wrong epochs.
fn authorised_now(m: &Takeover, now: u64) -> (usize, Vec<Actor>) {
    let mut actors = vec![Actor::Agent];
    actors.extend(NAMES.iter().map(|n| human(n)));
    let mut ok = Vec::new();
    for a in &actors {
        let mut probe = m.clone();
        if probe.authorize_input(now, a, m.epoch()).is_ok() {
            ok.push(a.clone());
        }
        // No wrong epoch is ever accepted.
        for wrong in [0, m.epoch().wrapping_sub(1), m.epoch() + 1] {
            if wrong == probe.epoch() {
                continue;
            }
            let mut probe = m.clone();
            assert!(
                probe.authorize_input(now, a, wrong).is_err(),
                "wrong epoch {wrong} accepted for {a:?} in {:?} at epoch {}",
                m.state(),
                m.epoch()
            );
        }
    }
    (ok.len(), ok)
}

#[test]
fn random_sequences_never_authorise_two_actors_and_epochs_only_rise() {
    for seed in 0..300u64 {
        let mut rng = Rng(seed);
        let mut m = Takeover::new(
            "prop",
            Config {
                idle_timeout_ms: 50 + rng.below(500),
                max_takeover_ms: 200 + rng.below(2_000),
                max_undrained_events: 4_096,
            },
            0,
        )
        .unwrap();
        let mut now = 0u64;
        let mut last_epoch = m.epoch();
        let mut last_state = m.state();
        let mut drained: Vec<Event> = Vec::new();
        for step in 0..250 {
            now += rng.below(120);
            let who = p(NAMES[rng.below(3) as usize]);
            let op_p = p("ops");
            let epoch_guess = match rng.below(4) {
                0 => m.epoch(),
                1 => m.epoch().saturating_sub(1),
                2 => rng.below(40),
                _ => m.epoch() + rng.below(3),
            };
            match rng.below(14) {
                0 | 1 => {
                    let _ = m.request_takeover(now, &who, "r");
                }
                2 => {
                    let _ = m.release(now, &who);
                }
                3 | 4 => {
                    let _ = m.agent_request_resume(now);
                }
                5 => {
                    let _ = m.force_revoke(now, &op_p, "f");
                }
                6 => {
                    if rng.below(4) == 0 {
                        let _ = m.suspend(now, &op_p, "s");
                    }
                }
                7 => {
                    let _ = m.unsuspend(now, &op_p, "u");
                }
                8 => {
                    now += rng.below(3_000);
                    let _ = m.tick(now);
                }
                9 => {
                    if rng.below(40) == 0 {
                        let _ = m.close(now, "c");
                    }
                }
                10 | 11 => {
                    let _ = m.authorize_input(now, &Actor::Agent, epoch_guess);
                }
                12 => {
                    let _ = m.authorize_input(now, &Actor::Human(who), epoch_guess);
                }
                _ => {
                    if rng.below(8) == 0 {
                        drained.extend(m.drain_events());
                    }
                }
            }
            drained.extend(m.drain_events()); // keeps the probe clones below cheap
                                              // Invariant 1: at most one actor authorised, and it is the right one for the state.
            let (count, ok) = authorised_now(&m, now);
            assert!(
                count <= 1,
                "seed {seed} step {step}: {ok:?} authorised in {:?}",
                m.state()
            );
            match m.state() {
                State::AgentControl => {
                    assert!(ok.iter().all(|a| *a == Actor::Agent), "seed {seed}")
                }
                State::HumanControl => assert!(
                    ok.iter()
                        .all(|a| matches!(a, Actor::Human(h) if Some(h) == m.holder())),
                    "seed {seed}"
                ),
                _ => assert_eq!(count, 0, "seed {seed} step {step}: {:?}", m.state()),
            }
            // Invariant 2: epochs never fall; a state change implies a higher epoch.
            assert!(m.epoch() >= last_epoch, "seed {seed}");
            if m.state() != last_state {
                assert!(m.epoch() > last_epoch, "seed {seed} step {step}");
            }
            // Invariant 3: a holder exists exactly in HumanControl.
            assert_eq!(
                m.holder().is_some(),
                m.state() == State::HumanControl,
                "seed {seed} step {step}"
            );
            last_epoch = m.epoch();
            last_state = m.state();
        }
        // Invariant 4: the whole log verifies, drained or not, and ends at the machine's head.
        drained.extend(m.drain_events());
        let head = verify_chain("prop", &drained).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        assert_eq!(head, m.head(), "seed {seed}");
        // Invariant 5: every applied event moved along the pinned table.
        for e in &drained {
            if e.outcome == Outcome::Applied && e.op != Op::Create {
                let want = next_state(e.from, e.op);
                assert_eq!(want, Some(e.to), "seed {seed}: {e:?}");
            }
        }
    }
}

#[test]
fn model_check_without_time_matches_an_independent_oracle() {
    // With the clock frozen no timer fires, so an independent model of the rules (written without
    // reference to `next_state`) must agree with the machine on every accept/refuse and on the state.
    for seed in 1_000..1_400u64 {
        let mut rng = Rng(seed);
        let mut m = Takeover::new(
            "computer-1",
            Config {
                idle_timeout_ms: 1_000,
                max_takeover_ms: 10_000,
                max_undrained_events: 100_000,
            },
            0,
        )
        .unwrap();
        let mut model = (State::AgentControl, None::<usize>, 1u64); // state, holder idx, epoch
        for step in 0..200 {
            let idx = rng.below(3) as usize;
            let who = p(NAMES[idx]);
            match rng.below(8) {
                0 => {
                    let got = m.request_takeover(0, &who, "").is_ok();
                    let want = matches!(model.0, State::AgentControl | State::Handback);
                    assert_eq!(got, want, "seed {seed} step {step} takeover");
                    if want {
                        model = (State::HumanControl, Some(idx), model.2 + 1);
                    }
                }
                1 => {
                    let got = m.release(0, &who).is_ok();
                    let want = model.0 == State::HumanControl && model.1 == Some(idx);
                    assert_eq!(got, want, "seed {seed} step {step} release");
                    if want {
                        model = (State::Handback, None, model.2 + 1);
                    }
                }
                2 => {
                    let got = m.agent_request_resume(0).is_ok();
                    let want = matches!(model.0, State::AgentControl | State::Handback);
                    assert_eq!(got, want, "seed {seed} step {step} resume");
                    if want && model.0 == State::Handback {
                        model = (State::AgentControl, None, model.2 + 1);
                    }
                }
                3 => {
                    let got = m.force_revoke(0, &p("ops"), "").is_ok();
                    let want = model.0 == State::HumanControl;
                    assert_eq!(got, want, "seed {seed} step {step} revoke");
                    if want {
                        model = (State::Handback, None, model.2 + 1);
                    }
                }
                4 => {
                    let got = m.suspend(0, &p("ops"), "").is_ok();
                    let want = matches!(
                        model.0,
                        State::AgentControl | State::HumanControl | State::Handback
                    );
                    assert_eq!(got, want, "seed {seed} step {step} suspend");
                    if want {
                        model = (State::Suspended, None, model.2 + 1);
                    }
                }
                5 => {
                    let got = m.unsuspend(0, &p("ops"), "").is_ok();
                    let want = model.0 == State::Suspended;
                    assert_eq!(got, want, "seed {seed} step {step} unsuspend");
                    if want {
                        model = (State::Handback, None, model.2 + 1);
                    }
                }
                6 => {
                    // agent input with the model's epoch / a wrong epoch
                    let epoch = if rng.below(2) == 0 {
                        model.2
                    } else {
                        model.2 + 1
                    };
                    let got = m.authorize_input(0, &Actor::Agent, epoch).is_ok();
                    let want = model.0 == State::AgentControl && epoch == model.2;
                    assert_eq!(got, want, "seed {seed} step {step} agent input");
                }
                _ => {
                    let epoch = if rng.below(2) == 0 {
                        model.2
                    } else {
                        model.2 - 1
                    };
                    let got = m.authorize_input(0, &Actor::Human(who), epoch).is_ok();
                    let want =
                        model.0 == State::HumanControl && model.1 == Some(idx) && epoch == model.2;
                    assert_eq!(got, want, "seed {seed} step {step} human input");
                }
            }
            assert_eq!(
                (m.state(), m.epoch()),
                (model.0, model.2),
                "seed {seed} step {step}"
            );
        }
    }
}

#[test]
fn every_state_op_pair_is_total_and_never_panics() {
    // Drive the machine into each state, then try every public operation from there.
    for target in State::ALL {
        let mut m = machine();
        let ops = p("ops");
        match target {
            State::AgentControl => {}
            State::HumanControl => {
                m.request_takeover(1, &p("alice"), "").unwrap();
            }
            State::Handback => {
                m.request_takeover(1, &p("alice"), "").unwrap();
                m.release(2, &p("alice")).unwrap();
            }
            State::Suspended => m.suspend(1, &ops, "").unwrap(),
            State::Closed => m.close(1, "").unwrap(),
        }
        assert_eq!(m.state(), target);
        let _ = m.request_takeover(3, &p("alice"), "");
        let _ = m.release(3, &p("alice"));
        let _ = m.agent_request_resume(3);
        let _ = m.force_revoke(3, &ops, "");
        let _ = m.suspend(3, &ops, "");
        let _ = m.unsuspend(3, &ops, "");
        let _ = m.tick(u64::MAX);
        let _ = m.authorize_input(u64::MAX, &Actor::Agent, u64::MAX);
        let _ = m.authorize_input(0, &human("alice"), 0);
        let _ = m.close(3, "");
        verify_chain("computer-1", m.events()).unwrap();
    }
}

#[test]
fn external_refusals_are_recorded_rate_limited_and_chained() {
    let mut m = machine();
    for _ in 0..1000 {
        m.record_refusal(1, "viewer:abc", "view_only");
    }
    let n = m
        .events()
        .iter()
        .filter(|e| e.op == Op::InputRefused && e.outcome == Outcome::Denied("view_only".into()))
        .count();
    assert_eq!(n, 16, "recorded at most 16 per epoch");
    assert!(m.suppressed_records() >= 984);
    verify_chain("computer-1", m.events()).unwrap();
}

// ---- durability hooks -----------------------------------------------------------------------

#[test]
fn acknowledge_keeps_unpersisted_events_and_the_chain_continues() {
    let mut m = machine();
    m.request_takeover(1, &p("alice"), "").unwrap();
    let seen = m.events().to_vec();
    assert_eq!(seen.len(), 2);
    // A failed write: nothing acknowledged, nothing lost.
    assert_eq!(m.events().len(), 2);
    m.acknowledge(1);
    assert_eq!(m.events().len(), 1);
    assert_eq!(m.events()[0], seen[1]);
    m.acknowledge(99); // over-acknowledging is harmless
    assert!(m.events().is_empty());
    m.release(2, &p("alice")).unwrap();
    assert_eq!(m.events()[0].seq, 2);
    assert_eq!(m.events()[0].prev, seen[1].hash);
}

#[test]
fn token_revocation_is_a_note_that_changes_nothing_else() {
    let mut m = machine();
    let (state, epoch) = (m.state(), m.epoch());
    m.record_token_revoked(5, "operator:op1", "token=abcd");
    assert_eq!((m.state(), m.epoch()), (state, epoch));
    let e = m.events().last().unwrap().clone();
    assert_eq!(e.op, Op::TokenRevoked);
    assert_eq!(e.outcome, Outcome::Applied);
    assert_eq!((e.from, e.to, e.epoch), (state, state, epoch));
    verify_chain("computer-1", m.events()).unwrap();
    // It cannot be used to forge a state change: changing the op or detail breaks the chain.
    let mut forged = m.events().to_vec();
    forged.last_mut().unwrap().detail = "token=other".into();
    assert!(verify_chain("computer-1", &forged).is_err());
}

#[test]
fn token_revocation_notes_are_bounded() {
    let mut m = machine();
    for i in 0..200 {
        m.record_token_revoked(i, "operator:op1", "t");
    }
    assert!(m.events().len() <= 64 + 8);
    assert!(m.suppressed_records() > 0);
    verify_chain("computer-1", m.events()).unwrap();
}

#[test]
fn settings_changes_are_notes_that_change_nothing_else() {
    let mut m = machine();
    let (state, epoch) = (m.state(), m.epoch());
    m.record_settings(5, "operator:op1", Ok(()), "display.dpi 96->144");
    let e = m.events().last().unwrap().clone();
    assert_eq!(e.op, Op::SettingsChanged);
    assert_eq!(e.outcome, Outcome::Applied);
    assert_eq!((e.from, e.to, e.epoch), (state, state, epoch));
    assert_eq!(e.detail, "display.dpi 96->144");
    m.record_settings(
        6,
        "operator:op1",
        Err("loosens_hardening"),
        "limits.pids_max 100->200",
    );
    let e = m.events().last().unwrap().clone();
    assert_eq!(e.outcome, Outcome::Denied("loosens_hardening".into()));
    assert_eq!((m.state(), m.epoch()), (state, epoch));
    verify_chain("computer-1", m.events()).unwrap();
    // The detail is bounded and carries no control characters.
    m.record_settings(
        7,
        "operator:op1",
        Ok(()),
        &format!("a\nb{}", "x".repeat(1000)),
    );
    let e = m.events().last().unwrap();
    assert!(e.detail.len() <= MAX_REASON_LEN && !e.detail.contains('\n'));
    // Changing a recorded change breaks the chain.
    let mut forged = m.events().to_vec();
    forged[1].detail = "display.dpi 96->96".into();
    assert!(verify_chain("computer-1", &forged).is_err());
}

#[test]
fn refused_settings_changes_cannot_flood_the_log() {
    let mut m = machine();
    for i in 0..500 {
        m.record_settings(i, "operator:op1", Err("loosens_hardening"), "x");
    }
    assert!(m.events().len() <= 20, "{} events", m.events().len());
    assert!(m.suppressed_records() > 0);
    verify_chain("computer-1", m.events()).unwrap();
}

#[test]
fn token_minting_is_a_note_that_changes_nothing_else_and_is_bounded() {
    let mut m = machine();
    let (state, epoch) = (m.state(), m.epoch());
    m.record_token_minted(5, "tenant:acme", "token=abcd scope=view ttl_secs=60");
    assert_eq!((m.state(), m.epoch()), (state, epoch));
    let e = m.events().last().unwrap().clone();
    assert_eq!(e.op, Op::TokenMinted);
    assert_eq!(e.outcome, Outcome::Applied);
    assert_eq!((e.from, e.to, e.epoch), (state, state, epoch));
    assert_eq!(e.actor, "tenant:acme");
    verify_chain("computer-1", m.events()).unwrap();
    // Changing who minted it breaks the chain.
    let mut forged = m.events().to_vec();
    forged.last_mut().unwrap().actor = "tenant:evil".into();
    assert!(verify_chain("computer-1", &forged).is_err());
    // Bounded like revocation notes; the overflow is summarised, not lost silently.
    for i in 0..200 {
        m.record_token_minted(i, "tenant:acme", "t");
    }
    assert!(m.events().len() <= 64 + 8 + 2);
    assert!(m.suppressed_records() > 0);
    verify_chain("computer-1", m.events()).unwrap();
}

#[test]
fn takeover_timeouts_can_be_changed_and_must_stay_positive() {
    let mut m = machine();
    assert_eq!(m.timeouts(), (1_000, 10_000));
    assert!(m.set_timeouts(0, 5).is_err());
    assert!(m.set_timeouts(5, 0).is_err());
    m.set_timeouts(200, 400).unwrap();
    assert_eq!(m.timeouts(), (200, 400));
    m.request_takeover(10, &p("alice"), "").unwrap();
    // The shorter maximum applies to the takeover already running.
    assert_eq!(m.tick(10 + 400), Some(Op::MaxDuration));
}

#[test]
fn check_input_is_a_query_that_records_nothing() {
    let mut m = machine();
    let epoch = m.epoch();
    let before = m.event_count();
    assert_eq!(m.check_input(1, &Actor::Agent, epoch), Ok(()));
    assert!(matches!(
        m.check_input(1, &Actor::Agent, epoch + 5),
        Err(Refusal::StaleEpoch { .. })
    ));
    assert_eq!(
        m.check_input(1, &human("alice"), epoch),
        Err(Refusal::AgentHolds)
    );
    assert_eq!(m.event_count(), before, "queries leave no audit noise");
    m.request_takeover(2, &p("alice"), "").unwrap();
    assert_eq!(
        m.check_input(3, &Actor::Agent, epoch),
        Err(Refusal::HumanHolds)
    );
}

#[test]
fn agent_resume_records_who_asked() {
    let mut m = machine();
    m.request_takeover(1, &p("alice"), "").unwrap();
    m.release(2, &p("alice")).unwrap();
    m.agent_request_resume_with(3, "token=ag1").unwrap();
    let e = m.events().last().unwrap();
    assert_eq!((e.op, e.detail.as_str()), (Op::AgentResume, "token=ag1"));
    assert!(m.agent_request_resume_with(4, "bad\nline").is_err());
}

#[test]
fn a_machine_recovered_from_the_last_event_continues_the_chain_and_can_only_be_sealed() {
    let mut m = machine();
    m.request_takeover(500, &p("alice"), "").unwrap();
    let events = m.drain_events();
    let last = events.last().unwrap().clone();
    let head = verify_chain("computer-1", &events).unwrap();
    // The process restarted: its clock reads 3 ms, below the previous process's last reading.
    let mut r = Takeover::recover_for_sealing("computer-1", Config::default(), 3, &last).unwrap();
    assert_eq!(r.head(), head);
    assert_eq!(r.event_count(), events.len() as u64);
    assert_eq!((r.state(), r.epoch()), (State::HumanControl, last.epoch));
    // Nobody is authorised: the holder is unknown after a restart.
    assert!(r.authorize_input(3, &Actor::Agent, r.epoch()).is_err());
    assert!(r.authorize_input(3, &human("alice"), r.epoch()).is_err());
    let before = r.drain_events();
    r.close(4, "recovered").unwrap();
    let mut seg = before;
    seg.extend(r.drain_events());
    let sealed = seg.last().unwrap();
    assert_eq!((sealed.op, sealed.to), (Op::Close, State::Closed));
    assert!(
        sealed.at_ms >= last.at_ms,
        "time never goes backwards across a restart"
    );
    // The whole thing, original plus recovered, is one valid chain.
    let mut all = events;
    all.extend(seg);
    verify_chain("computer-1", &all).unwrap();
}

#[test]
fn a_closed_log_cannot_be_recovered_for_sealing() {
    let mut m = machine();
    m.close(1, "done").unwrap();
    let last = m.events().last().unwrap().clone();
    assert_eq!(
        Takeover::recover_for_sealing("computer-1", Config::default(), 0, &last).unwrap_err(),
        Refusal::Closed
    );
}

#[test]
fn events_with_unknown_fields_are_rejected() {
    let m = machine();
    let mut v = serde_json::to_value(&m.events()[0]).unwrap();
    v["extra"] = serde_json::json!(1);
    assert!(serde_json::from_value::<Event>(v).is_err());
}

#[test]
fn device_events_are_notes_with_their_own_kind_and_cannot_forge_a_transition() {
    let mut m = machine();
    let (state, epoch) = (m.state(), m.epoch());
    for (op, kind, detail) in [
        (Op::DeviceRotated, "device_rotated", "rotation=1"),
        (Op::AppInstalled, "app_installed", "digest=ab"),
        (Op::UrlOpened, "url_opened", "scheme=https host=example.com"),
        (Op::StateCleared, "state_cleared", "package=com.example.app"),
        (Op::NetworkSet, "network_set", "offline=true confirmed=true"),
    ] {
        m.record_device_event(5, op, "human:tok1", detail);
        let e = m.events().last().unwrap().clone();
        assert_eq!(e.op, op);
        assert_eq!(e.outcome, Outcome::Applied);
        assert_eq!((e.from, e.to, e.epoch), (state, state, epoch));
        assert_eq!(serde_json::to_value(e.op).unwrap(), kind);
        assert_eq!(e.detail, detail);
    }
    assert_eq!((m.state(), m.epoch()), (state, epoch));
    verify_chain("computer-1", m.events()).unwrap();
    // Any op that is not a device note is ignored: this cannot record a takeover, a refusal or
    // a close.
    let n = m.events().len();
    for op in Op::ALL.iter().filter(|o| !Op::DEVICE_NOTES.contains(o)) {
        m.record_device_event(6, *op, "human:tok1", "x");
    }
    assert_eq!(m.events().len(), n);
    // Editing the kind or the detail breaks the chain.
    let mut forged = m.events().to_vec();
    forged.last_mut().unwrap().op = Op::UrlOpened;
    assert!(verify_chain("computer-1", &forged).is_err());
}

#[test]
fn device_events_are_bounded_like_the_other_notes() {
    let mut m = machine();
    for i in 0..200 {
        m.record_device_event(i, Op::DeviceRotated, "human:t", "rotation=1");
    }
    assert!(m.events().len() <= 64 + 8);
    assert!(m.suppressed_records() > 0);
    verify_chain("computer-1", m.events()).unwrap();
}

#[test]
fn op_tags_are_pinned_and_unique() {
    let mut tags: Vec<u8> = Op::ALL.iter().map(|o| o.tag()).collect();
    tags.sort_unstable();
    assert_eq!(tags, (1..=19).collect::<Vec<u8>>());
    tags.dedup();
    assert_eq!(tags.len(), 19);
}
