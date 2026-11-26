//! The deterministic planner: a natural-language question into a bounded
//! ladder of queries, without a model.
//!
//! What it is: the rule-based planner. It classifies the question, detects
//! its language, extracts concepts, orders them, and emits a ladder of
//! searches that relaxes one step at a time.
//!
//! What it guarantees:
//!
//! * The same question always produces the same plan, trace included.
//! * The ladder is bounded: never more searches than the request's budget,
//!   and never more than [`HARD_MAX_SEARCHES`].
//! * The relaxation is ordered. The strictest rung comes first, optional
//!   concepts are relaxed before the anchor is dropped, and the anchor alone
//!   is the last rung before everything is OR-ed.
//! * **No filter is invented.** The plan carries the filters the request
//!   carried, and nothing else.
//! * Every decision is recorded in the trace, so a plan can be explained
//!   after the fact.
//!
//! What it deliberately does not do: it does not reach the network, and it
//! does not decide which backend the query goes to — that is the compiler's
//! job, and the compiler is the same for this planner and for the LLM one.

use super::alias::AliasDict;
use super::classify::classify;
use super::lang::detect;
use super::protect::protected_spans;
use super::types::{
    Concept, Filters, Lang as PlanLang, Origin, PlanError, PlanRequest, PlannedSearch, PlannerId,
    QueryKind, QueryPlan, Relax, TraceStep, HARD_MAX_SEARCHES, POLICY_VERSION,
};
use super::Planner;
use super::{chunk, rake};

/// Which extractor supplies the concepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Extractor {
    /// One concept per non-stopword word. The baseline.
    #[default]
    Stopword,
    /// RAKE phrase extraction.
    Rake,
    /// The rule-based noun-phrase chunker.
    Linguistic,
}

impl Extractor {
    /// The planner this extractor belongs to.
    pub fn planner(self) -> PlannerId {
        match self {
            Extractor::Stopword => PlannerId::Stopword,
            Extractor::Rake => PlannerId::Rake,
            Extractor::Linguistic => PlannerId::Linguistic,
        }
    }
}

/// The rule-based planner.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeterministicPlanner {
    extractor: Extractor,
}

impl DeterministicPlanner {
    /// A planner that uses `extractor`.
    pub fn new(extractor: Extractor) -> Self {
        Self { extractor }
    }

    /// The planner that uses RAKE.
    pub fn rake() -> Self {
        Self::new(Extractor::Rake)
    }

    /// The planner that uses the chunker.
    pub fn linguistic() -> Self {
        Self::new(Extractor::Linguistic)
    }

    /// The stopword baseline.
    pub fn stopword() -> Self {
        Self::new(Extractor::Stopword)
    }

    /// The concepts of `question`, by this planner's extractor.
    fn concepts(
        &self,
        question: &str,
        lang: PlanLang,
        spans: &[super::protect::ProtectedSpan],
    ) -> Vec<Concept> {
        match self.extractor {
            Extractor::Rake => rake::concepts(question, lang, spans),
            Extractor::Linguistic => chunk::concepts(question, lang, spans),
            // The baseline: one concept per non-stopword word, plus the
            // protected spans, which are never dropped.
            Extractor::Stopword => {
                let mut out = stopword_concepts(lang, spans);
                if lang == PlanLang::En {
                    for token in rake::tokenize(question, spans) {
                        if token.is_stop || token.text.len() < 3 {
                            continue;
                        }
                        let surface = question[token.start..token.end].to_owned();
                        if out.iter().any(|c| c.surface.eq_ignore_ascii_case(&surface)) {
                            continue;
                        }
                        let id = out.len() as u8;
                        out.push(Concept {
                            id,
                            surface,
                            alternatives: Vec::new(),
                            required: false,
                            weight: 0.0,
                            protected: false,
                            origin: Origin::Stopword,
                        });
                    }
                }
                out
            }
        }
    }
}

/// The protected spans as concepts, and nothing else.
fn stopword_concepts(lang: PlanLang, spans: &[super::protect::ProtectedSpan]) -> Vec<Concept> {
    let _ = lang;
    let dict = AliasDict::v1();
    let mut out: Vec<Concept> = Vec::new();
    for span in spans {
        let alternatives: Vec<String> = dict
            .alternatives(&span.surface)
            .into_iter()
            .filter(|a| !a.eq_ignore_ascii_case(&span.surface))
            .take(4)
            .collect();
        out.push(Concept {
            id: out.len() as u8,
            surface: span.surface.clone(),
            alternatives,
            required: true,
            weight: 1.0,
            protected: true,
            origin: span.origin(),
        });
    }
    out
}

/// The concepts of a question, ordered: required first, then by weight.
fn order(concepts: Vec<Concept>) -> Vec<Concept> {
    let mut ordered = concepts;
    ordered.sort_by(|a, b| {
        b.required
            .cmp(&a.required)
            .then_with(|| b.weight.total_cmp(&a.weight))
            .then_with(|| a.id.cmp(&b.id))
    });
    for (index, concept) in ordered.iter_mut().enumerate() {
        concept.id = index as u8;
    }
    ordered
}

impl Planner for DeterministicPlanner {
    fn id(&self) -> PlannerId {
        self.extractor.planner()
    }

    fn plan(&self, req: &PlanRequest) -> Result<QueryPlan, PlanError> {
        let question = req.question.trim().to_owned();
        if question.is_empty() {
            return Err(PlanError::EmptyQuestion);
        }
        let classified = classify(&question);
        if classified.kind == QueryKind::Empty {
            return Err(PlanError::EmptyQuestion);
        }
        let (lang, lang_source) = detect(&question, req.lang_hint);
        let mut trace: Vec<TraceStep> = Vec::new();
        trace.push(TraceStep::Classified(classified.clone()));
        trace.push(TraceStep::Lang {
            lang: PlanLang::from(lang),
            source: lang_source.to_owned(),
        });

        // A question that already carries explicit syntax is not planned: it
        // passes through, because rewriting it would change what the user asked.
        if classified.kind == QueryKind::ExplicitSyntax {
            let searches = vec![PlannedSearch {
                id: 0,
                concepts: Vec::new(),
                relax: Relax::Strict,
                max_results: req.max_results,
            }];
            trace.push(TraceStep::Compiled {
                search: 0,
                backend: "arxiv".to_owned(),
                text: question.clone(),
            });
            return Ok(QueryPlan {
                question,
                kind: classified.kind,
                lang: PlanLang::from(lang),
                concepts: Vec::new(),
                filters: req.filters.clone(),
                searches,
                policy_version: POLICY_VERSION.to_owned(),
                planner: self.id(),
                trace,
            });
        }

        // The operators a person typed are parsed, not guessed: `-term` is an exclusion and
        // `+term` is required. They are carried as filters, so the compiler can express them
        // in the backend's own syntax.
        let mut filters = req.filters.clone();
        for clause in super::parse::parse(&question, super::parse::Occur::Should).clauses {
            if clause.occur == super::parse::Occur::MustNot {
                for term in &clause.terms {
                    if !filters.excluded.iter().any(|(t, _)| t == term) {
                        filters.excluded.push((
                            term.clone(),
                            crate::search::plan::types::FilterSource::ExplicitSyntax,
                        ));
                    }
                }
            }
        }

        let spans = protected_spans(&question);
        let mut concepts = self.concepts(&question, PlanLang::from(lang), &spans);
        if concepts.is_empty() {
            // The extractors read English. A question in another language still
            // has to be searched, so it is searched as it was written.
            trace.push(TraceStep::Dropped {
                concept: question.clone(),
                why: "the extractors found nothing in this language, so the question is searched as written"
                    .to_owned(),
            });
            concepts.push(Concept {
                id: 0,
                surface: question.clone(),
                alternatives: Vec::new(),
                required: true,
                weight: 1.0,
                protected: true,
                origin: Origin::Stopword,
            });
        }
        concepts = order(concepts);
        for concept in &concepts {
            trace.push(TraceStep::Protected {
                span: concept.surface.clone(),
                why: match concept.origin {
                    Origin::Acronym => std::borrow::Cow::Borrowed("acronym"),
                    Origin::Quoted => std::borrow::Cow::Borrowed("quoted"),
                    Origin::Hyphenated => std::borrow::Cow::Borrowed("hyphenated"),
                    Origin::NameVersion => std::borrow::Cow::Borrowed("name_version"),
                    Origin::KnownMethod => std::borrow::Cow::Borrowed("known_method"),
                    _ => std::borrow::Cow::Borrowed("extracted"),
                },
            });
        }

        let budget = req.budget.min(HARD_MAX_SEARCHES as u8) as usize;
        let searches = ladder(&concepts, budget, req.max_results);
        for search in &searches {
            trace.push(TraceStep::Compiled {
                search: search.id,
                backend: "arxiv".to_owned(),
                text: format!("{} concept(s) at {:?}", search.concepts.len(), search.relax),
            });
        }

        let plan = QueryPlan {
            question,
            kind: classified.kind,
            lang: PlanLang::from(lang),
            concepts,
            filters,
            searches,
            policy_version: POLICY_VERSION.to_owned(),
            planner: self.id(),
            trace,
        };
        plan.validate()?;
        Ok(plan)
    }
}

/// The ladder of searches: the strictest first, relaxing one step at a time.
///
/// The order is the relaxation order. The first rung is the tightest query that
/// still uses everything the question gave. Each rung after it drops one more
/// optional concept, lowest weight first; then only the required concepts
/// remain; then the anchor alone; and last everything is OR-ed. The ladder is
/// truncated to the budget, and a plan that spends its whole budget never
/// reaches the broad end — which is the honest behaviour, because a plan that
/// reached AnyOf would have spent five requests on one question.
fn ladder(concepts: &[Concept], budget: usize, max_results: u16) -> Vec<PlannedSearch> {
    if budget == 0 || concepts.is_empty() {
        return Vec::new();
    }
    let anchor = concepts.iter().find(|c| c.protected).map(|c| c.id);
    let required: Vec<u8> = concepts
        .iter()
        .filter(|c| c.required)
        .map(|c| c.id)
        .collect();
    let all: Vec<u8> = concepts.iter().map(|c| c.id).collect();
    // The optional concepts, the best one first.
    let mut optional: Vec<u8> = concepts
        .iter()
        .filter(|c| !c.required && !c.protected)
        .map(|c| c.id)
        .collect();
    optional.sort_by(|a, b| {
        let weight_of = |id: &u8| {
            concepts
                .iter()
                .find(|c| c.id == *id)
                .map(|c| c.weight)
                .unwrap_or(0.0)
        };
        weight_of(b).total_cmp(&weight_of(a)).then_with(|| a.cmp(b))
    });

    // The rungs are the **kinds** of relaxation, not one step at a time. Dropping one
    // optional term per rung would need six requests to reach the anchor, and a budget of
    // four would never get there — the run would spend every request on a query that is
    // still too strict. Each rung below is a different kind of query.
    let mut rungs: Vec<(Vec<u8>, Relax)> = Vec::new();
    // The tightest: everything must match.
    rungs.push((all.clone(), Relax::Strict));
    // The required concepts alone: the anchor and the protected spans. A question with no
    // protected span has no required concept, and an empty rung is no query at all — the
    // compiler is right to refuse it, so the ladder must not build one.
    if !required.is_empty() && required.len() < all.len() {
        rungs.push((required.clone(), Relax::RequiredOnly));
    }
    // The anchor alone: the one term that identifies the subject.
    if let Some(anchor) = anchor {
        if anchor != required.first().copied().unwrap_or(u8::MAX) || required.len() > 1 {
            rungs.push((vec![anchor], Relax::AnchorOnly));
        }
    }
    // Everything, OR-ed: the loosest, and the one that always returns something.
    rungs.push((all, Relax::AnyOf));

    // No empty rung: a query with no terms is not a query.
    rungs.retain(|(concepts, _)| !concepts.is_empty());
    rungs.truncate(budget);
    rungs
        .into_iter()
        .enumerate()
        .map(|(index, (concepts, relax))| PlannedSearch {
            id: index as u8,
            concepts,
            relax,
            max_results,
        })
        .collect()
}

/// The filters a request carried, and nothing else.
///
/// A planner never invents an author, a date or a category: the filters of a
/// plan are exactly the filters of the request.
pub fn filters_of(req: &PlanRequest) -> Filters {
    req.filters.clone()
}

#[cfg(test)]
mod tests {
    use crate::search::plan::BackendCompiler;

    /// A question with no protected span has no required concept, and the ladder must not
    /// build a rung with no terms — the compiler refuses an empty query, and it is right to.
    #[test]
    fn no_rung_is_empty() {
        let planner = DeterministicPlanner::rake();
        let mut request = PlanRequest::new(
            "Benchmarking agents for legal tasks such as issue identification, rule recall, and drawing conclusions.",
        );
        request.budget = 4;
        let plan = planner.plan(&request).expect("a plan");
        for search in &plan.searches {
            assert!(
                !search.concepts.is_empty(),
                "a rung with no terms is not a query"
            );
        }
        // And every rung compiles.
        for search in &plan.searches {
            let compiled = crate::search::plan::compile::ArxivCompiler.compile(&plan, search);
            assert!(compiled.is_ok(), "{search:?}: {compiled:?}");
        }
    }

    /// The ladder must reach the anchor inside the default budget. The old ladder dropped
    /// one optional term per rung, so six requests were needed to get there and a budget of
    /// four never did — every request went to a query that was still too strict.
    #[test]
    fn the_ladder_reaches_the_anchor_within_the_default_budget() {
        let planner = DeterministicPlanner::rake();
        let mut request = PlanRequest::new(
            "Which paper from Nvidia improves upon GRPO by decoupling the normalization of individual reward components?",
        );
        request.budget = 4;
        let plan = planner.plan(&request).expect("a plan");
        let relaxes: Vec<Relax> = plan.searches.iter().map(|s| s.relax).collect();
        // A rung that is the anchor alone must be inside the budget: that is the query that
        // finds the subject when the strict one is too strict.
        let anchor = plan
            .concepts
            .iter()
            .find(|c| c.protected)
            .map(|c| c.id)
            .expect("the anchor");
        let has_anchor_rung = plan
            .searches
            .iter()
            .any(|s| s.concepts.len() == 1 && s.concepts[0] == anchor);
        assert!(
            has_anchor_rung,
            "the anchor rung must be inside the budget: {relaxes:?}"
        );
        assert!(relaxes.len() <= 4, "the budget is the cap: {relaxes:?}");
        // And the rungs relax in order.
        let rank = |r: Relax| match r {
            Relax::Strict => 0,
            Relax::DropLowestOptional => 1,
            Relax::RequiredOnly => 2,
            Relax::AnchorOnly => 3,
            Relax::AnyOf => 4,
        };
        for pair in relaxes.windows(2) {
            assert!(
                rank(pair[1]) >= rank(pair[0]),
                "the ladder tightened: {relaxes:?}"
            );
        }
    }

    use super::*;
    use crate::search::plan::types::FilterSource;

    fn request(question: &str) -> PlanRequest {
        PlanRequest::new(question)
    }

    #[test]
    fn the_same_question_gives_the_same_plan() {
        let planner = DeterministicPlanner::rake();
        let first = planner
            .plan(&request(
                "Which paper improves upon GRPO by decoupling normalization?",
            ))
            .expect("plan");
        let second = planner
            .plan(&request(
                "Which paper improves upon GRPO by decoupling normalization?",
            ))
            .expect("plan");
        assert_eq!(first, second);
    }

    #[test]
    fn the_ladder_starts_strict_and_ends_broad() {
        let planner = DeterministicPlanner::rake();
        let plan = planner
            .plan(&request("Which paper from Nvidia improves upon GRPO by decoupling the normalization of individual reward components?"))
            .expect("plan");
        assert!(!plan.searches.is_empty());
        assert_eq!(plan.searches[0].relax, Relax::Strict);
        // The ladder relaxes monotonically: each rung is no tighter than the
        // one before it.
        let rank = |r: Relax| match r {
            Relax::Strict => 0,
            Relax::DropLowestOptional => 1,
            Relax::RequiredOnly => 2,
            Relax::AnchorOnly => 3,
            Relax::AnyOf => 4,
        };
        for pair in plan.searches.windows(2) {
            assert!(
                rank(pair[1].relax) >= rank(pair[0].relax),
                "the ladder tightened: {:?} then {:?}",
                pair[0].relax,
                pair[1].relax
            );
        }
    }

    #[test]
    fn the_ladder_never_exceeds_the_budget() {
        let planner = DeterministicPlanner::rake();
        let mut req = request("Which paper from Nvidia improves upon GRPO by decoupling the normalization of individual reward components?");
        req.budget = 2;
        let plan = planner.plan(&req).expect("plan");
        assert!(
            plan.searches.len() <= 2,
            "the ladder was longer than the budget"
        );
    }

    #[test]
    fn no_filter_is_invented() {
        let planner = DeterministicPlanner::rake();
        let plan = planner
            .plan(&request("Which paper from Nvidia improves upon GRPO?"))
            .expect("plan");
        assert!(plan.filters.is_empty());
    }

    #[test]
    fn a_filter_from_a_flag_is_carried() {
        let planner = DeterministicPlanner::rake();
        let mut req = request("Which paper from Nvidia improves upon GRPO?");
        req.filters
            .categories
            .push(("cs.LG".to_owned(), FilterSource::Flag));
        let plan = planner.plan(&req).expect("plan");
        assert_eq!(plan.filters.categories.len(), 1);
        assert_eq!(plan.filters.categories[0].1, FilterSource::Flag);
    }

    #[test]
    fn the_plan_records_its_policy_version_and_its_planner() {
        let planner = DeterministicPlanner::rake();
        let plan = planner
            .plan(&request("Which paper improves upon GRPO?"))
            .expect("plan");
        assert_eq!(plan.policy_version, POLICY_VERSION);
        assert_eq!(plan.planner, PlannerId::Rake);
    }

    #[test]
    fn an_empty_question_is_refused() {
        let planner = DeterministicPlanner::rake();
        assert!(planner.plan(&request("   ")).is_err());
    }

    #[test]
    fn the_three_extractors_differ_only_in_their_concepts() {
        let q = "Which paper from Nvidia improves upon GRPO by decoupling the normalization of individual reward components?";
        let rake_plan = DeterministicPlanner::rake()
            .plan(&request(q))
            .expect("plan");
        let chunk_plan = DeterministicPlanner::linguistic()
            .plan(&request(q))
            .expect("plan");
        assert_ne!(rake_plan.concepts, chunk_plan.concepts);
        assert_eq!(rake_plan.kind, chunk_plan.kind);
    }

    #[test]
    fn a_non_english_question_still_plans() {
        let planner = DeterministicPlanner::rake();
        let plan = planner
            .plan(&request("Welche Papiere nutzen GRPO?"))
            .expect("plan");
        assert!(!plan.searches.is_empty());
    }
}
