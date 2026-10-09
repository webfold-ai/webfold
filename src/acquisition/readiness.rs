//! Bounded readiness for one observed page: the registered predicate that accepts a
//! settled snapshot, and the named refusals that leave a page unresolved.
//!
//! Acceptance needs two independent conditions over a finite sequence of observations
//! of the same page: the requested target must be visible in the settled snapshot, and
//! the snapshot must have stopped changing within the observation bound. Stability
//! alone accepts nothing — a shell that settles while still missing the target is
//! refused by name (`stable_empty_shell` when nothing is retained at all), because a
//! settled digest is evidence under this policy, not a proof that a page can never
//! mutate again. The decision reads a bounded prefix of the observations and never
//! effects anything, so it is the same function a later extraction slice can check.

/// One bounded observation of a page's retained text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    /// The retained text of the observed page, exactly as it was read.
    pub text: String,
}

impl Observation {
    /// One observation of `text`.
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }
}

/// The finite readiness policy for one case: what the target is, and the bounds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadinessPolicy {
    /// Every literal must appear in the settled snapshot's text; an empty list names
    /// no target and therefore admits no snapshot.
    pub required_target: Vec<String>,
    /// Consecutive equal observations required before the snapshot counts as settled.
    /// Zero settles nothing, so such a policy refuses every request.
    pub settle_observations: usize,
    /// The most observations the decision may consume; reaching it unsettled is the
    /// expired-deadline refusal rather than a premature acceptance.
    pub max_observations: usize,
}

impl ReadinessPolicy {
    /// A policy over `required_target` that settles after `settle_observations` equal
    /// observations and reads at most `max_observations` of them.
    pub fn new(
        required_target: impl IntoIterator<Item = String>,
        settle_observations: usize,
        max_observations: usize,
    ) -> Self {
        Self {
            required_target: required_target.into_iter().collect(),
            settle_observations,
            max_observations,
        }
    }
}

/// The named reason one readiness request did not accept a snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadinessRefusal {
    /// The observations kept changing, and the caller stopped before the bound.
    ShellUnstable,
    /// The shell settled with no retained text at all, so no target can be in it.
    StableEmptyShell,
    /// The shell settled with retained text that does not name the target.
    TargetAbsent,
    /// The observation bound was consumed without a settled snapshot.
    ObservationBudgetExhausted,
}

impl ReadinessRefusal {
    /// The recorded name of one refusal.
    pub fn name(self) -> &'static str {
        match self {
            ReadinessRefusal::ShellUnstable => "shell_unstable",
            ReadinessRefusal::StableEmptyShell => "stable_empty_shell",
            ReadinessRefusal::TargetAbsent => "target_absent",
            ReadinessRefusal::ObservationBudgetExhausted => "observation_budget_exhausted",
        }
    }
}

/// The named target check: every required literal must appear in the settled text.
///
/// This is the only place readiness consults the requested content. Disabling it
/// accepts a shell whose target is absent, which is the negative control for the
/// whole predicate. A policy naming no literal fails closed: `all` over an empty
/// list would otherwise admit every snapshot without a target ever being checked.
pub fn target_visible(text: &str, policy: &ReadinessPolicy) -> bool {
    !policy.required_target.is_empty()
        && policy
            .required_target
            .iter()
            .all(|literal| text.contains(literal.as_str()))
}

/// The plan readiness follows for one request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadinessPlan {
    /// Accept the settled snapshot, which is the retained text under the target check.
    Accept { text: String },
    /// Accept nothing, and record the refusal.
    Refuse { refusal: ReadinessRefusal },
}

/// The recorded result of one readiness request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadinessOutcome {
    Accepted {
        /// The accepted snapshot: the settled text that passed the target check.
        text: String,
        /// How many observations the decision consumed.
        observations_used: usize,
    },
    Refused {
        refusal: ReadinessRefusal,
        /// How many observations the decision consumed.
        observations_used: usize,
    },
}

impl ReadinessOutcome {
    /// The recorded name of one accepted or refused request.
    ///
    /// O(1) in the two variants: a match and one `format!`, with no scan.
    pub fn name(&self) -> String {
        match self {
            ReadinessOutcome::Accepted { .. } => "accepted_target_visible".to_string(),
            ReadinessOutcome::Refused { refusal, .. } => format!("refused_{}", refusal.name()),
        }
    }

    /// The refusal recorded for this request, if it was refused.
    pub fn refusal(&self) -> Option<ReadinessRefusal> {
        match self {
            ReadinessOutcome::Accepted { .. } => None,
            ReadinessOutcome::Refused { refusal, .. } => Some(*refusal),
        }
    }

    /// The accepted snapshot, if the request was accepted.
    pub fn accepted_text(&self) -> Option<&str> {
        match self {
            ReadinessOutcome::Accepted { text, .. } => Some(text.as_str()),
            ReadinessOutcome::Refused { .. } => None,
        }
    }

    /// The observations the decision consumed.
    pub fn observations_used(&self) -> usize {
        match self {
            ReadinessOutcome::Accepted {
                observations_used, ..
            }
            | ReadinessOutcome::Refused {
                observations_used, ..
            } => *observations_used,
        }
    }

    /// The recorded outcome of one plan over `observations_used` observations.
    pub fn from_plan(plan: ReadinessPlan, observations_used: usize) -> Self {
        match plan {
            ReadinessPlan::Accept { text } => ReadinessOutcome::Accepted {
                text,
                observations_used,
            },
            ReadinessPlan::Refuse { refusal } => ReadinessOutcome::Refused {
                refusal,
                observations_used,
            },
        }
    }
}

/// The settled text and the number of observations that reached it, if any.
fn settled_text<'a>(
    observations: &'a [Observation],
    policy: &ReadinessPolicy,
) -> (Option<&'a str>, usize) {
    let mut used = 0;
    let mut run = 0usize;
    while used < observations.len() && used < policy.max_observations {
        run = if used > 0 && observations[used].text == observations[used - 1].text {
            run + 1
        } else {
            1
        };
        used += 1;
        if run >= policy.settle_observations && policy.settle_observations > 0 {
            return (Some(observations[used - 1].text.as_str()), used);
        }
    }
    (None, used)
}

/// The plan and the observations it consumed, from one pass over the prefix.
fn decide(observations: &[Observation], policy: &ReadinessPolicy) -> (ReadinessPlan, usize) {
    let (settled, used) = settled_text(observations, policy);
    let Some(text) = settled else {
        let refusal = if used >= policy.max_observations {
            ReadinessRefusal::ObservationBudgetExhausted
        } else {
            ReadinessRefusal::ShellUnstable
        };
        return (ReadinessPlan::Refuse { refusal }, used);
    };
    let plan = if target_visible(text, policy) {
        ReadinessPlan::Accept {
            text: text.to_string(),
        }
    } else if text.trim().is_empty() {
        ReadinessPlan::Refuse {
            refusal: ReadinessRefusal::StableEmptyShell,
        }
    } else {
        ReadinessPlan::Refuse {
            refusal: ReadinessRefusal::TargetAbsent,
        }
    };
    (plan, used)
}

/// Select the readiness plan for the observations of one page under its policy.
///
/// Temporal cost is O(n · m · L) in the prefix length `n` it reads (bounded by
/// `max_observations`), the required literals `m`, and the longest compared text `L`:
/// one pass over the prefix, `n` string comparisons and `m` substring searches, each
/// closing at the first mismatch or match. Spatial cost is O(1) beyond the borrowed
/// observations: the plan holds either one bounded copy of the settled text or a
/// refusal name.
pub fn select_readiness(observations: &[Observation], policy: &ReadinessPolicy) -> ReadinessPlan {
    decide(observations, policy).0
}

/// The recorded readiness outcome for the observations of one page under its policy.
pub fn check_readiness(observations: &[Observation], policy: &ReadinessPolicy) -> ReadinessOutcome {
    let (plan, used) = decide(observations, policy);
    ReadinessOutcome::from_plan(plan, used)
}
