//! Candidate evaluation: fixed-denominator case scoring, explicit terminal
//! classes and declared quality floors.
//!
//! Protocol authority: `docs/VERIFIED-RECOVERY-ENGINE.md` §6, task F3. The
//! schedule fixes the denominator before any candidate is evaluated; every
//! registered case contributes exactly once, and a submission that omits,
//! duplicates or invents a case is refused by name instead of being scored on a
//! smaller or larger population. Per case the evaluator re-derives content
//! recall, structure and unwanted-content leakage from the raw witness counts;
//! a declared measure that differs from its recomputed value is a forged
//! metric. A timeout is not a success class: a case past its evaluation
//! deadline refuses the evaluation even when its claimed class is a refusal, so
//! a timeout cannot masquerade as a verified refusal. Unknown gold remains
//! unknown: a case without a fixed obligation, structure or unwanted set
//! contributes no value to that aggregate, and a floor over an unmeasurable
//! aggregate fails closed.
//!
//! | check | refusal | what it stops |
//! |---|---|---|
//! | non-empty schedule | `empty_schedule` | an evaluation with no denominator |
//! | unique registration | `duplicate_case` | one case counted twice |
//! | registered population | `unknown_case`, `omitted_case` | a verdict outside the schedule, or a registered case silently dropped |
//! | per-case deadline | `timed_out` | an inconclusive case scored as a terminal outcome |
//! | recomputed measures | `forged_metric` | a declared recall/structure/leakage/availability the witness does not support |
//! | class/witness consistency | `forged_verdict` | a terminal class the counts contradict |
//! | declared floors | `below_quality_floor` | an aggregate below a minimum, above a leakage maximum, or unmeasurable |
//!
//! Partiality: [`evaluate`] returns `Result<Evaluation, EvaluationRefusal>`;
//! every refusal names the case or measure that caused it. This core scores a
//! submitted evaluation; it executes no acquisition and reads no corpus.

use std::collections::{BTreeMap, BTreeSet};

/// The terminal class of one evaluated case.
///
/// The five classes are the scored outcomes: `Accepted` and `Partial` carry
/// recovered requested content; `Refused`, `Unavailable` and `Exhausted` do
/// not. A timeout is not a class here; it refuses through
/// [`EvaluationRefusal::TimedOut`] because an inconclusive case has no score.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TerminalClass {
    /// Every known requested-content obligation is present in the output.
    Accepted,
    /// A proper nonempty subset of the known obligations is present.
    Partial,
    /// An explicit refusal with a named acquisition reason.
    Refused,
    /// The source was not available.
    Unavailable,
    /// Budget or fuel was exhausted before content acceptance.
    Exhausted,
}

impl TerminalClass {
    /// Every registered terminal class.
    pub const ALL: &'static [TerminalClass] = &[
        TerminalClass::Accepted,
        TerminalClass::Partial,
        TerminalClass::Refused,
        TerminalClass::Unavailable,
        TerminalClass::Exhausted,
    ];

    /// The recorded name of one terminal class.
    pub fn name(self) -> &'static str {
        match self {
            TerminalClass::Accepted => "accepted",
            TerminalClass::Partial => "partial",
            TerminalClass::Refused => "refused",
            TerminalClass::Unavailable => "unavailable",
            TerminalClass::Exhausted => "exhausted",
        }
    }

    /// Whether this class carries recovered requested content.
    pub fn recovers(self) -> bool {
        matches!(self, TerminalClass::Accepted | TerminalClass::Partial)
    }
}

/// The raw counts behind one case verdict; the evaluator re-derives every
/// measure from these, never from the declaration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WitnessCounts {
    /// Known requested-content obligations; zero means unknown gold.
    pub obligations: u32,
    /// Independently observed obligations present in the output.
    pub recovered: u32,
    /// Known expected structure facts; zero means unknown structure gold.
    pub structure_expected: u32,
    /// Structure facts present in the output.
    pub structure_present: u32,
    /// Known unwanted-content blocks; zero means an unknown unwanted set.
    pub unwanted_known: u32,
    /// Unwanted blocks that leaked into the output.
    pub unwanted_leaked: u32,
    /// Whether the acquisition observed a source response.
    pub available: bool,
}

/// One declared or recomputed metric value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MetricValue {
    /// A fraction; `None` when the population is unknown.
    Ratio(Option<f64>),
    /// A boolean fact.
    Flag(bool),
}

/// The quality measures one verdict declares; the evaluator compares each
/// against the value recomputed from [`WitnessCounts`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeclaredQuality {
    /// Recovered over known obligations; `None` when content gold is unknown.
    pub recall: Option<f64>,
    /// Present over expected structure facts; `None` when structure gold is unknown.
    pub structure: Option<f64>,
    /// Leaked over known unwanted blocks; `None` when the unwanted set is unknown.
    pub leakage: Option<f64>,
    /// Whether the source was observed.
    pub available: bool,
}

impl DeclaredQuality {
    /// The measures the witness counts actually support.
    pub fn from_witness(witness: &WitnessCounts) -> Self {
        Self {
            recall: ratio(witness.recovered, witness.obligations),
            structure: ratio(witness.structure_present, witness.structure_expected),
            leakage: ratio(witness.unwanted_leaked, witness.unwanted_known),
            available: witness.available,
        }
    }
}

/// One case verdict as submitted by a candidate run.
#[derive(Clone, Debug, PartialEq)]
pub struct CaseVerdict {
    /// The registered case this verdict scores.
    pub case: u32,
    /// The claimed terminal class.
    pub class: TerminalClass,
    /// Wall-clock milliseconds the case took to evaluate.
    pub elapsed_ms: u64,
    /// The raw counts every measure is recomputed from.
    pub witness: WitnessCounts,
    /// The candidate's declared measures; checked against the witness.
    pub declared: DeclaredQuality,
}

impl CaseVerdict {
    /// A verdict whose declared measures are exactly the witness-derived ones.
    pub fn new(case: u32, class: TerminalClass, elapsed_ms: u64, witness: WitnessCounts) -> Self {
        Self {
            case,
            class,
            elapsed_ms,
            witness,
            declared: DeclaredQuality::from_witness(&witness),
        }
    }
}

/// The fixed evaluation population: the denominator every submission is scored
/// against.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schedule {
    /// The registered case ids, in evaluation order.
    pub cases: Vec<u32>,
}

impl Schedule {
    /// Register `cases` as the fixed denominator.
    pub fn new(cases: impl IntoIterator<Item = u32>) -> Self {
        Self {
            cases: cases.into_iter().collect(),
        }
    }

    /// The number of registered cases.
    pub fn len(&self) -> usize {
        self.cases.len()
    }

    /// Whether no case is registered.
    pub fn is_empty(&self) -> bool {
        self.cases.is_empty()
    }

    /// Whether `case` is registered.
    pub fn contains(&self, case: u32) -> bool {
        self.cases.contains(&case)
    }
}

/// One candidate's per-case verdicts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Submission {
    /// The submitted verdicts, in submission order.
    pub verdicts: Vec<CaseVerdict>,
}

/// The floors and deadline one evaluation is scored against.
///
/// A `None` floor declares no requirement. A `Some` floor fails closed when its
/// aggregate is unmeasurable (no case supplies the needed gold), so an unknown
/// population is never success credit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EvaluationPolicy {
    /// The most wall-clock milliseconds one case may take.
    pub deadline_ms: u64,
    /// Minimum aggregate content recall.
    pub min_recall: Option<f64>,
    /// Minimum aggregate structure presence.
    pub min_structure: Option<f64>,
    /// Maximum aggregate unwanted-content leakage.
    pub max_leakage: Option<f64>,
    /// Minimum observed-source fraction of the fixed denominator.
    pub min_availability: Option<f64>,
}

impl EvaluationPolicy {
    /// A policy with `deadline_ms` and no declared floors.
    pub fn new(deadline_ms: u64) -> Self {
        Self {
            deadline_ms,
            min_recall: None,
            min_structure: None,
            max_leakage: None,
            min_availability: None,
        }
    }
}

/// The named reason one evaluation was not admitted.
#[derive(Clone, Debug, PartialEq)]
pub enum EvaluationRefusal {
    /// The schedule registers no case: there is no denominator to score.
    EmptySchedule,
    /// One case id is registered or submitted more than once.
    DuplicateCase { case: u32 },
    /// A verdict names a case the schedule does not register.
    UnknownCase { case: u32 },
    /// A registered case has no verdict: the fixed denominator would shrink.
    OmittedCase { case: u32 },
    /// A case exceeded its evaluation deadline; the case is inconclusive.
    TimedOut {
        case: u32,
        limit_ms: u64,
        elapsed_ms: u64,
    },
    /// A declared measure differs from the recomputed one.
    ForgedMetric {
        case: u32,
        measure: &'static str,
        claimed: MetricValue,
        computed: MetricValue,
    },
    /// The terminal class contradicts the witness counts.
    ForgedVerdict { case: u32, reason: &'static str },
    /// A fixed-denominator aggregate missed a declared floor.
    BelowQualityFloor {
        measure: &'static str,
        floor: f64,
        observed: Option<f64>,
    },
}

impl EvaluationRefusal {
    /// The recorded name of one refusal.
    pub fn name(&self) -> &'static str {
        match self {
            EvaluationRefusal::EmptySchedule => "empty_schedule",
            EvaluationRefusal::DuplicateCase { .. } => "duplicate_case",
            EvaluationRefusal::UnknownCase { .. } => "unknown_case",
            EvaluationRefusal::OmittedCase { .. } => "omitted_case",
            EvaluationRefusal::TimedOut { .. } => "timed_out",
            EvaluationRefusal::ForgedMetric { .. } => "forged_metric",
            EvaluationRefusal::ForgedVerdict { .. } => "forged_verdict",
            EvaluationRefusal::BelowQualityFloor { .. } => "below_quality_floor",
        }
    }
}

/// One case's scored outcome.
#[derive(Clone, Debug, PartialEq)]
pub struct CaseOutcome {
    /// The registered case.
    pub case: u32,
    /// The admitted terminal class.
    pub class: TerminalClass,
    /// Wall-clock milliseconds the case took to evaluate.
    pub elapsed_ms: u64,
    /// The counts the measures were recomputed from.
    pub witness: WitnessCounts,
    /// Recovered over known obligations; `None` when content gold is unknown.
    pub recall: Option<f64>,
    /// Present over expected structure facts; `None` when structure gold is unknown.
    pub structure: Option<f64>,
    /// Leaked over known unwanted blocks; `None` when the unwanted set is unknown.
    pub leakage: Option<f64>,
}

/// One terminal class's count over the fixed denominator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClassTally {
    /// The counted class.
    pub class: TerminalClass,
    /// Its number of cases.
    pub count: usize,
}

/// The admitted evaluation over the fixed denominator.
#[derive(Clone, Debug, PartialEq)]
pub struct Evaluation {
    /// The fixed denominator: one per registered case.
    pub denominator: usize,
    /// The per-case outcomes, in registration order.
    pub cases: Vec<CaseOutcome>,
    /// The per-class counts, in [`TerminalClass::ALL`] order.
    pub classes: Vec<ClassTally>,
    /// Aggregate recovered over known obligations; `None` if no case declares gold.
    pub recall: Option<f64>,
    /// Aggregate present over expected facts; `None` if no case declares gold.
    pub structure: Option<f64>,
    /// Aggregate leaked over known unwanted blocks; `None` if none is known.
    pub leakage: Option<f64>,
    /// Observed-source fraction of the fixed denominator.
    pub availability: f64,
}

impl Evaluation {
    /// The outcome for `case`, if it was registered.
    pub fn case(&self, case: u32) -> Option<&CaseOutcome> {
        self.cases.iter().find(|outcome| outcome.case == case)
    }

    /// The count recorded for one terminal class.
    pub fn tally(&self, class: TerminalClass) -> usize {
        self.classes
            .iter()
            .find(|tally| tally.class == class)
            .map(|tally| tally.count)
            .unwrap_or(0)
    }
}

/// Score one submission against the fixed schedule.
///
/// Check order: empty schedule; duplicate registration; unknown, duplicate and
/// omitted submission cases; then per registered case in schedule order the
/// deadline, the declared measures against the recomputed ones and the
/// class/witness consistency; then the declared floors in the order recall,
/// structure, leakage, availability. The first violated check names the refusal.
///
/// Temporal cost is O(n log n + m log m) in the registered cases `n` and the
/// submitted verdicts `m`: one `BTreeSet` build and one `BTreeMap` insert per
/// verdict, one O(1) check per case and one aggregation pass; a submission
/// population that is not the registered one is refused before scoring. Spatial
/// cost is O(n + m) for the lookup structures and the scored outcomes.
pub fn evaluate(
    schedule: &Schedule,
    submission: &Submission,
    policy: &EvaluationPolicy,
) -> Result<Evaluation, EvaluationRefusal> {
    if schedule.cases.is_empty() {
        return Err(EvaluationRefusal::EmptySchedule);
    }
    let mut registered: BTreeSet<u32> = BTreeSet::new();
    for case in &schedule.cases {
        if !registered.insert(*case) {
            return Err(EvaluationRefusal::DuplicateCase { case: *case });
        }
    }

    let mut verdicts: BTreeMap<u32, &CaseVerdict> = BTreeMap::new();
    for verdict in &submission.verdicts {
        if !registered.contains(&verdict.case) {
            return Err(EvaluationRefusal::UnknownCase { case: verdict.case });
        }
        if verdicts.insert(verdict.case, verdict).is_some() {
            return Err(EvaluationRefusal::DuplicateCase { case: verdict.case });
        }
    }

    let mut cases = Vec::with_capacity(schedule.cases.len());
    let mut tally: BTreeMap<TerminalClass, usize> = BTreeMap::new();
    for case in &schedule.cases {
        let Some(verdict) = verdicts.get(case) else {
            return Err(EvaluationRefusal::OmittedCase { case: *case });
        };
        check_case(verdict, policy)?;
        *tally.entry(verdict.class).or_insert(0) += 1;
        cases.push(scored(verdict));
    }

    let (recall, structure, leakage, availability) = aggregates(&cases);
    check_minimum("content_recall", policy.min_recall, recall)?;
    check_minimum("structure", policy.min_structure, structure)?;
    check_maximum("unwanted_leakage", policy.max_leakage, leakage)?;
    check_minimum("availability", policy.min_availability, Some(availability))?;

    Ok(Evaluation {
        denominator: schedule.cases.len(),
        classes: TerminalClass::ALL
            .iter()
            .map(|class| ClassTally {
                class: *class,
                count: tally.get(class).copied().unwrap_or(0),
            })
            .collect(),
        cases,
        recall,
        structure,
        leakage,
        availability,
    })
}

/// One verdict's deadline, declared measures and class/witness consistency.
fn check_case(verdict: &CaseVerdict, policy: &EvaluationPolicy) -> Result<(), EvaluationRefusal> {
    if verdict.elapsed_ms > policy.deadline_ms {
        return Err(EvaluationRefusal::TimedOut {
            case: verdict.case,
            limit_ms: policy.deadline_ms,
            elapsed_ms: verdict.elapsed_ms,
        });
    }

    let derived = DeclaredQuality::from_witness(&verdict.witness);
    for (measure, claimed, computed) in [
        ("recall", verdict.declared.recall, derived.recall),
        ("structure", verdict.declared.structure, derived.structure),
        ("leakage", verdict.declared.leakage, derived.leakage),
    ] {
        if claimed != computed {
            return Err(EvaluationRefusal::ForgedMetric {
                case: verdict.case,
                measure,
                claimed: MetricValue::Ratio(claimed),
                computed: MetricValue::Ratio(computed),
            });
        }
    }
    if verdict.declared.available != derived.available {
        return Err(EvaluationRefusal::ForgedMetric {
            case: verdict.case,
            measure: "availability",
            claimed: MetricValue::Flag(verdict.declared.available),
            computed: MetricValue::Flag(derived.available),
        });
    }

    check_consistency(verdict)
}

/// The class must be a statement the witness counts can support.
fn check_consistency(verdict: &CaseVerdict) -> Result<(), EvaluationRefusal> {
    let witness = &verdict.witness;
    let refused = |reason: &'static str| {
        Err(EvaluationRefusal::ForgedVerdict {
            case: verdict.case,
            reason,
        })
    };

    if witness.obligations > 0 && witness.recovered > witness.obligations {
        return refused("recovered count exceeds known obligations");
    }
    if witness.structure_expected > 0 && witness.structure_present > witness.structure_expected {
        return refused("structure count exceeds expected facts");
    }
    if witness.unwanted_known > 0 && witness.unwanted_leaked > witness.unwanted_known {
        return refused("leaked count exceeds the known unwanted set");
    }
    if verdict.class == TerminalClass::Unavailable && witness.available {
        return refused("unavailable case declares an observed source");
    }
    if verdict.class.recovers() && !witness.available {
        return refused("recovered content without an observed source");
    }
    match verdict.class {
        TerminalClass::Accepted => {
            if witness.obligations == 0 {
                return refused("acceptance without a known obligation set");
            }
            if witness.recovered != witness.obligations {
                return refused("acceptance misses a known obligation");
            }
        }
        TerminalClass::Partial => {
            if witness.obligations == 0 {
                return refused("partial content without a known obligation set");
            }
            if witness.recovered == 0 || witness.recovered >= witness.obligations {
                return refused("partial class without partial content");
            }
        }
        TerminalClass::Refused | TerminalClass::Unavailable | TerminalClass::Exhausted => {
            if witness.recovered > 0 {
                return refused("non-success class retains recovered content");
            }
        }
    }
    Ok(())
}

/// The scored outcome of one admitted verdict.
fn scored(verdict: &CaseVerdict) -> CaseOutcome {
    CaseOutcome {
        case: verdict.case,
        class: verdict.class,
        elapsed_ms: verdict.elapsed_ms,
        witness: verdict.witness,
        recall: ratio(verdict.witness.recovered, verdict.witness.obligations),
        structure: ratio(
            verdict.witness.structure_present,
            verdict.witness.structure_expected,
        ),
        leakage: ratio(
            verdict.witness.unwanted_leaked,
            verdict.witness.unwanted_known,
        ),
    }
}

/// The fixed-denominator aggregates: count sums over the scored cases, with the
/// observed-source fraction over every registered case.
fn aggregates(cases: &[CaseOutcome]) -> (Option<f64>, Option<f64>, Option<f64>, f64) {
    let mut recovered = 0u32;
    let mut obligations = 0u32;
    let mut present = 0u32;
    let mut expected = 0u32;
    let mut leaked = 0u32;
    let mut unwanted = 0u32;
    let mut observed = 0usize;
    for outcome in cases {
        recovered += outcome.witness.recovered;
        obligations += outcome.witness.obligations;
        present += outcome.witness.structure_present;
        expected += outcome.witness.structure_expected;
        leaked += outcome.witness.unwanted_leaked;
        unwanted += outcome.witness.unwanted_known;
        if outcome.witness.available {
            observed += 1;
        }
    }
    (
        ratio(recovered, obligations),
        ratio(present, expected),
        ratio(leaked, unwanted),
        observed as f64 / cases.len() as f64,
    )
}

/// `numerator/denominator`, or `None` when the population is unknown (zero).
fn ratio(numerator: u32, denominator: u32) -> Option<f64> {
    if denominator == 0 {
        None
    } else {
        Some(f64::from(numerator) / f64::from(denominator))
    }
}

/// Refuse when a minimum floor is declared and the aggregate misses it; an
/// unmeasurable aggregate also misses, so unknown gold is never credit.
fn check_minimum(
    measure: &'static str,
    floor: Option<f64>,
    observed: Option<f64>,
) -> Result<(), EvaluationRefusal> {
    let Some(floor) = floor else {
        return Ok(());
    };
    match observed {
        Some(value) if value >= floor => Ok(()),
        _ => Err(EvaluationRefusal::BelowQualityFloor {
            measure,
            floor,
            observed,
        }),
    }
}

/// Refuse when a maximum floor is declared and the aggregate exceeds it; an
/// unmeasurable aggregate also exceeds, because it cannot certify the bound.
fn check_maximum(
    measure: &'static str,
    floor: Option<f64>,
    observed: Option<f64>,
) -> Result<(), EvaluationRefusal> {
    let Some(floor) = floor else {
        return Ok(());
    };
    match observed {
        Some(value) if value <= floor => Ok(()),
        _ => Err(EvaluationRefusal::BelowQualityFloor {
            measure,
            floor,
            observed,
        }),
    }
}
