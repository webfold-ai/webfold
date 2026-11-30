#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! 300 random sequences of agent and human touch, takeovers, handbacks, revocations, suspensions and
//! timeouts against a mobile Computer, checked against a model that is independent of the lane and
//! the fence: it predicts, from the arbiter's own status, whether each frame may be injected, and
//! checks that the device never holds a finger from a grant that has ended.

mod common;

use common::*;
use computer_session::{Scope, TouchError, Verified};
use computer_takeover::input::{InputOutcome, Phase, Pointer, SinkError, TouchFrame, TouchSink};
use computer_takeover::State;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Owner {
    Agent,
    Human(String),
}

fn frame(rng: &mut Rng, seq: u32) -> TouchFrame {
    let id = rng.below(3) as u8;
    let phase = match rng.below(5) {
        0 | 1 => Phase::Down,
        2 | 3 => Phase::Move,
        _ => Phase::Up,
    };
    let x = rng.below(100) as f32 / 100.0;
    let y = rng.below(100) as f32 / 100.0;
    TouchFrame::new(seq, vec![Pointer::new(id, x, y, phase)])
}

#[test]
fn three_hundred_random_sequences_keep_the_device_clean_and_the_arbiter_honest() {
    for seed in 1..=300u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let r = rig();
        let ops = auth(&r.computer, Scope::Operator);
        let view = auth(&r.computer, Scope::View);
        let agent = r.computer.agent_handle().unwrap();
        let mut sink = agent.touch_sink();
        let mut ctl: Vec<Verified> = vec![
            auth(&r.computer, Scope::Control),
            auth(&r.computer, Scope::Control),
        ];
        // The epoch each control token was granted at its takeover.
        let mut gesture: Option<(Owner, u64)> = None;
        let mut seq = 0u32;

        for step in 0..120 {
            if r.computer.is_closed() {
                // Idle or lifetime timeout: closing must have released everything.
                assert!(r.device.down_ids().is_empty(), "seed {seed} step {step}");
                break;
            }
            seq += 1;
            let status = r.computer.status();
            let ev_before = r.device.events().len();
            let down_before = r.device.down_ids();
            match rng.below(14) {
                // The agent sends a frame.
                0..=3 => {
                    let f = frame(&mut rng, seq);
                    let permitted =
                        status.state == State::AgentControl && agent.epoch() == status.epoch;
                    let res = sink.touch(&f);
                    if !permitted {
                        assert!(
                            matches!(res, Err(SinkError::Refused)),
                            "seed {seed} step {step}: {res:?}"
                        );
                        // A refused frame never adds anything to the device (it may only cancel).
                        assert!(
                            r.device.events()[ev_before..].iter().all(|e| matches!(
                                e,
                                computer_android::fake::DeviceEvent::Touch {
                                    phase: Phase::Cancel,
                                    ..
                                }
                            )),
                            "seed {seed} step {step}"
                        );
                    } else {
                        assert!(
                            !matches!(res, Err(SinkError::Refused)),
                            "seed {seed} step {step}: {res:?}"
                        );
                        if res == Ok(InputOutcome::Delivered)
                            && down_before.is_empty()
                            && f.pointers[0].phase == Phase::Down
                        {
                            gesture = Some((Owner::Agent, status.epoch));
                        }
                    }
                }
                // A human control token sends a frame (granted epoch = the epoch of its takeover).
                4..=7 => {
                    let i = rng.below(2) as usize;
                    let f = frame(&mut rng, seq);
                    let t = ctl[i].clone();
                    let holds = status.state == State::HumanControl
                        && status.holder.as_deref() == Some(t.id.as_str());
                    let res = r.computer.human_touch(&t, &f);
                    if !holds {
                        assert!(res.is_err(), "seed {seed} step {step}: {res:?}");
                        assert!(
                            r.device.events()[ev_before..].iter().all(|e| matches!(
                                e,
                                computer_android::fake::DeviceEvent::Touch {
                                    phase: Phase::Cancel,
                                    ..
                                }
                            )),
                            "seed {seed} step {step}"
                        );
                    } else {
                        match res {
                            Ok(InputOutcome::Delivered)
                                if down_before.is_empty() && f.pointers[0].phase == Phase::Down =>
                            {
                                gesture = Some((Owner::Human(t.id.clone()), status.epoch));
                            }
                            Ok(_) | Err(TouchError::Sink(SinkError::Invalid(_))) => {}
                            other => panic!("seed {seed} step {step}: holder refused {other:?}"),
                        }
                    }
                }
                // A view token sends a frame: never injected.
                8 => {
                    let f = frame(&mut rng, seq);
                    assert_eq!(r.computer.human_touch(&view, &f), Err(TouchError::ViewOnly));
                    assert_eq!(
                        r.device.events().len(),
                        ev_before,
                        "seed {seed} step {step}: a view token reached the device"
                    );
                }
                9 => {
                    let i = rng.below(2) as usize;
                    let _ = r.computer.takeover(&ctl[i].clone(), "x");
                }
                10 => {
                    let i = rng.below(2) as usize;
                    let _ = r.computer.handback(&ctl[i].clone());
                    let _ = agent.resume();
                }
                11 => match rng.below(4) {
                    0 => {
                        let _ = r.computer.force_revoke(&ops, "x");
                    }
                    1 => {
                        let _ = r.computer.suspend(&ops, "x");
                    }
                    2 => {
                        let _ = r.computer.unsuspend(&ops, "x");
                        let _ = agent.resume();
                    }
                    _ => {
                        let _ = agent.resume();
                    }
                },
                12 => {
                    // Revoke a control token and mint a replacement.
                    let i = rng.below(2) as usize;
                    r.computer.revoke_token_as(&ops, &ctl[i].id).unwrap();
                    ctl[i] = auth(&r.computer, Scope::Control);
                }
                _ => {
                    r.clock.advance(rng.below(3) * 3 * 60 * 1000);
                    r.computer.tick();
                }
            }

            // ---- invariants after every step ----
            assert!(
                r.device.violations().is_empty(),
                "seed {seed} step {step}: {:?}",
                r.device.violations()
            );
            let s = r.computer.status();
            let down = r.device.down_ids();
            if !down.is_empty() {
                let (owner, epoch) = gesture.clone().unwrap_or_else(|| {
                    panic!("seed {seed} step {step}: a finger is down with no recorded gesture")
                });
                assert_eq!(
                    epoch, s.epoch,
                    "seed {seed} step {step}: a finger from epoch {epoch} is down in epoch {}",
                    s.epoch
                );
                match (&s.state, &owner) {
                    (State::AgentControl, Owner::Agent) => {}
                    (State::HumanControl, Owner::Human(id)) => {
                        assert_eq!(s.holder.as_deref(), Some(id.as_str()))
                    }
                    (st, o) => panic!("seed {seed} step {step}: finger of {o:?} down in {st:?}"),
                }
            }
            if matches!(s.state, State::Handback | State::Suspended | State::Closed) {
                assert!(
                    down.is_empty(),
                    "seed {seed} step {step}: finger down in {:?}",
                    s.state
                );
            }
            if down.is_empty() {
                gesture = None;
            }
        }
        r.computer.close("end");
        assert!(r.device.down_ids().is_empty(), "seed {seed}");
        let a = r.computer.audit();
        computer_takeover::verify_chain(&a.context, &a.events).unwrap();
    }
}
