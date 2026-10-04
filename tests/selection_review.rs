//! F3 candidate selection: fixed-denominator case scoring, explicit terminal
//! classes, quality floors, and the named refusals for timeout, omission and
//! forged metrics over `webfold::acquisition::evaluation`.
//!
//! Protocol authority: `docs/VERIFIED-RECOVERY-ENGINE.md` §6 (F3 row). Every
//! fixture is the evaluator's real input. The negative control for the whole
//! file is `selection_review_rejects_an_omitted_registered_case`: disabling the
//! omission check in a throwaway copy's `evaluate` turns that test red at its
//! named expectation, and restoring the source passes.

use webfold::acquisition::evaluation::{
    evaluate, CaseVerdict, Evaluation, EvaluationPolicy, EvaluationRefusal, MetricValue, Schedule,
    Submission, TerminalClass, WitnessCounts,
};

const DEADLINE_MS: u64 = 300;

/// A witness whose counts describe only content obligations.
fn witness(obligations: u32, recovered: u32, available: bool) -> WitnessCounts {
    WitnessCounts {
        obligations,
        recovered,
        structure_expected: 0,
        structure_present: 0,
        unwanted_known: 0,
        unwanted_leaked: 0,
        available,
    }
}

fn schedule(cases: &[u32]) -> Schedule {
    Schedule::new(cases.iter().copied())
}

fn submission(verdicts: Vec<CaseVerdict>) -> Submission {
    Submission { verdicts }
}

fn policy() -> EvaluationPolicy {
    EvaluationPolicy::new(DEADLINE_MS)
}

fn accepted(case: u32, obligations: u32) -> CaseVerdict {
    CaseVerdict::new(
        case,
        TerminalClass::Accepted,
        10,
        witness(obligations, obligations, true),
    )
}

fn partial(case: u32, obligations: u32, recovered: u32) -> CaseVerdict {
    CaseVerdict::new(
        case,
        TerminalClass::Partial,
        10,
        witness(obligations, recovered, true),
    )
}

fn refused(case: u32, obligations: u32) -> CaseVerdict {
    CaseVerdict::new(
        case,
        TerminalClass::Refused,
        10,
        witness(obligations, 0, true),
    )
}

fn unavailable(case: u32) -> CaseVerdict {
    CaseVerdict::new(case, TerminalClass::Unavailable, 10, witness(0, 0, false))
}

/// Assert a named refusal and return it so the caller can pin its payload.
fn assert_refused(
    result: Result<Evaluation, EvaluationRefusal>,
    expected: &str,
    what: &str,
) -> EvaluationRefusal {
    match result {
        Ok(evaluation) => panic!(
            "{what}: expected refusal {expected}, got an evaluation over {} cases",
            evaluation.denominator
        ),
        Err(refusal) => {
            assert_eq!(
                refusal.name(),
                expected,
                "{what}: unexpected refusal {refusal:?}"
            );
            refusal
        }
    }
}

/// Every registered case is counted once: the denominator is the schedule, not
/// the number of verdicts a candidate chose to return.
#[test]
fn selection_review_counts_every_registered_case_once() {
    let evaluation = evaluate(
        &schedule(&[39, 155, 977]),
        &submission(vec![accepted(39, 4), unavailable(155), refused(977, 2)]),
        &policy(),
    )
    .expect("a complete submission over the fixed schedule is scored");

    assert_eq!(
        evaluation.denominator, 3,
        "the denominator is the registered population"
    );
    assert_eq!(
        evaluation.cases.len(),
        3,
        "every registered case has one outcome"
    );
    assert_eq!(
        evaluation
            .cases
            .iter()
            .map(|outcome| outcome.case)
            .collect::<Vec<_>>(),
        vec![39, 155, 977],
        "outcomes follow the registered order"
    );
    assert_eq!(evaluation.tally(TerminalClass::Accepted), 1);
    assert_eq!(evaluation.tally(TerminalClass::Partial), 0);
    assert_eq!(evaluation.tally(TerminalClass::Refused), 1);
    assert_eq!(evaluation.tally(TerminalClass::Unavailable), 1);
    assert_eq!(evaluation.tally(TerminalClass::Exhausted), 0);
    // Content recall is distinct from structure and leakage and covers known
    // gold only: case 39 contributes 4/4, case 155 has unknown gold, case 977
    // contributes 0/2. Unknown gold is not a zero.
    assert_eq!(evaluation.recall, Some(4.0 / 6.0));
    assert_eq!(
        evaluation.structure, None,
        "no case declares structure gold"
    );
    assert_eq!(evaluation.leakage, None, "no case declares an unwanted set");
    assert_eq!(evaluation.availability, 2.0 / 3.0);
    assert_eq!(
        evaluation.case(977).map(|outcome| outcome.recall),
        Some(Some(0.0)),
        "a scored refusal still contributes its zero recall to the fixed denominator"
    );
    assert_eq!(
        evaluation.case(155).map(|outcome| outcome.class),
        Some(TerminalClass::Unavailable)
    );
}

/// A registered case with no verdict shrinks the denominator if dropped and
/// must refuse by name instead.
#[test]
fn selection_review_rejects_an_omitted_registered_case() {
    let refusal = assert_refused(
        evaluate(
            &schedule(&[39, 155, 977]),
            &submission(vec![accepted(39, 1), refused(977, 1)]),
            &policy(),
        ),
        "omitted_case",
        "a registered case with no verdict",
    );
    match refusal {
        EvaluationRefusal::OmittedCase { case } => {
            assert_eq!(case, 155, "the omitted case must be named");
        }
        other => panic!("expected an omitted case refusal, got {other:?}"),
    }
}

/// A verdict for a case the schedule does not register would move the
/// denominator and must refuse by name.
#[test]
fn selection_review_rejects_a_case_outside_the_registered_denominator() {
    let refusal = assert_refused(
        evaluate(
            &schedule(&[39, 977]),
            &submission(vec![accepted(39, 1), accepted(512, 1), refused(977, 1)]),
            &policy(),
        ),
        "unknown_case",
        "a verdict for an unregistered case",
    );
    match refusal {
        EvaluationRefusal::UnknownCase { case } => {
            assert_eq!(case, 512, "the unregistered case must be named");
        }
        other => panic!("expected an unknown case refusal, got {other:?}"),
    }
}

/// One case contributes once; neither a duplicated verdict nor a duplicated
/// registration may double its weight.
#[test]
fn selection_review_rejects_a_case_counted_twice() {
    let refusal = assert_refused(
        evaluate(
            &schedule(&[39, 977]),
            &submission(vec![accepted(39, 1), accepted(39, 1), refused(977, 1)]),
            &policy(),
        ),
        "duplicate_case",
        "one case submitted twice",
    );
    match refusal {
        EvaluationRefusal::DuplicateCase { case } => {
            assert_eq!(case, 39, "the duplicated case must be named");
        }
        other => panic!("expected a duplicate case refusal, got {other:?}"),
    }
    assert_refused(
        evaluate(
            &schedule(&[39, 39]),
            &submission(vec![accepted(39, 1), accepted(39, 1)]),
            &policy(),
        ),
        "duplicate_case",
        "one case registered twice",
    );
}

/// A case past its evaluation deadline is inconclusive and refuses by name.
#[test]
fn selection_review_rejects_a_case_past_its_evaluation_deadline() {
    let mut verdict = accepted(39, 4);
    verdict.elapsed_ms = DEADLINE_MS + 1;
    assert_eq!(
        assert_refused(
            evaluate(&schedule(&[39]), &submission(vec![verdict]), &policy()),
            "timed_out",
            "a case one millisecond past its deadline",
        ),
        EvaluationRefusal::TimedOut {
            case: 39,
            limit_ms: DEADLINE_MS,
            elapsed_ms: DEADLINE_MS + 1,
        }
    );
}

/// §6: a timeout exception cannot become a successful refusal because its
/// diagnostic is nonempty. The elapsed time refuses before the class is scored.
#[test]
fn selection_review_rejects_a_timeout_masquerading_as_a_verified_refusal() {
    let mut verdict = refused(977, 2);
    verdict.elapsed_ms = 30_000;
    assert_eq!(
        assert_refused(
            evaluate(&schedule(&[977]), &submission(vec![verdict]), &policy()),
            "timed_out",
            "an over-deadline case classed as a refusal",
        ),
        EvaluationRefusal::TimedOut {
            case: 977,
            limit_ms: DEADLINE_MS,
            elapsed_ms: 30_000,
        }
    );
}

/// The deadline is a closed bound: a case at exactly its deadline is scored.
#[test]
fn selection_review_accepts_a_case_at_its_deadline() {
    let mut verdict = accepted(39, 1);
    verdict.elapsed_ms = DEADLINE_MS;
    evaluate(&schedule(&[39]), &submission(vec![verdict]), &policy())
        .expect("a case at its deadline is not past it");
}

/// A declared recall the witness counts cannot support is a forged metric and
/// must refuse with both values named.
#[test]
fn selection_review_rejects_a_forged_recall_metric() {
    let mut verdict = refused(39, 4);
    verdict.declared.recall = Some(1.0);
    let refusal = assert_refused(
        evaluate(&schedule(&[39]), &submission(vec![verdict]), &policy()),
        "forged_metric",
        "a declared recall of 1.0 over a witness that recovered nothing",
    );
    match refusal {
        EvaluationRefusal::ForgedMetric {
            case,
            measure,
            claimed,
            computed,
        } => {
            assert_eq!(case, 39);
            assert_eq!(measure, "recall");
            assert_eq!(claimed, MetricValue::Ratio(Some(1.0)));
            assert_eq!(computed, MetricValue::Ratio(Some(0.0)));
        }
        other => panic!("expected a forged metric refusal, got {other:?}"),
    }
}

/// A declared availability the witness contradicts is a forged metric too.
#[test]
fn selection_review_rejects_a_forged_availability_metric() {
    let mut verdict = accepted(39, 2);
    verdict.declared.available = false;
    let refusal = assert_refused(
        evaluate(&schedule(&[39]), &submission(vec![verdict]), &policy()),
        "forged_metric",
        "a declared unavailability over an observed source",
    );
    match refusal {
        EvaluationRefusal::ForgedMetric {
            measure,
            claimed,
            computed,
            ..
        } => {
            assert_eq!(measure, "availability");
            assert_eq!(claimed, MetricValue::Flag(false));
            assert_eq!(computed, MetricValue::Flag(true));
        }
        other => panic!("expected a forged metric refusal, got {other:?}"),
    }
}

/// §6: a verified refusal is never counted as recovered content, so a refusal
/// class that retains recovered obligations is inconsistent with its witness.
#[test]
fn selection_review_rejects_a_refusal_retaining_recovered_content() {
    let verdict = CaseVerdict::new(39, TerminalClass::Refused, 10, witness(4, 2, true));
    let refusal = assert_refused(
        evaluate(&schedule(&[39]), &submission(vec![verdict]), &policy()),
        "forged_verdict",
        "a refusal class with two recovered obligations",
    );
    match refusal {
        EvaluationRefusal::ForgedVerdict { case, reason } => {
            assert_eq!(case, 39);
            assert_eq!(reason, "non-success class retains recovered content");
        }
        other => panic!("expected a forged verdict refusal, got {other:?}"),
    }
}

/// Acceptance names every known obligation; an acceptance missing one is a
/// partial document and must not take the accepted class.
#[test]
fn selection_review_rejects_an_acceptance_missing_a_known_obligation() {
    let verdict = CaseVerdict::new(39, TerminalClass::Accepted, 10, witness(4, 3, true));
    let refusal = assert_refused(
        evaluate(&schedule(&[39]), &submission(vec![verdict]), &policy()),
        "forged_verdict",
        "an acceptance with three of four known obligations",
    );
    match refusal {
        EvaluationRefusal::ForgedVerdict { case, reason } => {
            assert_eq!(case, 39);
            assert_eq!(reason, "acceptance misses a known obligation");
        }
        other => panic!("expected a forged verdict refusal, got {other:?}"),
    }
}

/// An unavailable case observed no source; declaring an observation contradicts
/// the class.
#[test]
fn selection_review_rejects_an_unavailable_case_declaring_availability() {
    let verdict = CaseVerdict::new(39, TerminalClass::Unavailable, 10, witness(0, 0, true));
    let refusal = assert_refused(
        evaluate(&schedule(&[39]), &submission(vec![verdict]), &policy()),
        "forged_verdict",
        "an unavailable class over an observed source",
    );
    match refusal {
        EvaluationRefusal::ForgedVerdict { case, reason } => {
            assert_eq!(case, 39);
            assert_eq!(reason, "unavailable case declares an observed source");
        }
        other => panic!("expected a forged verdict refusal, got {other:?}"),
    }
}

/// The recall floor is checked over the fixed denominator with known gold only;
/// 6/8 under a 0.9 floor refuses with the aggregate named.
#[test]
fn selection_review_rejects_a_candidate_below_the_recall_floor() {
    let mut policy = policy();
    policy.min_recall = Some(0.9);
    let refusal = assert_refused(
        evaluate(
            &schedule(&[39, 977]),
            &submission(vec![partial(39, 4, 2), accepted(977, 4)]),
            &policy,
        ),
        "below_quality_floor",
        "an aggregate recall of 6/8 under a 0.9 floor",
    );
    match refusal {
        EvaluationRefusal::BelowQualityFloor {
            measure,
            floor,
            observed,
        } => {
            assert_eq!(measure, "content_recall");
            assert_eq!(floor, 0.9);
            assert_eq!(observed, Some(0.75));
        }
        other => panic!("expected a below-floor refusal, got {other:?}"),
    }
}

/// Leakage is a ceiling: a candidate that leaks half of a known unwanted set
/// under a zero-leak floor refuses with the aggregate named.
#[test]
fn selection_review_rejects_a_candidate_above_the_leakage_floor() {
    let mut policy = policy();
    policy.max_leakage = Some(0.0);
    let leaky = CaseVerdict::new(
        39,
        TerminalClass::Accepted,
        10,
        WitnessCounts {
            obligations: 2,
            recovered: 2,
            structure_expected: 0,
            structure_present: 0,
            unwanted_known: 2,
            unwanted_leaked: 1,
            available: true,
        },
    );
    let refusal = assert_refused(
        evaluate(&schedule(&[39]), &submission(vec![leaky]), &policy),
        "below_quality_floor",
        "a leakage of 1/2 under a zero ceiling",
    );
    match refusal {
        EvaluationRefusal::BelowQualityFloor {
            measure,
            floor,
            observed,
        } => {
            assert_eq!(measure, "unwanted_leakage");
            assert_eq!(floor, 0.0);
            assert_eq!(observed, Some(0.5));
        }
        other => panic!("expected a below-floor refusal, got {other:?}"),
    }
}

/// Availability is the observed-source fraction of the fixed denominator.
#[test]
fn selection_review_rejects_a_candidate_below_the_availability_floor() {
    let mut policy = policy();
    policy.min_availability = Some(0.75);
    let refusal = assert_refused(
        evaluate(
            &schedule(&[39, 155, 977]),
            &submission(vec![accepted(39, 1), unavailable(155), accepted(977, 1)]),
            &policy,
        ),
        "below_quality_floor",
        "two of three observed sources under a 0.75 floor",
    );
    match refusal {
        EvaluationRefusal::BelowQualityFloor {
            measure,
            floor,
            observed,
        } => {
            assert_eq!(measure, "availability");
            assert_eq!(floor, 0.75);
            assert_eq!(observed, Some(2.0 / 3.0));
        }
        other => panic!("expected a below-floor refusal, got {other:?}"),
    }
}

/// Unknown gold remains unknown: a recall floor cannot be certified by a
/// submission whose cases carry no obligation set, and fails closed.
#[test]
fn selection_review_refuses_a_floor_over_unmeasurable_gold() {
    let mut policy = policy();
    policy.min_recall = Some(0.5);
    let refusal = assert_refused(
        evaluate(
            &schedule(&[155]),
            &submission(vec![unavailable(155)]),
            &policy,
        ),
        "below_quality_floor",
        "a recall floor over a case with unknown gold",
    );
    match refusal {
        EvaluationRefusal::BelowQualityFloor {
            measure, observed, ..
        } => {
            assert_eq!(measure, "content_recall");
            assert_eq!(observed, None, "unknown gold is not a zero");
        }
        other => panic!("expected a below-floor refusal, got {other:?}"),
    }
}

/// The whole point of candidate selection: a submission that meets every
/// declared floor is admitted, with per-class and per-measure evidence intact.
#[test]
fn selection_review_selects_a_candidate_meeting_every_quality_floor() {
    let mut policy = policy();
    policy.min_recall = Some(0.8);
    policy.min_structure = Some(1.0);
    policy.max_leakage = Some(0.0);
    policy.min_availability = Some(0.5);

    let structured = CaseVerdict::new(
        39,
        TerminalClass::Accepted,
        100,
        WitnessCounts {
            obligations: 4,
            recovered: 4,
            structure_expected: 3,
            structure_present: 3,
            unwanted_known: 2,
            unwanted_leaked: 0,
            available: true,
        },
    );
    let mut at_deadline = partial(977, 2, 1);
    at_deadline.elapsed_ms = DEADLINE_MS;
    let evaluation = evaluate(
        &schedule(&[39, 155, 977]),
        &submission(vec![structured, unavailable(155), at_deadline]),
        &policy,
    )
    .expect("a candidate that meets every declared floor is selected");

    assert_eq!(evaluation.denominator, 3);
    assert_eq!(evaluation.recall, Some(5.0 / 6.0));
    assert_eq!(evaluation.structure, Some(1.0));
    assert_eq!(evaluation.leakage, Some(0.0));
    assert_eq!(evaluation.availability, 2.0 / 3.0);
    assert_eq!(evaluation.tally(TerminalClass::Accepted), 1);
    assert_eq!(evaluation.tally(TerminalClass::Partial), 1);
    assert_eq!(evaluation.tally(TerminalClass::Unavailable), 1);
    assert_eq!(
        evaluation
            .classes
            .iter()
            .map(|tally| tally.count)
            .sum::<usize>(),
        3,
        "the class tallies partition the fixed denominator"
    );
}

/// An empty schedule has no denominator and fails closed.
#[test]
fn selection_review_refuses_an_empty_schedule() {
    assert_refused(
        evaluate(
            &Schedule::new(Vec::<u32>::new()),
            &Submission {
                verdicts: Vec::new(),
            },
            &policy(),
        ),
        "empty_schedule",
        "no registered case",
    );
}

/// The terminal classes are registered with stable names, and only the two
/// recovered-content classes claim content.
#[test]
fn selection_review_registers_every_terminal_class_with_a_stable_name() {
    assert_eq!(TerminalClass::ALL.len(), 5, "five terminal classes");
    let names: Vec<&str> = TerminalClass::ALL
        .iter()
        .map(|class| class.name())
        .collect();
    assert_eq!(
        names,
        vec!["accepted", "partial", "refused", "unavailable", "exhausted"]
    );
    assert!(TerminalClass::Accepted.recovers() && TerminalClass::Partial.recovers());
    assert!(!TerminalClass::Refused.recovers());
    assert!(!TerminalClass::Unavailable.recovers());
    assert!(!TerminalClass::Exhausted.recovers());
}
