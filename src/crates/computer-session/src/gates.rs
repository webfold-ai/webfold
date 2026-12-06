//! Post-start validity gates as first-class results.
//!
//! Adapted from `drumsd-core/src/gates.rs` (Drums Labs, Apache-2.0; see `NOTICE`). The gate names
//! here are this crate's own; the shape (typed results, pending is never valid, a missing gate is
//! never valid, a failed gate outside the required set still invalidates) is the adapted part.
//!
//! Every Computer start produces a [`GateReport`]. The Computer is **valid** only when every
//! required gate passed. A gate that has not resolved yet (the alive gate resolves a while after
//! the desktop answered) makes the verdict *pending*, never valid. An invalid Computer is
//! quarantined ([`GateReport::next_step`]) rather than silently retried; any retry is an explicit
//! new attempt, recorded in the [`AttemptLedger`] with the seconds it wasted.

use serde::{Deserialize, Serialize};

/// A named check. The strings are stable API.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gate {
    /// The hardening in force equals the hardening requested.
    Hardening,
    /// The desktop's display answers.
    DisplayReady,
    /// The workload's process tree is confined (own uid, cgroup, namespaces as configured).
    Isolation,
    /// Everything started is still alive a settle period after the desktop answered.
    AliveAfterStart,
    /// Added only as *failed*, when the OOM killer took a task of the Computer.
    NoOomKill,
    /// Added only as *failed*, when the Computer was quarantined during the episode.
    NotQuarantined,
    /// The placement a Computer was admitted with (segment, image class, dial key) still matches
    /// the policy in force. Evaluated by the manager before a Computer serves and on every tick;
    /// not part of [`Gate::ALL`] (it is not a start gate) but a failure of it is a quarantine.
    Placement,
}

impl Gate {
    /// The gates a Computer must pass to be valid. [`Gate::NoOomKill`] and
    /// [`Gate::NotQuarantined`] are never added as passed, so they are not here.
    pub const ALL: [Gate; 4] = [
        Gate::Hardening,
        Gate::DisplayReady,
        Gate::Isolation,
        Gate::AliveAfterStart,
    ];

    /// The stable name.
    pub fn as_str(&self) -> &'static str {
        match self {
            Gate::Hardening => "hardening",
            Gate::DisplayReady => "display_ready",
            Gate::Isolation => "isolation",
            Gate::AliveAfterStart => "alive_after_start",
            Gate::NoOomKill => "no_oom_kill",
            Gate::NotQuarantined => "not_quarantined",
            Gate::Placement => "placement",
        }
    }
}

/// How a gate resolved.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateStatus {
    /// Proven.
    Pass,
    /// Disproven.
    Fail,
    /// Not resolved yet.
    Pending,
}

/// One gate's result.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GateResult {
    /// Which gate.
    pub gate: Gate,
    /// How it resolved.
    pub status: GateStatus,
    /// Seconds the check itself took.
    pub seconds: f64,
    /// Machine-readable evidence (expected/got, missing processes, ...).
    pub detail: serde_json::Value,
}

impl GateResult {
    /// A passed gate.
    pub fn pass(gate: Gate, seconds: f64, detail: serde_json::Value) -> Self {
        Self {
            gate,
            status: GateStatus::Pass,
            seconds,
            detail,
        }
    }

    /// A failed gate.
    pub fn fail(gate: Gate, seconds: f64, detail: serde_json::Value) -> Self {
        Self {
            gate,
            status: GateStatus::Fail,
            seconds,
            detail,
        }
    }

    /// A gate that has not resolved yet.
    pub fn pending(gate: Gate) -> Self {
        Self {
            gate,
            status: GateStatus::Pending,
            seconds: 0.0,
            detail: serde_json::Value::Null,
        }
    }
}

/// The verdict over a report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verdict", rename_all = "snake_case")]
pub enum Validity {
    /// Every required gate passed and nothing failed.
    Valid,
    /// Nothing failed, but these gates have not resolved.
    Pending {
        /// The unresolved gates.
        gates: Vec<Gate>,
    },
    /// These gates failed (or are missing).
    Invalid {
        /// The failed gates.
        gates: Vec<Gate>,
    },
}

/// What to do about a verdict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NextStep {
    /// Valid: serve it.
    Proceed,
    /// Pending: do not serve it as valid yet; re-read the report when the gates resolve.
    Wait(Vec<Gate>),
    /// Invalid: quarantine it. There is no silent retry.
    Quarantine {
        /// Names of the failed gates, in check order.
        reason: String,
    },
}

/// The gates of one start.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct GateReport {
    /// Results in check order; one per gate (a later push replaces an earlier one).
    pub gates: Vec<GateResult>,
}

impl GateReport {
    /// Adds a result, replacing an earlier result for the same gate (a pending one resolving).
    pub fn push(&mut self, r: GateResult) {
        self.gates.retain(|g| g.gate != r.gate);
        self.gates.push(r);
    }

    /// The result for `gate`, if any.
    pub fn get(&self, gate: Gate) -> Option<&GateResult> {
        self.gates.iter().find(|g| g.gate == gate)
    }

    /// The first failed gate, in check order.
    pub fn first_failure(&self) -> Option<&GateResult> {
        self.gates.iter().find(|g| g.status == GateStatus::Fail)
    }

    /// Seconds spent in checks.
    pub fn seconds(&self) -> f64 {
        self.gates.iter().map(|g| g.seconds).sum()
    }

    /// Valid only when every required gate is present and passed. A missing required gate counts
    /// as failed: a report can never be valid by omission. A failed gate outside `required`
    /// still invalidates it, and failed wins over pending.
    pub fn validity(&self, required: &[Gate]) -> Validity {
        let mut failed = vec![];
        let mut pending = vec![];
        for g in required {
            match self.get(*g).map(|r| r.status) {
                Some(GateStatus::Pass) => {}
                Some(GateStatus::Pending) => pending.push(*g),
                Some(GateStatus::Fail) | None => failed.push(*g),
            }
        }
        for r in &self.gates {
            if r.status == GateStatus::Fail && !failed.contains(&r.gate) {
                failed.push(r.gate);
            }
        }
        if !failed.is_empty() {
            Validity::Invalid { gates: failed }
        } else if !pending.is_empty() {
            Validity::Pending { gates: pending }
        } else {
            Validity::Valid
        }
    }

    /// The decision for this report: serve, wait, or quarantine. Never "retry".
    pub fn next_step(&self, required: &[Gate]) -> NextStep {
        match self.validity(required) {
            Validity::Valid => NextStep::Proceed,
            Validity::Pending { gates } => NextStep::Wait(gates),
            Validity::Invalid { gates } => NextStep::Quarantine {
                reason: gates.iter().map(Gate::as_str).collect::<Vec<_>>().join(","),
            },
        }
    }
}

/// One failed start attempt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Attempt {
    /// 1-based attempt number.
    pub n: u32,
    /// Why it failed.
    pub why: String,
    /// Seconds it took before it was known to have failed.
    pub wasted_seconds: f64,
}

/// Every failed attempt of one Computer and what they cost. Persisted in the journal record, so
/// the cost of retries is visible after a restart.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct AttemptLedger {
    failures: Vec<Attempt>,
}

impl AttemptLedger {
    /// Records a failed attempt; returns its number.
    pub fn record_failure(&mut self, why: impl Into<String>, wasted_seconds: f64) -> u32 {
        let n = u32::try_from(self.failures.len())
            .unwrap_or(u32::MAX)
            .saturating_add(1);
        self.failures.push(Attempt {
            n,
            why: why.into(),
            wasted_seconds: if wasted_seconds.is_finite() {
                wasted_seconds.max(0.0)
            } else {
                0.0
            },
        });
        n
    }

    /// Failed attempts so far.
    pub fn attempts(&self) -> u32 {
        u32::try_from(self.failures.len()).unwrap_or(u32::MAX)
    }

    /// Seconds spent on attempts that failed.
    pub fn wasted_seconds(&self) -> f64 {
        self.failures.iter().map(|a| a.wasted_seconds).sum()
    }

    /// The failed attempts, oldest first.
    pub fn failures(&self) -> &[Attempt] {
        &self.failures
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use serde_json::json;

    fn all_pass() -> GateReport {
        let mut r = GateReport::default();
        for g in Gate::ALL {
            r.push(GateResult::pass(g, 0.01, json!({})));
        }
        r
    }

    #[test]
    fn valid_only_when_all_required_pass() {
        let mut r = all_pass();
        assert_eq!(r.validity(&Gate::ALL), Validity::Valid);
        r.push(GateResult::pending(Gate::AliveAfterStart));
        assert_eq!(
            r.validity(&Gate::ALL),
            Validity::Pending {
                gates: vec![Gate::AliveAfterStart]
            }
        );
        r.push(GateResult::fail(
            Gate::Isolation,
            0.1,
            json!({"expected": "a", "got": "b"}),
        ));
        assert_eq!(
            r.validity(&Gate::ALL),
            Validity::Invalid {
                gates: vec![Gate::Isolation]
            }
        );
    }

    #[test]
    fn pending_is_never_valid() {
        let mut r = all_pass();
        r.push(GateResult::pending(Gate::AliveAfterStart));
        assert_ne!(r.validity(&Gate::ALL), Validity::Valid);
        assert_eq!(
            r.next_step(&Gate::ALL),
            NextStep::Wait(vec![Gate::AliveAfterStart])
        );
        // and resolving it makes it valid
        r.push(GateResult::pass(Gate::AliveAfterStart, 5.0, json!({})));
        assert_eq!(r.next_step(&Gate::ALL), NextStep::Proceed);
        assert_eq!(r.gates.len(), Gate::ALL.len());
    }

    #[test]
    fn missing_gate_is_never_valid() {
        let mut r = GateReport::default();
        r.push(GateResult::pass(Gate::Hardening, 0.0, json!(null)));
        assert_eq!(
            r.validity(&[Gate::Hardening, Gate::Isolation]),
            Validity::Invalid {
                gates: vec![Gate::Isolation]
            }
        );
        assert_eq!(
            GateReport::default().validity(&Gate::ALL),
            Validity::Invalid {
                gates: Gate::ALL.to_vec()
            }
        );
    }

    #[test]
    fn a_failed_gate_outside_the_required_set_still_invalidates() {
        let mut r = GateReport::default();
        r.push(GateResult::pass(Gate::Hardening, 0.0, json!(null)));
        r.push(GateResult::fail(Gate::DisplayReady, 0.0, json!(null)));
        assert_eq!(
            r.validity(&[Gate::Hardening]),
            Validity::Invalid {
                gates: vec![Gate::DisplayReady]
            }
        );
    }

    #[test]
    fn an_oom_kill_or_quarantine_invalidates_a_fully_passed_report() {
        for g in [Gate::NoOomKill, Gate::NotQuarantined] {
            let mut r = all_pass();
            r.push(GateResult::fail(g, 0.0, json!({"why": 1})));
            assert_eq!(r.validity(&Gate::ALL), Validity::Invalid { gates: vec![g] });
            assert!(!Gate::ALL.contains(&g), "only ever added as failed");
        }
        // failed wins over pending
        let mut p = GateReport::default();
        p.push(GateResult::pending(Gate::AliveAfterStart));
        p.push(GateResult::fail(Gate::NotQuarantined, 0.0, json!(null)));
        assert!(matches!(
            p.validity(&[Gate::AliveAfterStart]),
            Validity::Invalid { .. }
        ));
    }

    #[test]
    fn invalid_means_quarantine_not_retry() {
        let mut r = all_pass();
        r.push(GateResult::fail(Gate::DisplayReady, 1.5, json!({})));
        r.push(GateResult::fail(Gate::Isolation, 0.5, json!({})));
        assert_eq!(
            r.next_step(&Gate::ALL),
            NextStep::Quarantine {
                reason: "display_ready,isolation".into()
            }
        );
        assert_eq!(r.first_failure().unwrap().gate, Gate::DisplayReady);
        assert!((r.seconds() - (0.02 + 1.5 + 0.5)).abs() < 1e-9);
    }

    #[test]
    fn names_are_stable() {
        for g in Gate::ALL
            .iter()
            .chain([Gate::NoOomKill, Gate::NotQuarantined].iter())
        {
            assert_eq!(serde_json::to_value(g).unwrap(), json!(g.as_str()));
        }
    }

    #[test]
    fn the_ledger_counts_attempts_and_wasted_seconds() {
        let mut l = AttemptLedger::default();
        assert_eq!((l.attempts(), l.wasted_seconds()), (0, 0.0));
        assert_eq!(l.record_failure("display never answered", 2.5), 1);
        assert_eq!(l.record_failure("exited at once", 0.25), 2);
        assert_eq!(l.record_failure("bad", f64::NAN), 3);
        assert_eq!(l.record_failure("neg", -4.0), 4);
        assert_eq!(l.attempts(), 4);
        assert!((l.wasted_seconds() - 2.75).abs() < 1e-9);
        assert_eq!(l.failures()[1].why, "exited at once");
        let back: AttemptLedger =
            serde_json::from_str(&serde_json::to_string(&l).unwrap()).unwrap();
        assert_eq!(back, l);
    }
}
