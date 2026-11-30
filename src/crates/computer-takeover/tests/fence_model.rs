//! Oracle model check of the touch fence: 300 random sequences of frames, verdicts and arbiter
//! transitions, against an independent model of what a device would see.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use computer_takeover::input::{
    Holder, InputOutcome, Phase, Pointer, SinkError, TouchFence, TouchFrame, TouchSink, Verdict,
};
use std::collections::BTreeMap;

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

/// A device that enforces the touch protocol and remembers under which epoch each pointer went down.
#[derive(Default)]
struct Device {
    down: BTreeMap<u8, u64>,
    /// Epoch the *next* frame is injected under (set by the harness before each call).
    now_epoch: u64,
    violations: Vec<String>,
    releases: u32,
}
impl TouchSink for Device {
    fn touch(&mut self, f: &TouchFrame) -> Result<InputOutcome, SinkError> {
        for p in &f.pointers {
            match p.phase {
                Phase::Down => {
                    if self.down.insert(p.id, self.now_epoch).is_some() {
                        self.violations.push(format!("down twice {}", p.id));
                    }
                }
                Phase::Move => match self.down.get(&p.id) {
                    None => self
                        .violations
                        .push(format!("move of a pointer not down {}", p.id)),
                    Some(e) if *e != self.now_epoch => self.violations.push(format!(
                        "move under epoch {} of a gesture from {e}",
                        self.now_epoch
                    )),
                    _ => {}
                },
                Phase::Up => {
                    if self.down.remove(&p.id).is_none() {
                        self.violations
                            .push(format!("up of a pointer not down {}", p.id));
                    }
                }
                Phase::Cancel => {
                    self.down.remove(&p.id);
                }
            }
        }
        Ok(InputOutcome::Delivered)
    }
    fn release_all(&mut self) {
        self.releases += 1;
        self.down.clear();
    }
}

#[test]
fn three_hundred_random_sequences_never_break_the_device_protocol_or_outlive_a_grant() {
    for seed in 1..=300u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        let mut fence = TouchFence::new();
        let mut dev = Device::default();
        // The arbiter model: a current epoch and who holds it.
        let mut epoch = 1u64;
        let mut holder = Holder::Agent;
        let mut seq = 0u32;
        for step in 0..200 {
            seq += 1;
            match rng.below(10) {
                // A transition: epoch bumps, holder changes, the lane syncs (as Computer does).
                0 | 1 => {
                    epoch += 1;
                    holder = if rng.below(2) == 0 {
                        Holder::Agent
                    } else {
                        Holder::Human(rng.below(3))
                    };
                    dev.now_epoch = epoch;
                    // Usually the lane syncs at once; sometimes it has not yet, and the next frame's
                    // own check has to catch the stale gesture.
                    if rng.below(10) < 7 {
                        fence.cancel_if_stale(&mut dev, epoch);
                        assert!(
                            dev.down.is_empty(),
                            "seed {seed} step {step}: a pointer from an older epoch survived a transition"
                        );
                    }
                }
                // A frame from a random sender.
                _ => {
                    let sender = match rng.below(3) {
                        0 => Holder::Agent,
                        n => Holder::Human(n),
                    };
                    let permitted = sender == holder;
                    // A stale sender presents the previous epoch.
                    let presented = if permitted || rng.below(2) == 0 {
                        epoch
                    } else {
                        epoch - 1
                    };
                    let verdict = if permitted && presented == epoch {
                        Verdict::Permit { epoch }
                    } else {
                        Verdict::Deny
                    };
                    let n = 1 + rng.below(3) as usize;
                    let mut ptrs = Vec::new();
                    let mut used = Vec::new();
                    for _ in 0..n {
                        let id = rng.below(6) as u8;
                        if used.contains(&id) {
                            continue;
                        }
                        used.push(id);
                        let phase = match rng.below(4) {
                            0 => Phase::Down,
                            1 | 2 => Phase::Move,
                            _ => Phase::Up,
                        };
                        ptrs.push(Pointer::new(id, 0.25, 0.75, phase));
                    }
                    let frame = TouchFrame::new(seq, ptrs);
                    dev.now_epoch = epoch;
                    let before = dev.down.clone();
                    let r = fence.apply(&mut dev, &frame, sender, verdict);
                    if verdict == Verdict::Deny {
                        assert_eq!(r, Err(SinkError::Refused), "seed {seed} step {step}");
                        // A denied frame never adds or moves anything.
                        for (id, e) in &dev.down {
                            assert_eq!(
                                before.get(id),
                                Some(e),
                                "seed {seed} step {step}: denied frame changed the device"
                            );
                        }
                    }
                }
            }
            assert!(
                dev.violations.is_empty(),
                "seed {seed} step {step}: {:?}",
                dev.violations
            );
            // The fence and the device agree about what is down.
            let dev_ids: Vec<u8> = dev.down.keys().copied().collect();
            assert_eq!(fence.down_ids(), dev_ids, "seed {seed} step {step}");
            // Every pointer on the device went down under the epoch the fence recorded.
            if let Some(e) = fence.epoch() {
                assert!(
                    dev.down.values().all(|d| *d == e),
                    "seed {seed} step {step}"
                );
                assert!(e <= epoch, "seed {seed} step {step}");
            } else {
                assert!(dev.down.is_empty(), "seed {seed} step {step}");
            }
        }
        // End of life: release_all leaves nothing down.
        fence.cancel_all(&mut dev);
        assert!(dev.down.is_empty(), "seed {seed}");
    }
}

#[test]
fn a_swipe_cut_by_a_takeover_ends_in_cancel_and_the_tail_is_dropped() {
    let mut fence = TouchFence::new();
    let mut dev = Device {
        now_epoch: 7,
        ..Device::default()
    };
    let h = Holder::Agent;
    let p = |ph, x| Pointer::new(0, x, 0.5, ph);
    fence
        .apply(
            &mut dev,
            &TouchFrame::new(1, vec![p(Phase::Down, 0.1)]),
            h,
            Verdict::Permit { epoch: 7 },
        )
        .unwrap();
    for i in 0..5u32 {
        fence
            .apply(
                &mut dev,
                &TouchFrame::new(2 + i, vec![p(Phase::Move, 0.2 + 0.1 * i as f32)]),
                h,
                Verdict::Permit { epoch: 7 },
            )
            .unwrap();
    }
    // The human takes over: epoch 8; the agent's next frame is denied.
    assert_eq!(
        fence.apply(
            &mut dev,
            &TouchFrame::new(8, vec![p(Phase::Move, 0.9)]),
            h,
            Verdict::Deny
        ),
        Err(SinkError::Refused)
    );
    assert!(dev.down.is_empty());
    // And the rest (more moves and the Up) is dropped.
    for ph in [Phase::Move, Phase::Move, Phase::Up] {
        assert_eq!(
            fence.apply(
                &mut dev,
                &TouchFrame::new(9, vec![p(ph, 0.95)]),
                h,
                Verdict::Deny
            ),
            Err(SinkError::Refused)
        );
    }
    assert!(dev.violations.is_empty());
}
