#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Shared fixtures: a world with a log directory, an anchor directory in a different place, a
//! signing key, and helpers that run a realistic Computer lifetime through the real pipeline.

use computer_audit::{
    anchor_path, log_path, AnchorPolicy, AuditSink, DurableAudit, DurableConfig, FileAnchorSink,
    FileAuditSink, KeyProvider, ManualWallClock, SoftKey, VerifierKey,
};
use computer_takeover::{
    AuditHook, Config, Digest, Event, Flush, Op, Outcome, Principal, State, Takeover,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

pub mod server;
pub mod tls;

pub struct World {
    pub dir: tempfile::TempDir,
    pub computer: String,
    pub key: Arc<SoftKey>,
    pub wall: ManualWallClock,
}

impl World {
    pub fn new(computer: &str) -> World {
        World {
            dir: tempfile::tempdir().unwrap(),
            computer: computer.to_string(),
            key: Arc::new(SoftKey::from_seed(computer_audit::DEFAULT_KEY_NAME, [42; 32]).unwrap()),
            wall: ManualWallClock::new(1_700_000_000_000),
        }
    }

    pub fn audit_dir(&self) -> PathBuf {
        self.dir.path().join("audit")
    }

    pub fn anchor_dir(&self) -> PathBuf {
        self.dir.path().join("anchors")
    }

    pub fn log(&self) -> PathBuf {
        log_path(&self.audit_dir(), &self.computer)
    }

    pub fn anchors(&self) -> PathBuf {
        anchor_path(&self.anchor_dir(), &self.computer)
    }

    pub fn trusted(&self) -> Vec<VerifierKey> {
        vec![self.key.verifier().unwrap()]
    }

    pub fn cfg(&self) -> DurableConfig {
        DurableConfig {
            policy: AnchorPolicy {
                every_n_events: 1000,
                interval: Duration::from_secs(3600),
                on_transition: true,
            },
            fail_grace: Duration::from_secs(60),
        }
    }

    pub fn audit(&self) -> DurableAudit {
        let sink = FileAuditSink::open(&self.log(), &self.computer).unwrap();
        let anchors = FileAnchorSink::open(&self.anchors()).unwrap();
        DurableAudit::create(
            &self.computer,
            Box::new(sink),
            Box::new(anchors),
            self.key.clone(),
            self.cfg(),
            Arc::new(self.wall.clone()),
        )
        .unwrap()
    }
}

pub fn machine(computer: &str) -> Takeover {
    Takeover::new(
        computer,
        Config {
            idle_timeout_ms: 1_000_000,
            max_takeover_ms: 10_000_000,
            max_undrained_events: 4096,
        },
        0,
    )
    .unwrap()
}

/// Runs `cycles` takeover/handback/resume cycles (each transition flushed and therefore anchored),
/// optionally closing and sealing. Returns the events of the whole lifetime.
pub fn lifetime(w: &World, cycles: usize, seal: bool) -> Vec<Event> {
    let mut m = machine(&w.computer);
    let mut a = w.audit();
    a.flush(&mut m, Flush::Transition).unwrap();
    let alice = Principal::new("alice").unwrap();
    let mut t = 10;
    for _ in 0..cycles {
        m.request_takeover(t, &alice, "check the form").unwrap();
        a.flush(&mut m, Flush::Transition).unwrap();
        t += 10;
        m.release(t, &alice).unwrap();
        a.flush(&mut m, Flush::Transition).unwrap();
        t += 10;
        m.agent_request_resume(t).unwrap();
        a.flush(&mut m, Flush::Transition).unwrap();
        t += 10;
        w.wall.advance(1_000);
    }
    if seal {
        m.close(t, "deleted").unwrap();
        a.flush(&mut m, Flush::Seal).unwrap();
    }
    drop(a);
    FileAuditSink::open(&w.log(), &w.computer)
        .unwrap()
        .read_all()
        .unwrap()
}

/// Lines of a text file, keeping their newlines.
pub fn lines(path: &std::path::Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap();
    text.split_inclusive('\n').map(str::to_string).collect()
}

pub fn write_lines(path: &std::path::Path, lines: &[String]) {
    std::fs::write(path, lines.concat()).unwrap();
}

/// Builds a valid chain of events by hand, for tests that do not need the arbiter (the crash
/// children, which must be able to continue a chain across processes).
pub struct ChainBuilder {
    pub context: String,
    pub events: Vec<Event>,
}

impl ChainBuilder {
    pub fn new(context: &str) -> Self {
        let mut b = Self {
            context: context.to_string(),
            events: Vec::new(),
        };
        b.push(
            Op::Create,
            State::AgentControl,
            State::AgentControl,
            "system",
            "created",
            false,
        );
        b
    }

    /// Continues a chain whose newest event is `last`.
    pub fn continuing(context: &str, last: Event) -> Self {
        Self {
            context: context.to_string(),
            events: vec![last],
        }
    }

    pub fn push(
        &mut self,
        op: Op,
        from: State,
        to: State,
        actor: &str,
        detail: &str,
        denied: bool,
    ) {
        let prev = self.events.last();
        let (seq, prev_hash, mut epoch, at) = prev
            .map_or((0, computer_takeover::genesis(&self.context), 1, 0), |p| {
                (p.seq + 1, p.hash, p.epoch, p.at_ms + 1)
            });
        if from != to {
            epoch += 1;
        }
        let mut e = Event {
            seq,
            at_ms: at,
            op,
            outcome: if denied {
                Outcome::Denied("stale_epoch".into())
            } else {
                Outcome::Applied
            },
            from,
            to,
            epoch,
            actor: actor.to_string(),
            detail: detail.to_string(),
            prev: prev_hash,
            hash: Digest::ZERO,
        };
        e.hash = e.compute_hash();
        self.events.push(e);
    }

    /// The state after the newest event.
    pub fn state(&self) -> State {
        self.events.last().map_or(State::AgentControl, |e| e.to)
    }

    /// Appends `n` more events: takeover cycles with refusals in between.
    pub fn extend(&mut self, n: usize, noise_detail: &str) {
        for i in 0..n {
            let s = self.state();
            match s {
                State::AgentControl if i % 2 == 0 => self.push(
                    Op::RequestTakeover,
                    s,
                    State::HumanControl,
                    "human:alice",
                    noise_detail,
                    false,
                ),
                State::HumanControl if i % 2 == 0 => self.push(
                    Op::Release,
                    s,
                    State::Handback,
                    "human:alice",
                    noise_detail,
                    false,
                ),
                State::Handback => self.push(
                    Op::AgentResume,
                    s,
                    State::AgentControl,
                    "agent",
                    noise_detail,
                    false,
                ),
                _ => self.push(Op::InputRefused, s, s, "agent", noise_detail, true),
            }
        }
    }
}

pub fn flip_bit(bytes: &mut [u8], byte: usize, bit: u8) {
    bytes[byte] ^= 1 << bit;
}
