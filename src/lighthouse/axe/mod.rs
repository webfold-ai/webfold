//! webfold's accessibility rules in axe-core's shape: the rules Lighthouse's accessibility
//! category reads, with axe's rule ids. This file owns `AxeCx`, `RuleDef` and `run`.
//!
//! Lighthouse runs axe-core inside Chrome. Here every rule is a Rust function over webfold's own
//! document, cascade, accessible-name computation and layout. A rule that needs a fact webfold
//! cannot compute returns `Outcome::Incomplete` with the reason; it never passes by default.
//!
//! One owner per file: `aria.rs` (ARIA rules), `names.rs` (names and labels), `structure.rs`
//! (lists, tables, headings, landmarks, language, document) and `visual.rs` (colour, target size,
//! meta tags, media). Each exports `RULES`.

use super::artifacts::{Accessibility, AxeNode, AxeRuleResult};
use crate::css::Stylesheet;
use crate::dom::Document;
use crate::layout::ElementRect;

pub mod aria;
pub mod names;
pub mod structure;
pub mod visual;

/// What a rule may read.
pub struct AxeCx<'a> {
    pub doc: &'a Document,
    /// The merged author stylesheet (linked, inline and `style` attributes resolve through it).
    pub sheet: &'a Stylesheet,
    /// Element boxes at the emulated viewport. Empty when layout did not run.
    pub rects: &'a [ElementRect],
    pub viewport_width: i64,
    pub viewport_height: i64,
}

/// What a rule decided.
#[derive(Debug, Clone)]
pub enum Outcome {
    /// Nothing on the page for the rule to test.
    NotApplicable,
    Pass,
    /// At least one node breaks the rule.
    Violation(Vec<AxeNode>),
    /// The rule could not decide for these nodes (the explanation says why).
    Incomplete(Vec<AxeNode>),
}

/// One rule: axe's id, impact and tags, and the function that checks it.
pub struct RuleDef {
    pub id: &'static str,
    /// `minor`, `moderate`, `serious` or `critical`, as axe-core 4.11 assigns it.
    pub impact: &'static str,
    pub tags: &'static [&'static str],
    pub check: fn(&AxeCx<'_>) -> Outcome,
}

/// Every rule definition.
pub fn rules() -> Vec<&'static RuleDef> {
    aria::RULES
        .iter()
        .chain(names::RULES)
        .chain(structure::RULES)
        .chain(visual::RULES)
        .collect()
}

/// Run every rule and sort the outcomes into axe's four lists.
pub fn run(cx: &AxeCx<'_>) -> Accessibility {
    let mut out = Accessibility {
        version: "webfold-axe/1".to_string(),
        ..Accessibility::default()
    };
    for rule in rules() {
        match (rule.check)(cx) {
            Outcome::NotApplicable => out.not_applicable.push(rule.id.to_string()),
            Outcome::Pass => out.passes.push(rule.id.to_string()),
            Outcome::Violation(nodes) => out.violations.push(result(rule, nodes)),
            Outcome::Incomplete(nodes) => out.incomplete.push(result(rule, nodes)),
        }
    }
    out
}

fn result(rule: &RuleDef, nodes: Vec<AxeNode>) -> AxeRuleResult {
    AxeRuleResult {
        id: rule.id.to_string(),
        impact: Some(rule.impact),
        tags: rule.tags.to_vec(),
        help: String::new(),
        nodes,
    }
}
