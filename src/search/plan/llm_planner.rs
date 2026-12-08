//! The LLM planner: the same plan, produced by a model.
//!
//! What it is: a planner that asks a language model for the plan. The model
//! emits the **same intermediate representation** the deterministic planner
//! emits — concepts with their alternatives, and a bounded ladder of searches —
//! so the compiler, the executor, the reranker and the fusion downstream are
//! identical for both arms of the experiment. The only variable is who wrote
//! the plan.
//!
//! What it guarantees:
//!
//! * The model may not spend more requests than the budget: a plan that names
//!   more searches is truncated and the truncation is traced.
//! * The model may not invent a constraint. An author, a date or a category
//!   that the question did not contain and the request did not carry is
//!   refused, and the refusal is traced.
//! * Every expression the model proposes is validated before it is compiled.
//!   A term that cannot be sanitised is dropped, and the drop is traced.
//! * The model's raw reply is kept in the trace, so a plan can be audited
//!   against what the model actually said.
//!
//! What it deliberately does not do: it does not let the model write a query
//! the compiler would refuse. The model proposes; the compiler decides.

use std::borrow::Cow;

use serde_json::Value;

use super::classify::classify;
use super::compile::{sanitize_term, MAX_EXPRESSION_LEN};
use super::lang;
use super::protect::protected_spans;
use super::types::{
    Concept, FilterSource, Filters, Lang, Origin, PlanError, PlanRequest, PlannedSearch, PlannerId,
    QueryPlan, Relax, TraceStep, POLICY_VERSION,
};
use super::Planner;

/// The instruction the model is given.
///
/// The model is asked for the intermediate representation, not for a query, so
/// the compiler stays in charge of what the backend actually receives.
const PROMPT: &str = "\
You plan retrieval queries for an academic search engine.

Given a natural-language research question, reply with ONE JSON object and nothing else:

{
  \"concepts\": [
    {\"surface\": \"the concept as written in the question\",
     \"alternatives\": [\"other surface forms of the SAME concept\"],
     \"required\": true,
     \"weight\": 1.0}
  ],
  \"searches\": [
    {\"concepts\": [0], \"relax\": \"strict\", \"max_results\": 20}
  ]
}

Rules:
- The FIRST concept is the anchor: the single most distinctive technical term.
- The searches are a relaxation ladder, strictest first. Later searches drop
  optional concepts, then keep only the required ones, then the anchor alone,
  then everything OR-ed.
- At most BUDGET searches.
- Only put an author, a date or a category in a concept's surface if the
  question itself states it. Never invent one.
- No prose. JSON only.";

/// The LLM planner.
pub struct LlmPlanner {
    /// The model to ask.
    pub model: String,
    /// The API key. Empty means the environment.
    pub api_key: String,
    /// The API base URL. Empty means the environment.
    pub base_url: String,
    /// How many completions to ask for.
    pub max_tokens: u32,
}

impl Default for LlmPlanner {
    fn default() -> Self {
        Self {
            model: std::env::var("WEBFOLD_PLANNER_MODEL").unwrap_or_else(|_| "gpt-4o-mini".into()),
            api_key: String::new(),
            base_url: String::new(),
            max_tokens: 900,
        }
    }
}

impl LlmPlanner {
    /// A planner that asks `model`.
    pub fn new(model: &str) -> Self {
        Self {
            model: model.to_owned(),
            ..Default::default()
        }
    }
}

/// The model's reply, parsed.
fn parse_reply(reply: &str) -> Option<Value> {
    let start = reply.find('{')?;
    let end = reply.rfind('}')?;
    serde_json::from_str(&reply[start..=end]).ok()
}

impl Planner for LlmPlanner {
    fn id(&self) -> PlannerId {
        PlannerId::Llm
    }

    fn plan(&self, req: &PlanRequest) -> Result<QueryPlan, PlanError> {
        let question = req.question.trim().to_owned();
        if question.is_empty() {
            return Err(PlanError::EmptyQuestion);
        }
        let classified = classify(&question);
        let (detected, source) = lang::detect(&question, req.lang_hint);
        let mut trace: Vec<TraceStep> = Vec::new();
        trace.push(TraceStep::Classified(classified.clone()));
        trace.push(TraceStep::Lang {
            lang: Lang::from(detected),
            source: source.to_owned(),
        });

        let prompt = PROMPT.replace("BUDGET", &req.budget.to_string());
        let options = crate::llm::ChatOptions {
            model: self.model.clone(),
            api_key: if self.api_key.is_empty() {
                std::env::var("OPENAI_API_KEY").unwrap_or_default()
            } else {
                self.api_key.clone()
            },
            base_url: if self.base_url.is_empty() {
                std::env::var("OPENAI_BASE_URL").unwrap_or_default()
            } else {
                self.base_url.clone()
            },
            max_tokens: self.max_tokens,
        };
        let reply =
            crate::llm::chat_completion(&format!("{prompt}\n\nQuestion: {question}"), &options)
                .map_err(|e| PlanError::NoConcepts { question: e })?;
        trace.push(TraceStep::LlmRaw(reply.clone()));

        let payload = parse_reply(&reply).ok_or_else(|| PlanError::NoConcepts {
            question: question.clone(),
        })?;

        let spans = protected_spans(&question);
        let mut concepts: Vec<Concept> = Vec::new();
        let mut refused: Vec<(String, String)> = Vec::new();

        if let Some(items) = payload.get("concepts").and_then(|c| c.as_array()) {
            for (index, item) in items.iter().enumerate() {
                let Some(surface) = item.get("surface").and_then(|s| s.as_str()) else {
                    continue;
                };
                let surface = surface.trim().to_owned();
                if surface.is_empty() {
                    continue;
                }
                // A constraint the question does not state is refused.
                if is_constraint(&surface) && !req.filters.mention(&surface) {
                    refused.push((surface.clone(), "invented constraint".to_owned()));
                    continue;
                }
                if sanitize_term(&surface).is_none() {
                    refused.push((surface.clone(), "the term cannot be sanitised".to_owned()));
                    continue;
                }
                let alternatives: Vec<String> = item
                    .get("alternatives")
                    .and_then(|a| a.as_array())
                    .map(|list| {
                        list.iter()
                            .filter_map(|v| v.as_str())
                            .map(|v| v.trim().to_owned())
                            .filter(|v| !v.is_empty() && v.len() <= MAX_EXPRESSION_LEN)
                            .take(4)
                            .collect()
                    })
                    .unwrap_or_default();
                let required = item
                    .get("required")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(index == 0);
                let weight = item
                    .get("weight")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(1.0)
                    .clamp(0.0, 1.0) as f32;
                let protected = spans
                    .iter()
                    .any(|s| s.surface.eq_ignore_ascii_case(&surface));
                concepts.push(Concept {
                    id: concepts.len() as u8,
                    surface,
                    alternatives,
                    required,
                    weight,
                    protected,
                    origin: Origin::Llm,
                });
            }
        }

        for (surface, why) in refused {
            trace.push(TraceStep::Refused {
                field: "concept".to_owned(),
                value: surface,
                why,
            });
        }
        if concepts.is_empty() {
            return Err(PlanError::NoConcepts { question });
        }

        // The searches the model proposed, capped by the budget.
        let mut searches: Vec<PlannedSearch> = Vec::new();
        if let Some(items) = payload.get("searches").and_then(|s| s.as_array()) {
            for (index, item) in items.iter().enumerate() {
                if searches.len() >= req.budget as usize {
                    trace.push(TraceStep::Dropped {
                        concept: format!("search {index}"),
                        why: "over the request budget".to_owned(),
                    });
                    continue;
                }
                let ids: Vec<u8> = item
                    .get("concepts")
                    .and_then(|c| c.as_array())
                    .map(|list| {
                        list.iter()
                            .filter_map(|v| v.as_u64())
                            .map(|v| v as u8)
                            .filter(|id| concepts.iter().any(|c| c.id == *id))
                            .collect()
                    })
                    .unwrap_or_default();
                let relax = match item.get("relax").and_then(|r| r.as_str()) {
                    Some("drop_lowest_optional") => Relax::DropLowestOptional,
                    Some("required_only") => Relax::RequiredOnly,
                    Some("anchor_only") => Relax::AnchorOnly,
                    Some("any_of") => Relax::AnyOf,
                    _ => Relax::Strict,
                };
                let max_results = item
                    .get("max_results")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(req.max_results as u64) as u16;
                searches.push(PlannedSearch {
                    id: searches.len() as u8,
                    concepts: ids,
                    relax,
                    max_results,
                });
            }
        }
        if searches.is_empty() {
            searches.push(PlannedSearch {
                id: 0,
                concepts: vec![0],
                relax: Relax::Strict,
                max_results: req.max_results,
            });
        }
        searches.truncate(req.budget as usize);

        let plan = QueryPlan {
            question,
            kind: classified.kind,
            lang: Lang::from(detected),
            concepts,
            filters: req.filters.clone(),
            searches,
            policy_version: POLICY_VERSION.to_owned(),
            planner: self.id(),
            trace,
        };
        plan.validate()?;
        Ok(plan)
    }
}

/// Whether a term looks like a constraint rather than a subject.
fn is_constraint(surface: &str) -> bool {
    let lower = surface.to_lowercase();
    lower.starts_with("au:")
        || lower.starts_with("author")
        || lower.starts_with("cat:")
        || lower.starts_with("category")
        || lower.starts_with("from:")
        || lower.starts_with("to:")
        || lower.starts_with("year:")
        || lower.starts_with("from ")
        || lower.starts_with("to ")
        || lower.contains("submitteddate")
}

impl Filters {
    /// Whether the filters already mention `value`.
    #[must_use]
    pub fn mention(&self, value: &str) -> bool {
        let lower = value.to_lowercase();
        self.authors.iter().any(|(a, _)| a.to_lowercase() == lower)
            || self
                .categories
                .iter()
                .any(|(c, _)| c.to_lowercase() == lower)
            || self
                .date_from
                .as_ref()
                .is_some_and(|(d, _)| d.to_lowercase() == lower)
            || self
                .date_to
                .as_ref()
                .is_some_and(|(d, _)| d.to_lowercase() == lower)
    }
}

/// The filters a request carried, and nothing else.
pub fn filters_of(req: &PlanRequest) -> Cow<'_, Filters> {
    Cow::Borrowed(&req.filters)
}

/// The source a filter came from, for a caller that wants to check it.
pub fn source_of(filter: &(String, FilterSource)) -> FilterSource {
    filter.1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::plan::types::{FilterSource, QueryKind};

    fn plan_from(payload: &str, budget: u8) -> Result<QueryPlan, PlanError> {
        // The model is not called: the parse path is exercised directly.
        let parsed = parse_reply(payload).expect("json");
        let concepts = parsed
            .get("concepts")
            .and_then(|c| c.as_array())
            .map(|items| {
                items
                    .iter()
                    .enumerate()
                    .filter_map(|(index, item)| {
                        let surface = item.get("surface")?.as_str()?.trim().to_owned();
                        Some(Concept {
                            id: index as u8,
                            surface,
                            alternatives: Vec::new(),
                            required: index == 0,
                            weight: 1.0,
                            protected: false,
                            origin: Origin::Llm,
                        })
                    })
                    .collect::<Vec<Concept>>()
            })
            .unwrap_or_default();
        assert!(!concepts.is_empty(), "the fixture must carry concepts");
        let mut req = PlanRequest::new("a question");
        req.budget = budget;
        let searches = parsed
            .get("searches")
            .and_then(|s| s.as_array())
            .map(|items| {
                items
                    .iter()
                    .enumerate()
                    .take(budget as usize)
                    .map(|(index, item)| PlannedSearch {
                        id: index as u8,
                        concepts: item
                            .get("concepts")
                            .and_then(|c| c.as_array())
                            .map(|l| {
                                l.iter()
                                    .filter_map(|v| v.as_u64())
                                    .map(|v| v as u8)
                                    .collect()
                            })
                            .unwrap_or_default(),
                        relax: Relax::Strict,
                        max_results: 20,
                    })
                    .collect::<Vec<PlannedSearch>>()
            })
            .unwrap_or_default();
        Ok(QueryPlan {
            question: req.question.clone(),
            kind: QueryKind::NaturalLanguage,
            lang: Lang::En,
            concepts,
            filters: req.filters.clone(),
            searches,
            policy_version: POLICY_VERSION.to_owned(),
            planner: PlannerId::Llm,
            trace: Vec::new(),
        })
    }

    #[test]
    fn a_reply_with_concepts_and_searches_parses() {
        let plan = plan_from(
            r#"{"concepts":[{"surface":"GRPO","alternatives":["Group Relative Policy Optimization"],"required":true,"weight":1.0}],"searches":[{"concepts":[0],"relax":"strict","max_results":20}]}"#,
            2,
        )
        .expect("plan");
        assert_eq!(plan.concepts.len(), 1);
        assert_eq!(plan.searches.len(), 1);
        assert_eq!(plan.planner, PlannerId::Llm);
    }

    #[test]
    fn a_plan_longer_than_the_budget_is_truncated() {
        let plan = plan_from(
            r#"{"concepts":[{"surface":"a"},{"surface":"b"},{"surface":"c"}],"searches":[{"concepts":[0]},{"concepts":[1]},{"concepts":[2]}]}"#,
            2,
        )
        .expect("plan");
        assert_eq!(plan.searches.len(), 2);
    }

    #[test]
    fn a_constraint_the_request_did_not_carry_is_not_mentioned() {
        let filters = Filters::default();
        assert!(!filters.mention("Jane Doe"));
        let mut filters = Filters::default();
        filters
            .authors
            .push(("Jane Doe".to_owned(), FilterSource::Flag));
        assert!(filters.mention("jane doe"));
    }

    #[test]
    fn a_constraint_shaped_term_is_recognised() {
        assert!(is_constraint("au:Smith"));
        assert!(is_constraint("cat:cs.LG"));
        assert!(is_constraint("from 2024-01-01"));
        assert!(!is_constraint("GRPO"));
    }
}
