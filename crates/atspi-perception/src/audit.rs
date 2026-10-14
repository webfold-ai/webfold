//! The session audit trail and its execution incidents.
//!
//! Every act attempt against a session is recorded, in order, with its outcome. A refusal or a
//! failure also opens an incident: the agent is told it is in one, and a later act that succeeds
//! closes the open incidents and names the act that closed them. That is the Artemis idea of an
//! execution incident, minus the model-side context handling, which belongs to the agent.
//!
//! Pure data, no bus, so the bookkeeping is unit-testable on its own.

use std::collections::VecDeque;

use serde::Serialize;

use crate::agent::ActionKind;
use crate::error::{ActError, ActErrorCode};

/// How many entries the log keeps. The oldest entry is dropped first; an incident whose entry
/// is dropped is dropped with it, so the log never names an entry it no longer holds.
pub const AUDIT_CAPACITY: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// Written to the journal before the act's side effect. Never held in memory, and never
    /// counted by the incident logic. The outcome record that follows carries the same `seq`.
    Attempted,
    /// The effect was carried out.
    Performed,
    /// Refused before any side effect: the act was not allowed to happen.
    Refused,
    /// Attempted and failed, or stopped by the wallclock budget, where a side effect may or may
    /// not have happened. The incident hint says to re-observe.
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditEntry {
    pub seq: u64,
    pub revision: u64,
    pub handle: String,
    pub kind: String,
    pub outcome: Outcome,
    /// The refusal or failure code, or `None` for a performed act.
    pub code: Option<String>,
    pub message: Option<String>,
    /// For a performed act: the mechanism that carried it out.
    pub mechanism: Option<String>,
    /// For an incident: the `seq` of the performed act that closed it.
    pub resolved_by: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct AuditLog {
    entries: VecDeque<AuditEntry>,
    next_seq: u64,
    /// `seq`s of refusals and failures not yet closed by a performed act, oldest first.
    open: Vec<u64>,
}

impl AuditLog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn entries(&self) -> impl Iterator<Item = &AuditEntry> {
        self.entries.iter()
    }

    /// The `seq` the next recorded entry will take. Reading it records nothing.
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }

    /// The most recently recorded entry, if any.
    pub fn last_entry(&self) -> Option<&AuditEntry> {
        self.entries.back()
    }

    /// Refusals and failures not yet closed, oldest first.
    pub fn open_incidents(&self) -> Vec<&AuditEntry> {
        self.open
            .iter()
            .filter_map(|seq| self.entries.iter().find(|e| e.seq == *seq))
            .collect()
    }

    /// Records a performed act and closes every open incident: the agent has since done something
    /// that worked, so the earlier trouble is no longer the current state of the session.
    pub fn record_performed(
        &mut self,
        revision: u64,
        handle: &str,
        kind: ActionKind,
        mechanism: &str,
    ) -> u64 {
        let seq = self.push(AuditEntry {
            seq: 0,
            revision,
            handle: handle.to_string(),
            kind: kind.as_str().to_string(),
            outcome: Outcome::Performed,
            code: None,
            message: None,
            mechanism: Some(mechanism.to_string()),
            resolved_by: None,
        });
        for open_seq in std::mem::take(&mut self.open) {
            if let Some(entry) = self.entries.iter_mut().find(|e| e.seq == open_seq) {
                entry.resolved_by = Some(seq);
            }
        }
        seq
    }

    /// Records a refusal or failure and opens an incident for it.
    pub fn record_error(
        &mut self,
        revision: u64,
        handle: &str,
        kind: ActionKind,
        err: &ActError,
    ) -> u64 {
        let outcome = if err.code == ActErrorCode::ActuationFailed {
            Outcome::Failed
        } else {
            Outcome::Refused
        };
        let seq = self.push(AuditEntry {
            seq: 0,
            revision,
            handle: handle.to_string(),
            kind: kind.as_str().to_string(),
            outcome,
            code: Some(err.code.as_str().to_string()),
            message: Some(err.message.clone()),
            mechanism: None,
            resolved_by: None,
        });
        self.open.push(seq);
        seq
    }

    fn push(&mut self, mut entry: AuditEntry) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        entry.seq = seq;
        if self.entries.len() == AUDIT_CAPACITY {
            if let Some(dropped) = self.entries.pop_front() {
                self.open.retain(|s| *s != dropped.seq);
            }
        }
        self.entries.push_back(entry);
        seq
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal() -> ActError {
        ActError::revision_mismatch(3, 2)
    }

    #[test]
    fn a_refusal_opens_an_incident_and_a_later_success_closes_it() {
        let mut log = AuditLog::new();
        let bad = log.record_error(2, "e4", ActionKind::Click, &refusal());
        assert_eq!(log.open_incidents().len(), 1);
        assert_eq!(log.open_incidents()[0].seq, bad);

        let good = log.record_performed(3, "e5", ActionKind::Fill, "EditableText");
        assert!(log.open_incidents().is_empty());
        let closed = log.entries().find(|e| e.seq == bad).unwrap();
        assert_eq!(closed.resolved_by, Some(good));
        assert_eq!(closed.outcome, Outcome::Refused);
    }

    #[test]
    fn an_actuation_failure_is_a_failed_outcome_and_a_refusal_is_not() {
        let mut log = AuditLog::new();
        log.record_error(
            1,
            "e1",
            ActionKind::Key,
            &ActError::actuation_failed("key", "no device"),
        );
        log.record_error(1, "e2", ActionKind::Click, &refusal());
        let outcomes: Vec<Outcome> = log.entries().map(|e| e.outcome).collect();
        assert_eq!(outcomes, vec![Outcome::Failed, Outcome::Refused]);
    }

    #[test]
    fn a_performed_act_records_its_mechanism_and_no_code() {
        let mut log = AuditLog::new();
        log.record_performed(
            1,
            "e0",
            ActionKind::Click,
            "org.a11y.atspi.Action#do_action(0)",
        );
        let entry = log.entries().next().unwrap();
        assert_eq!(entry.outcome, Outcome::Performed);
        assert!(entry.code.is_none());
        assert_eq!(
            entry.mechanism.as_deref(),
            Some("org.a11y.atspi.Action#do_action(0)")
        );
    }

    #[test]
    fn sequence_numbers_are_strictly_increasing_across_outcomes() {
        let mut log = AuditLog::new();
        let a = log.record_error(1, "e0", ActionKind::Click, &refusal());
        let b = log.record_performed(1, "e0", ActionKind::Click, "m");
        let c = log.record_error(2, "e0", ActionKind::Click, &refusal());
        assert!(a < b && b < c);
    }

    #[test]
    fn the_log_is_bounded_and_drops_an_incident_with_its_entry() {
        let mut log = AuditLog::new();
        let first = log.record_error(1, "e0", ActionKind::Click, &refusal());
        for _ in 0..AUDIT_CAPACITY {
            log.record_performed(1, "e0", ActionKind::Click, "m");
        }
        assert_eq!(log.entries().count(), AUDIT_CAPACITY);
        assert!(log.entries().all(|e| e.seq != first));
        // The incident was closed by the performed acts before it fell off the end, and the open
        // list never names a dropped entry.
        assert!(log.open_incidents().is_empty());
    }

    #[test]
    fn attempted_serializes_as_attempted() {
        assert_eq!(
            serde_json::to_string(&Outcome::Attempted).unwrap(),
            "\"attempted\""
        );
    }

    #[test]
    fn next_seq_is_the_seq_of_the_next_record_and_reading_it_records_nothing() {
        let mut log = AuditLog::new();
        assert_eq!(log.next_seq(), 0);
        assert_eq!(log.next_seq(), 0);
        assert!(log.last_entry().is_none());
        let seq = log.record_performed(1, "e0", ActionKind::Click, "m");
        assert_eq!(seq, 0);
        assert_eq!(log.next_seq(), 1);
        assert_eq!(log.last_entry().map(|e| e.seq), Some(0));
    }

    #[test]
    fn an_open_incident_that_falls_off_the_log_is_no_longer_reported() {
        let mut log = AuditLog::new();
        let stuck = log.record_error(1, "e0", ActionKind::Click, &refusal());
        for _ in 0..AUDIT_CAPACITY {
            log.record_error(1, "e0", ActionKind::Click, &refusal());
        }
        assert!(log.entries().all(|e| e.seq != stuck));
        assert!(log.open_incidents().iter().all(|e| e.seq != stuck));
    }
}
