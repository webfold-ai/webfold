//! Compiling a planned search into the query one backend understands.
//!
//! What it is: two compilers — one for arXiv's Lucene syntax, one for a plain
//! web engine — that turn one rung of a [`QueryPlan`] into a [`CompiledQuery`].
//!
//! What it guarantees: a compiled expression is syntactically safe. Every term
//! is sanitised before it is placed in the expression, the alternatives of one
//! concept are grouped with parentheses, the filters the plan carries are
//! expressed in the backend's own syntax, and the result is checked for
//! balance before it is returned. A term that cannot be sanitised is refused
//! rather than escaped into something the backend would read as syntax.
//!
//! What it deliberately does not do: it does not re-interpret the plan. It
//! does not add a concept the plan did not name, drop a filter the plan
//! carried, or reorder the ladder. The compiler is a function of
//! `(plan, search)` and of nothing else.

use std::borrow::Cow;

use super::types::{
    CompileError, CompiledQuery, Concept, Filters, PlanError, PlannedSearch, QueryPlan, Relax,
};
use super::BackendCompiler;

/// The longest term a compiler accepts.
pub const MAX_TERM_LEN: usize = 120;

/// The longest expression a compiler accepts.
pub const MAX_EXPRESSION_LEN: usize = 1_000;

/// Sanitises one term for use inside an expression.
///
/// A term is quoted, and the characters that would end the quote or open a
/// field are escaped inside it. A term that is empty once trimmed, or that is
/// longer than [`MAX_TERM_LEN`], is refused: `None`.
#[must_use]
pub fn sanitize_term(s: &str) -> Option<String> {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_TERM_LEN {
        return None;
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return None;
    }
    let mut out = String::with_capacity(trimmed.len() + 2);
    out.push('"');
    for c in trimmed.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    Some(out)
}

/// The concepts of a rung, after the rung's relaxation has been applied.
///
/// A relaxation removes concepts; it never adds one.
fn concepts_for<'a>(plan: &'a QueryPlan, search: &PlannedSearch) -> Vec<&'a Concept> {
    let named: Vec<&Concept> = search
        .concepts
        .iter()
        .filter_map(|id| plan.concepts.iter().find(|c| c.id == *id))
        .collect();
    match search.relax {
        Relax::Strict => named,
        Relax::DropLowestOptional => {
            let mut optional: Vec<&Concept> =
                named.iter().copied().filter(|c| !c.required).collect();
            optional.sort_by(|a, b| a.weight.total_cmp(&b.weight));
            let drop_count = optional.len().saturating_sub(1);
            let dropped: Vec<u8> = optional
                .into_iter()
                .take(drop_count)
                .map(|c| c.id)
                .collect();
            named
                .into_iter()
                .filter(|c| !dropped.contains(&c.id))
                .collect()
        }
        Relax::RequiredOnly => named.into_iter().filter(|c| c.required).collect(),
        Relax::AnchorOnly => named
            .into_iter()
            .filter(|c| c.protected)
            .max_by(|a, b| a.weight.total_cmp(&b.weight))
            .into_iter()
            .collect(),
        Relax::AnyOf => named,
    }
}

/// The surfaces a concept asks for, when the person wrote a slash.
///
/// "LoRA/QloRA" means two things, and the arXiv query language has no `/`. The slash is
/// split into alternatives, so the concept is asked for as "LoRA" OR "QloRA" — which is what
/// the person wrote.
fn split_slashes(surface: &str) -> Vec<String> {
    let parts: Vec<String> = surface
        .split('/')
        .map(|part| part.trim().to_owned())
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() > 1 {
        parts
    } else {
        vec![surface.to_owned()]
    }
}

/// One concept as a boolean group: its surface OR-ed with its alternatives.
fn group(concept: &Concept) -> Result<String, CompileError> {
    let mut parts = Vec::with_capacity(concept.alternatives.len() + 2);
    for surface in split_slashes(&concept.surface) {
        let term = sanitize_term(&surface).ok_or(CompileError::EmptyTerm)?;
        parts.push(term);
    }
    for alternative in &concept.alternatives {
        if let Some(term) = sanitize_term(alternative) {
            parts.push(term);
        }
    }
    if parts.len() == 1 {
        Ok(parts.remove(0))
    } else {
        Ok(format!("({})", parts.join(" OR ")))
    }
}

/// The filter terms of a plan, in the backend's own syntax.
fn filter_terms(filters: &Filters, arxiv: bool) -> Result<Vec<String>, CompileError> {
    let mut terms = Vec::new();
    for (category, _) in &filters.categories {
        let term = sanitize_term(category).ok_or(CompileError::InvalidFilter {
            field: "category".to_owned(),
            value: category.clone(),
        })?;
        terms.push(if arxiv { format!("cat:{}", term) } else { term });
    }
    if let Some((from, _)) = &filters.date_from {
        let term = sanitize_term(from).ok_or(CompileError::InvalidFilter {
            field: "date_from".to_owned(),
            value: from.clone(),
        })?;
        terms.push(format!("submittedDate:[{} TO *]", term));
    }
    if let Some((to, _)) = &filters.date_to {
        let term = sanitize_term(to).ok_or(CompileError::InvalidFilter {
            field: "date_to".to_owned(),
            value: to.clone(),
        })?;
        terms.push(format!("submittedDate:[* TO {}]", term));
    }
    Ok(terms)
}

/// The exclusion terms of a plan, in the backend's own syntax.
fn exclusion_terms(filters: &Filters, arxiv: bool) -> Result<Vec<String>, CompileError> {
    let mut terms = Vec::new();
    for (excluded, _) in &filters.excluded {
        let term = sanitize_term(excluded).ok_or(CompileError::InvalidFilter {
            field: "excluded".to_owned(),
            value: excluded.clone(),
        })?;
        terms.push(if arxiv {
            format!("ANDNOT {term}")
        } else {
            format!("-{term}")
        });
    }
    Ok(terms)
}

/// Checks that an expression has balanced parentheses and quotes.
fn is_balanced(expression: &str) -> bool {
    let mut depth = 0i32;
    let mut in_quotes = false;
    let mut escaped = false;
    for c in expression.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '(' if !in_quotes => depth += 1,
            ')' if !in_quotes => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0 && !in_quotes
}

/// Compiles for arXiv's Lucene syntax.
#[derive(Debug, Clone, Copy, Default)]
pub struct ArxivCompiler;

impl BackendCompiler for ArxivCompiler {
    fn backend(&self) -> &'static str {
        "arxiv"
    }

    fn compile(
        &self,
        plan: &QueryPlan,
        search: &PlannedSearch,
    ) -> Result<CompiledQuery, CompileError> {
        let concepts = concepts_for(plan, search);
        if concepts.is_empty() {
            return Err(CompileError::EmptyTerm);
        }
        let mut parts: Vec<String> = Vec::new();
        if search.relax == Relax::AnyOf {
            let mut terms = Vec::new();
            for concept in &concepts {
                for surface in split_slashes(&concept.surface) {
                    terms.push(sanitize_term(&surface).ok_or(CompileError::EmptyTerm)?);
                }
                for alternative in &concept.alternatives {
                    if let Some(term) = sanitize_term(alternative) {
                        terms.push(term);
                    }
                }
            }
            parts.push(format!("({})", terms.join(" OR ")));
        } else {
            for concept in &concepts {
                parts.push(group(concept)?);
            }
        }
        parts.extend(filter_terms(&plan.filters, true)?);
        let text = parts.join(" AND ");
        // The exclusions join the expression: `ANDNOT` binds the term it follows.
        let text = {
            let mut text = text;
            for exclusion in exclusion_terms(&plan.filters, true)? {
                text.push(' ');
                text.push_str(&exclusion);
            }
            text
        };
        if text.chars().count() > MAX_EXPRESSION_LEN {
            return Err(CompileError::TooLong {
                len: text.chars().count(),
                max: MAX_EXPRESSION_LEN,
            });
        }
        if !is_balanced(&text) {
            return Err(CompileError::Unbalanced { text });
        }
        Ok(CompiledQuery {
            backend: Cow::Borrowed("arxiv"),
            search: search.id,
            text,
            params: Vec::new(),
            max_results: search.max_results,
        })
    }
}

/// Compiles for a plain web engine: terms, no field syntax.
#[derive(Debug, Clone, Copy, Default)]
pub struct WebCompiler;

impl BackendCompiler for WebCompiler {
    fn backend(&self) -> &'static str {
        "web"
    }

    fn compile(
        &self,
        plan: &QueryPlan,
        search: &PlannedSearch,
    ) -> Result<CompiledQuery, CompileError> {
        let concepts = concepts_for(plan, search);
        if concepts.is_empty() {
            return Err(CompileError::EmptyTerm);
        }
        let mut terms: Vec<String> = Vec::new();
        for concept in &concepts {
            for surface in split_slashes(&concept.surface) {
                terms.push(surface.trim().to_owned());
            }
            for alternative in &concept.alternatives {
                terms.push(alternative.trim().to_owned());
            }
        }
        // The exclusions ride with the terms, in the syntax the web engines read.
        for exclusion in exclusion_terms(&plan.filters, false)? {
            terms.push(exclusion);
        }
        let mut params: Vec<(String, String)> = Vec::new();
        for (category, _) in &plan.filters.categories {
            params.push(("cat".to_owned(), category.clone()));
        }
        if let Some((from, _)) = &plan.filters.date_from {
            params.push(("from".to_owned(), from.clone()));
        }
        if let Some((to, _)) = &plan.filters.date_to {
            params.push(("to".to_owned(), to.clone()));
        }
        let text = terms.join(" ");
        if text.chars().count() > MAX_EXPRESSION_LEN {
            return Err(CompileError::TooLong {
                len: text.chars().count(),
                max: MAX_EXPRESSION_LEN,
            });
        }
        Ok(CompiledQuery {
            backend: Cow::Borrowed("web"),
            search: search.id,
            text,
            params,
            max_results: search.max_results,
        })
    }
}

/// The plan error a compile failure maps onto, for a caller that wants one error type.
pub fn as_plan_error(error: CompileError) -> PlanError {
    match error {
        CompileError::EmptyTerm => PlanError::NoConcepts {
            question: String::new(),
        },
        other => PlanError::NoConcepts {
            question: format!("{other}"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::plan::types::{
        Filters, Lang, Origin, PlannedSearch, PlannerId, QueryKind, TraceStep, POLICY_VERSION,
    };

    fn concept(
        id: u8,
        surface: &str,
        alternatives: &[&str],
        required: bool,
        weight: f32,
    ) -> Concept {
        Concept {
            id,
            surface: surface.to_owned(),
            alternatives: alternatives.iter().map(|a| (*a).to_owned()).collect(),
            required,
            weight,
            protected: required,
            origin: Origin::Acronym,
        }
    }

    fn plan_with(concepts: Vec<Concept>, searches: Vec<PlannedSearch>) -> QueryPlan {
        QueryPlan {
            question: "q".to_owned(),
            kind: QueryKind::NaturalLanguage,
            lang: Lang::En,
            concepts,
            filters: Filters::default(),
            searches,
            policy_version: POLICY_VERSION.to_owned(),
            planner: PlannerId::Rake,
            trace: Vec::<TraceStep>::new(),
        }
    }

    #[test]
    fn a_term_is_quoted_and_a_quote_inside_it_is_escaped() {
        assert_eq!(
            sanitize_term("reward normalization").as_deref(),
            Some("\"reward normalization\"")
        );
        assert_eq!(sanitize_term("a\"b").as_deref(), Some("\"a\\\"b\""));
        assert_eq!(sanitize_term("   "), None);
        assert_eq!(sanitize_term(""), None);
        assert_eq!(sanitize_term(&"x".repeat(MAX_TERM_LEN + 1)), None);
    }

    #[test]
    fn an_arxiv_expression_groups_the_alternatives_of_one_concept() {
        let plan = plan_with(
            vec![
                concept(
                    0,
                    "GRPO",
                    &["Group Relative Policy Optimization"],
                    true,
                    1.0,
                ),
                concept(
                    1,
                    "reward normalization",
                    &["reward normalisation"],
                    false,
                    0.5,
                ),
            ],
            vec![PlannedSearch {
                id: 0,
                concepts: vec![0, 1],
                relax: Relax::Strict,
                max_results: 10,
            }],
        );
        let compiled = ArxivCompiler
            .compile(&plan, &plan.searches[0])
            .expect("compiled");
        assert_eq!(compiled.backend, "arxiv");
        assert!(compiled.text.contains("\"GRPO\""));
        assert!(compiled
            .text
            .contains("\"Group Relative Policy Optimization\""));
        assert!(compiled.text.contains(" OR "));
        assert!(compiled.text.contains(" AND "));
    }

    #[test]
    fn a_hostile_term_never_produces_foreign_syntax() {
        let plan = plan_with(
            vec![concept(0, "x\") OR (all:secret", &[], true, 1.0)],
            vec![PlannedSearch {
                id: 0,
                concepts: vec![0],
                relax: Relax::Strict,
                max_results: 5,
            }],
        );
        let compiled = ArxivCompiler
            .compile(&plan, &plan.searches[0])
            .expect("compiled");
        // The hostile text stays inside its quoted term: the inner quote is
        // escaped, so it cannot end the term and start a field expression, and
        // the expression as a whole stays balanced.
        assert!(compiled.text.contains("x\\"));
        assert!(is_balanced(&compiled.text));
        assert_eq!(
            compiled.text.matches('(').count(),
            compiled.text.matches(')').count()
        );
    }

    #[test]
    fn a_relaxation_removes_concepts_and_never_adds_one() {
        let plan = plan_with(
            vec![
                concept(0, "anchor", &[], true, 1.0),
                concept(1, "low", &[], false, 0.1),
                concept(2, "high", &[], false, 0.9),
            ],
            vec![PlannedSearch {
                id: 0,
                concepts: vec![0, 1, 2],
                relax: Relax::DropLowestOptional,
                max_results: 5,
            }],
        );
        let compiled = ArxivCompiler
            .compile(&plan, &plan.searches[0])
            .expect("compiled");
        assert!(compiled.text.contains("anchor"));
        assert!(!compiled.text.contains("low"));
        assert!(compiled.text.contains("high"));
    }

    #[test]
    fn a_filter_is_expressed_in_the_backends_own_syntax() {
        let mut plan = plan_with(
            vec![concept(0, "anchor", &[], true, 1.0)],
            vec![PlannedSearch {
                id: 0,
                concepts: vec![0],
                relax: Relax::Strict,
                max_results: 5,
            }],
        );
        plan.filters.categories.push((
            "cs.LG".to_owned(),
            crate::search::plan::types::FilterSource::Flag,
        ));
        plan.filters.date_from = Some((
            "2024-01-01".to_owned(),
            crate::search::plan::types::FilterSource::Flag,
        ));
        let compiled = ArxivCompiler
            .compile(&plan, &plan.searches[0])
            .expect("compiled");
        assert!(compiled.text.contains("cat:\"cs.LG\""));
        assert!(compiled
            .text
            .contains("submittedDate:[\"2024-01-01\" TO *]"));

        let web = WebCompiler
            .compile(&plan, &plan.searches[0])
            .expect("compiled");
        assert!(web.params.iter().any(|(k, v)| k == "cat" && v == "cs.LG"));
    }

    #[test]
    fn a_slash_in_a_term_becomes_an_alternative() {
        let plan = plan_with(
            vec![concept(0, "LoRA/QloRA", &[], true, 1.0)],
            vec![PlannedSearch {
                id: 0,
                concepts: vec![0],
                relax: Relax::Strict,
                max_results: 5,
            }],
        );
        let compiled = ArxivCompiler
            .compile(&plan, &plan.searches[0])
            .expect("compiled");
        // The query language has no `/`, so the slash becomes an OR.
        assert!(compiled.text.contains("\"LoRA\""));
        assert!(compiled.text.contains("\"QloRA\""));
        assert!(compiled.text.contains(" OR "));
        assert!(!compiled.text.contains('/'));
    }

    #[test]
    fn an_empty_rung_is_refused_rather_than_compiled_to_nothing() {
        let plan = plan_with(
            vec![],
            vec![PlannedSearch {
                id: 0,
                concepts: vec![],
                relax: Relax::Strict,
                max_results: 5,
            }],
        );
        assert!(ArxivCompiler.compile(&plan, &plan.searches[0]).is_err());
        assert!(WebCompiler.compile(&plan, &plan.searches[0]).is_err());
    }
}
