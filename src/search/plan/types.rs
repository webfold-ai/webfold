//! Shared types for the search-query planner: the request, the plan, the plan's parts, and the
//! errors the planning stages return.
//!
//! What it is: the serialisable vocabulary of one planning round. A [`PlanRequest`] carries the
//! question and the limits a caller imposes; a [`QueryPlan`] is the answer — the [`Concept`]s the
//! planner extracted, the [`Filters`] it was handed, the ladder of [`PlannedSearch`]es it would
//! run, and the [`TraceStep`]s that explain how it got there.
//!
//! What it guarantees: every type here round-trips through `serde_json` without loss; a plan
//! holds at most [`HARD_MAX_SEARCHES`] searches, and [`QueryPlan::validate`] refuses a plan that
//! exceeds the cap, repeats a concept id, points a search at a concept it does not define, gives
//! a concept a weight outside `0.0..=1.0`, or hangs more than [`MAX_ALTERNATIVES`] alternatives
//! off one concept; every filter names the [`FilterSource`] it came from; and every plan records
//! the [`POLICY_VERSION`] that produced it.
//!
//! What it deliberately does not do: it does not classify a question, extract a concept, compile
//! a query, run a request or rank a result — those belong to the sibling modules of this
//! directory. It never invents a constraint: a filter exists only because a flag, an explicit
//! field syntax or the question itself put it there, and the filter says which. It performs no
//! I/O and holds no network state.
//!
//! The JSON form uses snake_case names (`"natural_language"`, `"strict"`,
//! `"grounded_in_question"`), so a plan written by one version is read by the next.

use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Version of the planning policy: the rules, alias dictionary and stoplists a plan was built
/// with. Bump it whenever any of those change, so two plans can be compared honestly.
pub const POLICY_VERSION: &str = "plan-1";

/// The hard ceiling on the searches one plan may contain. A request budget is clamped to this,
/// and [`QueryPlan::validate`] rejects a plan that carries more.
pub const HARD_MAX_SEARCHES: usize = 8;

/// The request budget used when a caller states none: four backend requests, one per rung of the
/// relaxation ladder. The ladder itself is capped by [`HARD_MAX_SEARCHES`].
pub const DEFAULT_BUDGET: u8 = 4;

/// The largest number of alternatives one [`Concept`] may carry. Alternatives are lexical
/// expansions of a surface form (an abbreviation and its long form), never separate concepts.
pub const MAX_ALTERNATIVES: usize = 4;

/// The default number of results one planned search asks for.
pub const DEFAULT_MAX_RESULTS: u16 = 10;

/// What the question is. The classifier is total: every input has a kind, and only
/// [`QueryKind::Empty`] is an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryKind {
    /// Blank after trimming. The only kind that is an error; no request is made.
    Empty,
    /// Every token is a paper identifier (`2301.12345`, `cs/0301001`).
    PaperId,
    /// The question carries explicit field syntax (`ti:`, `au:`, `cat:`) or an uppercase boolean.
    /// It passes through untouched.
    ExplicitSyntax,
    /// A statute, a case or a section reference.
    Legal,
    /// Code: a stack trace, a flag, a qualified path, a file name.
    Code,
    /// A question in prose: it asks something, or it is long enough to be one.
    NaturalLanguage,
    /// The fallback. A short term list, planned as it stands.
    Keywords,
}

/// What the classifier decided, and on which rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Classified {
    /// The kind the input was given.
    pub kind: QueryKind,
    /// The ids of the rules that fired, in the order they fired. The first rule that matched
    /// decides the kind; the rest are recorded for the trace.
    pub rules: Vec<Cow<'static, str>>,
    /// True when the input was longer than the planner accepts and was cut for planning.
    pub truncated: bool,
}

/// The language of the question. `Und` is "undetermined": the plan then behaves like English but
/// strips no stopwords.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lang {
    En,
    Es,
    Fr,
    De,
    Pt,
    It,
    Tr,
    Id,
    Ru,
    Ja,
    Zh,
    Ko,
    Ar,
    Hi,
    El,
    He,
    Th,
    /// Undetermined.
    Und,
}

/// Where a concept came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// An acronym (`GRPO`, `LoRA`, `RLHF`).
    Acronym,
    /// A quoted string.
    Quoted,
    /// A hyphenated technical term.
    Hyphenated,
    /// A name and a version (`GPT-4`, `Llama 3.1`).
    NameVersion,
    /// A known method name from the alias dictionary.
    KnownMethod,
    /// Extracted by the RAKE extractor.
    Rake,
    /// Extracted by the linguistic chunker.
    Chunk,
    /// A single non-stopword word.
    Stopword,
    /// Proposed by the LLM planner.
    Llm,
}

/// One term the plan searches for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Concept {
    /// The plan-local identifier. A [`PlannedSearch`] refers to concepts by this id.
    pub id: u8,
    /// The term as it appears in the question.
    pub surface: String,
    /// Lexical expansions of `surface` (an abbreviation and its long form). Never contains
    /// `surface` itself, and never more than [`MAX_ALTERNATIVES`] of them.
    pub alternatives: Vec<String>,
    /// True when the concept survives every rung of the ladder but the last.
    pub required: bool,
    /// Relative importance, in `0.0..=1.0`.
    pub weight: f32,
    /// True when the span was protected from splitting (an acronym, a quoted phrase, a
    /// hyphenated term, a name and version, a known method).
    pub protected: bool,
    /// How the concept was found.
    pub origin: Origin,
}

/// Where a filter value came from. A filter without a source is an invented constraint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterSource {
    /// A command-line flag (`--from`, `--to`, `--cat`, `--author`).
    Flag,
    /// Explicit field syntax in the question (`au:`, `cat:`, a `submittedDate` range).
    ExplicitSyntax,
    /// A value the question itself states.
    GroundedInQuestion,
}

/// The constraints a search runs under. Every value carries the source it came from; a
/// deterministic planner never derives an author, a date or a category from prose.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Filters {
    /// Author names, with their source.
    pub authors: Vec<(String, FilterSource)>,
    /// Category names, with their source.
    pub categories: Vec<(String, FilterSource)>,
    /// Inclusive lower date bound (`YYYY-MM-DD`), with its source.
    pub date_from: Option<(String, FilterSource)>,
    /// Inclusive upper date bound (`YYYY-MM-DD`), with its source.
    pub date_to: Option<(String, FilterSource)>,
    /// Terms a result must not carry (`-term`), with their source.
    pub excluded: Vec<(String, FilterSource)>,
}

impl Filters {
    /// True when no filter is set at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.authors.is_empty()
            && self.categories.is_empty()
            && self.date_from.is_none()
            && self.date_to.is_none()
            && self.excluded.is_empty()
    }
}

/// How far the ladder has relaxed the query. The rungs run from [`Relax::Strict`] (everything
/// must match) to [`Relax::AnyOf`] (any term may match).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Relax {
    /// Every concept must match.
    Strict,
    /// Optional concepts are dropped, lowest weight first.
    DropLowestOptional,
    /// Only the required concepts remain.
    RequiredOnly,
    /// Only the strongest protected concept remains.
    AnchorOnly,
    /// Every term is OR-ed.
    AnyOf,
}

/// One search the plan would run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlannedSearch {
    /// The plan-local identifier of this rung.
    pub id: u8,
    /// The concepts this rung searches for, as [`Concept`] ids.
    pub concepts: Vec<u8>,
    /// How much the query was relaxed to reach this rung.
    pub relax: Relax,
    /// How many results this rung asks for.
    pub max_results: u16,
}

/// Which planner produced a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlannerId {
    /// One concept per non-stopword word.
    Stopword,
    /// RAKE phrase extraction.
    Rake,
    /// The rule-based noun-phrase chunker.
    Linguistic,
    /// The LLM planner.
    Llm,
    /// No planning: the question is sent as it stands.
    Verbatim,
}

/// One decision the planner made, recorded so a plan can be explained after the fact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TraceStep {
    /// The input was classified.
    Classified(Classified),
    /// The language was detected, and the signal that decided it.
    Lang {
        /// The detected language.
        lang: Lang,
        /// Where the decision came from: a hint, a script, a stopword margin.
        source: String,
    },
    /// A span was protected from splitting.
    Protected {
        /// The protected text.
        span: String,
        /// Why it was protected: `acronym`, `quoted`, `hyphenated`, `name_version`,
        /// `known_method`.
        why: Cow<'static, str>,
    },
    /// A term was dropped.
    Dropped {
        /// The term that was dropped.
        concept: String,
        /// Why it was dropped.
        why: String,
    },
    /// A constraint the LLM proposed was refused because the question does not ground it.
    Refused {
        /// The field the LLM wanted to set (`author`, `category`, `date_from`, `date_to`).
        field: String,
        /// The value the LLM wanted to set.
        value: String,
        /// Why it was refused.
        why: String,
    },
    /// The raw text of an LLM reply.
    LlmRaw(String),
    /// An LLM reply after repair.
    Repaired(String),
    /// A planned search was compiled for a backend.
    Compiled {
        /// The planned search that was compiled.
        search: u8,
        /// The backend it was compiled for.
        backend: String,
        /// The query text the backend will receive.
        text: String,
    },
    /// A compiled search was executed.
    Executed {
        /// The planned search that was executed.
        search: u8,
        /// How long the request took, milliseconds.
        ms: u64,
        /// How many candidates came back.
        n: usize,
        /// The failure message, when the request failed.
        error: Option<String>,
    },
}

/// A plan: the question, what was extracted from it, what will be searched for, and why.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryPlan {
    /// The question as it was asked.
    pub question: String,
    /// What the question was classified as.
    pub kind: QueryKind,
    /// The language of the question.
    pub lang: Lang,
    /// The concepts the planner extracted.
    pub concepts: Vec<Concept>,
    /// The constraints the search runs under.
    pub filters: Filters,
    /// The ladder of searches, at most [`HARD_MAX_SEARCHES`] of them.
    pub searches: Vec<PlannedSearch>,
    /// The [`POLICY_VERSION`] that produced this plan.
    pub policy_version: String,
    /// Which planner produced it.
    pub planner: PlannerId,
    /// The decisions, in order.
    pub trace: Vec<TraceStep>,
}

impl QueryPlan {
    /// Checks the plan against the contract.
    ///
    /// A plan is refused when it carries more searches than [`HARD_MAX_SEARCHES`], when two
    /// concepts share an id, when a search names a concept the plan does not define, when a
    /// concept's weight falls outside `0.0..=1.0`, or when a concept carries more than
    /// [`MAX_ALTERNATIVES`] alternatives.
    ///
    /// # Errors
    ///
    /// [`PlanError::TooManySearches`], [`PlanError::DuplicateConcept`],
    /// [`PlanError::UnknownConcept`], [`PlanError::BadWeight`] or
    /// [`PlanError::TooManyAlternatives`], naming the first fault found.
    pub fn validate(&self) -> Result<(), PlanError> {
        if self.searches.len() > HARD_MAX_SEARCHES {
            return Err(PlanError::TooManySearches {
                count: self.searches.len(),
                max: HARD_MAX_SEARCHES,
            });
        }
        let mut ids: Vec<u8> = Vec::with_capacity(self.concepts.len());
        for concept in &self.concepts {
            if ids.contains(&concept.id) {
                return Err(PlanError::DuplicateConcept { id: concept.id });
            }
            ids.push(concept.id);
            if !(0.0..=1.0).contains(&concept.weight) {
                return Err(PlanError::BadWeight {
                    id: concept.id,
                    weight: concept.weight,
                });
            }
            if concept.alternatives.len() > MAX_ALTERNATIVES {
                return Err(PlanError::TooManyAlternatives {
                    id: concept.id,
                    count: concept.alternatives.len(),
                });
            }
        }
        for search in &self.searches {
            for concept in &search.concepts {
                if !ids.contains(concept) {
                    return Err(PlanError::UnknownConcept {
                        search: search.id,
                        concept: *concept,
                    });
                }
            }
        }
        Ok(())
    }
}

/// What a caller asks the planner for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanRequest {
    /// The question, as asked.
    pub question: String,
    /// How many backend requests the plan may spend. Clamped to [`HARD_MAX_SEARCHES`].
    pub budget: u8,
    /// The caller's language hint, when it has one. A hint beats detection.
    pub lang_hint: Option<Lang>,
    /// The constraints the caller imposed (flags, explicit syntax).
    pub filters: Filters,
    /// How many results a search should ask for.
    pub max_results: u16,
}

impl PlanRequest {
    /// A request for `question` with the documented defaults: the default budget, no language
    /// hint, no filters, and the default page size.
    #[must_use]
    pub fn new(question: impl Into<String>) -> Self {
        Self {
            question: question.into(),
            budget: DEFAULT_BUDGET,
            lang_hint: None,
            filters: Filters::default(),
            max_results: DEFAULT_MAX_RESULTS,
        }
    }

    /// The budget a planner may actually spend: the requested one, capped at
    /// [`HARD_MAX_SEARCHES`].
    #[must_use]
    pub fn effective_budget(&self) -> u8 {
        self.budget.min(HARD_MAX_SEARCHES as u8)
    }
}

/// One compiled query: the text and the parameters one backend will receive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompiledQuery {
    /// The backend the query is for (`arxiv`, `web`).
    pub backend: Cow<'static, str>,
    /// The planned search this came from.
    pub search: u8,
    /// The query text.
    pub text: String,
    /// The extra parameters the backend takes, as name and value.
    pub params: Vec<(String, String)>,
    /// How many results to ask for.
    pub max_results: u16,
}

/// One result a backend returned.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    /// The backend-local identifier of the result.
    pub id: String,
    /// Where the result lives.
    pub url: String,
    /// Its title.
    pub title: String,
    /// Its body text.
    pub text: String,
    /// The backend that returned it.
    pub backend: String,
    /// The planned search that found it.
    pub search: u8,
    /// Its rank in that backend's answer, zero-based.
    pub rank: usize,
}

/// Why a plan could not be produced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PlanError {
    /// The question was blank. Nothing is searched for.
    EmptyQuestion,
    /// The question held nothing that could be searched for.
    NoConcepts {
        /// The question that produced nothing.
        question: String,
    },
    /// The plan carried more searches than the cap allows.
    TooManySearches {
        /// How many searches the plan carried.
        count: usize,
        /// The cap.
        max: usize,
    },
    /// Two concepts shared an id.
    DuplicateConcept {
        /// The repeated id.
        id: u8,
    },
    /// A search named a concept the plan does not define.
    UnknownConcept {
        /// The search that named it.
        search: u8,
        /// The concept it named.
        concept: u8,
    },
    /// A concept's weight fell outside `0.0..=1.0`.
    BadWeight {
        /// The concept with the bad weight.
        id: u8,
        /// The weight it carried.
        weight: f32,
    },
    /// A concept carried more alternatives than the cap allows.
    TooManyAlternatives {
        /// The concept with too many alternatives.
        id: u8,
        /// How many it carried.
        count: usize,
    },
    /// The planner itself failed.
    PlannerFailed {
        /// Which planner failed.
        planner: String,
        /// Why it failed.
        reason: String,
    },
    /// The LLM's reply broke the schema and no fallback was allowed.
    LlmRejected {
        /// Why the reply was refused.
        reason: String,
    },
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyQuestion => f.write_str("the question is empty"),
            Self::NoConcepts { question } => {
                write!(f, "no searchable concept in {question:?}")
            }
            Self::TooManySearches { count, max } => {
                write!(f, "{count} searches exceed the cap of {max}")
            }
            Self::DuplicateConcept { id } => write!(f, "concept id {id} appears twice"),
            Self::UnknownConcept { search, concept } => {
                write!(f, "search {search} names undefined concept {concept}")
            }
            Self::BadWeight { id, weight } => {
                write!(f, "concept {id} has weight {weight} outside 0.0..=1.0")
            }
            Self::TooManyAlternatives { id, count } => write!(
                f,
                "concept {id} carries {count} alternatives, over the cap of {MAX_ALTERNATIVES}"
            ),
            Self::PlannerFailed { planner, reason } => {
                write!(f, "the {planner} planner failed: {reason}")
            }
            Self::LlmRejected { reason } => {
                write!(f, "the llm reply was rejected: {reason}")
            }
        }
    }
}

impl std::error::Error for PlanError {}

/// Why a planned search could not be compiled for a backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompileError {
    /// A term was empty once it was sanitised.
    EmptyTerm,
    /// A term was longer than the compiler allows.
    TermTooLong {
        /// The length that was refused.
        len: usize,
        /// The cap.
        max: usize,
    },
    /// The search named a concept the plan does not define.
    MissingConcept {
        /// The concept id that was named.
        id: u8,
    },
    /// A filter value was not usable for the backend.
    InvalidFilter {
        /// The filter field (`category`, `date_from`, `date_to`).
        field: String,
        /// The value that was refused.
        value: String,
    },
    /// The compiled text was not balanced (parentheses or quotes).
    Unbalanced {
        /// The text that was refused.
        text: String,
    },
    /// The compiled text was longer than the backend accepts.
    TooLong {
        /// The length that was refused.
        len: usize,
        /// The cap.
        max: usize,
    },
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTerm => f.write_str("a term was empty"),
            Self::TermTooLong { len, max } => {
                write!(f, "a term of {len} characters is over the cap of {max}")
            }
            Self::MissingConcept { id } => write!(f, "undefined concept {id}"),
            Self::InvalidFilter { field, value } => {
                write!(f, "the {field} filter {value:?} is not usable")
            }
            Self::Unbalanced { text } => write!(f, "the compiled query {text:?} is unbalanced"),
            Self::TooLong { len, max } => {
                write!(
                    f,
                    "the compiled query of {len} characters is over the cap of {max}"
                )
            }
        }
    }
}

impl std::error::Error for CompileError {}

/// Why a planned run did not finish.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PipelineError {
    /// The planner refused the request.
    Plan(PlanError),
    /// One search could not be compiled.
    Compile {
        /// The planned search that failed to compile.
        search: u8,
        /// Why it failed.
        source: CompileError,
    },
    /// One search failed to execute.
    Executor {
        /// The planned search that failed.
        search: u8,
        /// The failure message from the backend.
        message: String,
    },
    /// The run asked for more searches than its budget allowed. A bug, not a caller error.
    BudgetExceeded {
        /// The budget the run was given.
        budget: u8,
        /// How many searches it tried to run.
        attempted: u8,
    },
}

impl fmt::Display for PipelineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Plan(source) => write!(f, "planning failed: {source}"),
            Self::Compile { search, source } => {
                write!(f, "search {search} did not compile: {source}")
            }
            Self::Executor { search, message } => {
                write!(f, "search {search} failed to run: {message}")
            }
            Self::BudgetExceeded { budget, attempted } => {
                write!(f, "{attempted} searches exceed the budget of {budget}")
            }
        }
    }
}

impl std::error::Error for PipelineError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Plan(source) => Some(source),
            Self::Compile { source, .. } => Some(source),
            Self::Executor { .. } | Self::BudgetExceeded { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn concept(id: u8, surface: &str) -> Concept {
        Concept {
            id,
            surface: surface.to_owned(),
            alternatives: Vec::new(),
            required: false,
            weight: 1.0,
            protected: false,
            origin: Origin::Rake,
        }
    }

    fn planned_search(id: u8, concepts: Vec<u8>) -> PlannedSearch {
        PlannedSearch {
            id,
            concepts,
            relax: Relax::Strict,
            max_results: DEFAULT_MAX_RESULTS,
        }
    }

    fn sample_plan() -> QueryPlan {
        QueryPlan {
            question: "does GRPO improve reward normalization?".to_owned(),
            kind: QueryKind::NaturalLanguage,
            lang: Lang::En,
            concepts: vec![concept(0, "GRPO"), concept(1, "reward normalization")],
            filters: Filters::default(),
            searches: vec![planned_search(0, vec![0, 1])],
            policy_version: POLICY_VERSION.to_owned(),
            planner: PlannerId::Rake,
            trace: vec![
                TraceStep::Classified(Classified {
                    kind: QueryKind::NaturalLanguage,
                    rules: vec![Cow::Borrowed("nl.question_mark")],
                    truncated: false,
                }),
                TraceStep::Lang {
                    lang: Lang::En,
                    source: "stopword-margin".to_owned(),
                },
                TraceStep::Protected {
                    span: "GRPO".to_owned(),
                    why: Cow::Borrowed("acronym"),
                },
                TraceStep::Dropped {
                    concept: "improve".to_owned(),
                    why: "stopword".to_owned(),
                },
                TraceStep::Compiled {
                    search: 0,
                    backend: "arxiv".to_owned(),
                    text: "all:\"GRPO\"".to_owned(),
                },
                TraceStep::Executed {
                    search: 0,
                    ms: 12,
                    n: 3,
                    error: None,
                },
            ],
        }
    }

    #[test]
    fn query_plan_round_trips_through_serde_json() {
        let plan = sample_plan();
        let json = serde_json::to_string(&plan).expect("a plan serialises");
        let back: QueryPlan = serde_json::from_str(&json).expect("a plan deserialises");
        assert_eq!(plan, back);
        assert!(json.contains("\"policy_version\":\"plan-1\""));
        assert!(json.contains("\"natural_language\""));
    }

    #[test]
    fn validate_rejects_a_plan_whose_searches_exceed_the_cap() {
        let mut plan = sample_plan();
        plan.searches = (0..=HARD_MAX_SEARCHES as u8)
            .map(|id| planned_search(id, vec![0]))
            .collect();
        assert!(plan.searches.len() > HARD_MAX_SEARCHES);
        match plan.validate() {
            Err(PlanError::TooManySearches { count, max }) => {
                assert_eq!(count, HARD_MAX_SEARCHES + 1);
                assert_eq!(max, HARD_MAX_SEARCHES);
            }
            other => panic!("expected TooManySearches, got {other:?}"),
        }
    }

    #[test]
    fn validate_accepts_a_plan_at_the_cap() {
        let mut plan = sample_plan();
        plan.searches = (0..HARD_MAX_SEARCHES as u8)
            .map(|id| planned_search(id, vec![0]))
            .collect();
        assert_eq!(plan.searches.len(), HARD_MAX_SEARCHES);
        assert!(plan.validate().is_ok());
    }

    #[test]
    fn validate_rejects_a_search_that_names_an_undefined_concept() {
        let mut plan = sample_plan();
        plan.searches = vec![planned_search(0, vec![0, 7])];
        match plan.validate() {
            Err(PlanError::UnknownConcept { search, concept }) => {
                assert_eq!(search, 0);
                assert_eq!(concept, 7);
            }
            other => panic!("expected UnknownConcept, got {other:?}"),
        }
    }

    #[test]
    fn validate_rejects_a_repeated_concept_id() {
        let mut plan = sample_plan();
        plan.concepts.push(concept(0, "GRPO again"));
        match plan.validate() {
            Err(PlanError::DuplicateConcept { id }) => assert_eq!(id, 0),
            other => panic!("expected DuplicateConcept, got {other:?}"),
        }
    }

    #[test]
    fn validate_rejects_a_weight_outside_the_unit_interval() {
        let mut plan = sample_plan();
        plan.concepts[0].weight = 1.5;
        match plan.validate() {
            Err(PlanError::BadWeight { id, weight }) => {
                assert_eq!(id, 0);
                assert_eq!(weight, 1.5);
            }
            other => panic!("expected BadWeight, got {other:?}"),
        }
        plan.concepts[0].weight = f32::NAN;
        assert!(matches!(plan.validate(), Err(PlanError::BadWeight { .. })));
    }

    #[test]
    fn validate_rejects_too_many_alternatives() {
        let mut plan = sample_plan();
        plan.concepts[0].alternatives =
            vec!["a".into(), "b".into(), "c".into(), "d".into(), "e".into()];
        match plan.validate() {
            Err(PlanError::TooManyAlternatives { id, count }) => {
                assert_eq!(id, 0);
                assert_eq!(count, MAX_ALTERNATIVES + 1);
            }
            other => panic!("expected TooManyAlternatives, got {other:?}"),
        }
    }

    #[test]
    fn a_plan_request_clamps_its_budget_to_the_hard_maximum() {
        let mut request = PlanRequest::new("what is GRPO");
        assert_eq!(request.budget, DEFAULT_BUDGET);
        assert_eq!(request.effective_budget(), DEFAULT_BUDGET);
        assert_eq!(request.max_results, DEFAULT_MAX_RESULTS);
        request.budget = 200;
        assert_eq!(request.effective_budget(), HARD_MAX_SEARCHES as u8);
    }

    #[test]
    fn filters_start_empty_and_say_so() {
        let filters = Filters::default();
        assert!(filters.is_empty());
        assert!(filters.authors.is_empty());
        assert!(filters.categories.is_empty());
        assert!(filters.date_from.is_none());
        assert!(filters.date_to.is_none());
        let flagged = Filters {
            authors: vec![("Smith".to_owned(), FilterSource::Flag)],
            ..Filters::default()
        };
        assert!(!flagged.is_empty());
    }

    #[test]
    fn a_compiled_query_and_a_candidate_round_trip() {
        let query = CompiledQuery {
            backend: Cow::Borrowed("arxiv"),
            search: 1,
            text: "all:\"GRPO\"".to_owned(),
            params: vec![("start".to_owned(), "0".to_owned())],
            max_results: 10,
        };
        let json = serde_json::to_string(&query).expect("a query serialises");
        let back: CompiledQuery = serde_json::from_str(&json).expect("a query deserialises");
        assert_eq!(query, back);
        assert_eq!(back.backend, "arxiv");

        let candidate = Candidate {
            id: "2301.12345".to_owned(),
            url: "https://arxiv.org/abs/2301.12345".to_owned(),
            title: "A paper".to_owned(),
            text: "the abstract".to_owned(),
            backend: "arxiv".to_owned(),
            search: 1,
            rank: 0,
        };
        let json = serde_json::to_string(&candidate).expect("a candidate serialises");
        let back: Candidate = serde_json::from_str(&json).expect("a candidate deserialises");
        assert_eq!(candidate, back);
    }

    #[test]
    fn the_errors_say_what_went_wrong() {
        let messages = [
            PlanError::EmptyQuestion.to_string(),
            PlanError::NoConcepts {
                question: "the".to_owned(),
            }
            .to_string(),
            PlanError::TooManySearches {
                count: 9,
                max: HARD_MAX_SEARCHES,
            }
            .to_string(),
            PlanError::DuplicateConcept { id: 3 }.to_string(),
            PlanError::UnknownConcept {
                search: 1,
                concept: 4,
            }
            .to_string(),
            PlanError::BadWeight { id: 2, weight: 2.0 }.to_string(),
            PlanError::TooManyAlternatives { id: 1, count: 5 }.to_string(),
            PlanError::PlannerFailed {
                planner: "llm".to_owned(),
                reason: "no reply".to_owned(),
            }
            .to_string(),
            PlanError::LlmRejected {
                reason: "bad json".to_owned(),
            }
            .to_string(),
            CompileError::EmptyTerm.to_string(),
            CompileError::TermTooLong { len: 100, max: 64 }.to_string(),
            CompileError::MissingConcept { id: 9 }.to_string(),
            CompileError::InvalidFilter {
                field: "category".to_owned(),
                value: "nope".to_owned(),
            }
            .to_string(),
            CompileError::Unbalanced {
                text: "all:\"x".to_owned(),
            }
            .to_string(),
            CompileError::TooLong {
                len: 2000,
                max: 1000,
            }
            .to_string(),
            PipelineError::Plan(PlanError::EmptyQuestion).to_string(),
            PipelineError::Compile {
                search: 0,
                source: CompileError::EmptyTerm,
            }
            .to_string(),
            PipelineError::Executor {
                search: 2,
                message: "timeout".to_owned(),
            }
            .to_string(),
            PipelineError::BudgetExceeded {
                budget: 4,
                attempted: 5,
            }
            .to_string(),
        ];
        for message in messages {
            assert!(!message.is_empty(), "an error message must not be empty");
        }
    }

    #[test]
    fn the_pipeline_error_carries_its_cause() {
        let error = PipelineError::Compile {
            search: 0,
            source: CompileError::EmptyTerm,
        };
        let cause = std::error::Error::source(&error).expect("a cause");
        assert_eq!(cause.to_string(), CompileError::EmptyTerm.to_string());
    }
}
