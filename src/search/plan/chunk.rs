//! The linguistic chunker: the concepts of a question, found by rules rather
//! than by scoring.
//!
//! What it is: a rule-based noun-phrase chunker. It walks the question and
//! cuts it into noun phrases, using a verb list and a conjunction list as the
//! boundaries. Where RAKE scores phrases by how much they overlap other
//! phrases, the chunker asks a different question: which words belong to the
//! same thing?
//!
//! What it guarantees: a protected span is never split. A question in a
//! language other than English yields nothing, because the verb list and the
//! boundaries are English.
//!
//! What it deliberately does not do: it does not score, and it does not
//! compare against RAKE. The two extractors are two arms of the experiment,
//! and the planner is what chooses between them.

use super::alias::AliasDict;
use super::protect::ProtectedSpan;
use super::rake::{tokenize, Token};
use super::types::{Concept, Lang, Origin};

/// Words that end a noun phrase: a verb, an adverb of manner, or a
/// conjunction that starts a new phrase.
const BOUNDARY: &[&str] = &[
    "achieve",
    "achieves",
    "improve",
    "improves",
    "allow",
    "allows",
    "apply",
    "applies",
    "compare",
    "compares",
    "consider",
    "considers",
    "define",
    "defines",
    "deliver",
    "delivers",
    "describe",
    "describes",
    "design",
    "designs",
    "develop",
    "develops",
    "enable",
    "enables",
    "ensure",
    "ensures",
    "evaluate",
    "evaluates",
    "examine",
    "examines",
    "explore",
    "explores",
    "extend",
    "extends",
    "give",
    "gives",
    "include",
    "includes",
    "introduce",
    "introduces",
    "make",
    "makes",
    "measure",
    "measures",
    "obtain",
    "obtains",
    "present",
    "presents",
    "produce",
    "produces",
    "propose",
    "proposes",
    "provide",
    "provides",
    "report",
    "reports",
    "require",
    "requires",
    "show",
    "shows",
    "solve",
    "solves",
    "support",
    "supports",
    "take",
    "takes",
    "test",
    "tests",
    "train",
    "trains",
    "treat",
    "treats",
    "achieves",
    "improve",
    "improves",
    "allow",
    "allows",
    "apply",
    "applies",
    "compare",
    "compares",
    "consider",
    "considers",
    "define",
    "defines",
    "deliver",
    "delivers",
    "describe",
    "describes",
    "design",
    "designs",
    "develop",
    "develops",
    "enable",
    "enables",
    "ensure",
    "ensures",
    "evaluate",
    "evaluates",
    "examine",
    "examines",
    "explore",
    "explores",
    "extend",
    "extends",
    "give",
    "gives",
    "include",
    "includes",
    "introduce",
    "introduces",
    "make",
    "makes",
    "measure",
    "measures",
    "obtain",
    "obtains",
    "present",
    "presents",
    "produce",
    "produces",
    "propose",
    "proposes",
    "provide",
    "provides",
    "report",
    "reports",
    "require",
    "requires",
    "show",
    "shows",
    "solve",
    "solves",
    "support",
    "supports",
    "take",
    "takes",
    "test",
    "tests",
    "train",
    "trains",
    "treat",
    "treats",
    "adopt",
    "allow",
    "apply",
    "ask",
    "become",
    "bring",
    "build",
    "call",
    "choose",
    "compare",
    "consider",
    "contain",
    "create",
    "define",
    "deliver",
    "demonstrate",
    "derive",
    "describe",
    "design",
    "develop",
    "discuss",
    "enable",
    "ensure",
    "evaluate",
    "examine",
    "explain",
    "explore",
    "extend",
    "fail",
    "find",
    "give",
    "handle",
    "have",
    "improve",
    "include",
    "increase",
    "introduce",
    "investigate",
    "lead",
    "learn",
    "look",
    "make",
    "measure",
    "mention",
    "need",
    "obtain",
    "offer",
    "perform",
    "present",
    "produce",
    "propose",
    "provide",
    "reach",
    "receive",
    "reduce",
    "report",
    "require",
    "result",
    "run",
    "scale",
    "see",
    "set",
    "show",
    "solve",
    "start",
    "study",
    "support",
    "take",
    "teach",
    "tell",
    "test",
    "train",
    "treat",
    "understand",
    "use",
    "vary",
    "want",
    "work",
];

/// Words that begin a new phrase.
const CONJUNCTION: &[&str] = &["and", "but", "or", "nor", "yet", "so", "while", "whereas"];

/// A chunk: a run of words that belong together.
#[derive(Debug, Clone)]
struct Chunk {
    start: usize,
    end: usize,
    words: Vec<String>,
}

/// The chunks of `q`.
fn chunks(tokens: &[Token]) -> Vec<Chunk> {
    let mut out: Vec<Chunk> = Vec::new();
    let mut current: Vec<usize> = Vec::new();

    let flush = |current: &mut Vec<usize>, tokens: &[Token], out: &mut Vec<Chunk>| {
        if current.is_empty() {
            return;
        }
        out.push(Chunk {
            start: tokens[current[0]].start,
            end: tokens[current[current.len() - 1]].end,
            words: current.iter().map(|i| tokens[*i].text.clone()).collect(),
        });
        current.clear();
    };

    for (index, token) in tokens.iter().enumerate() {
        let is_boundary = BOUNDARY.contains(&token.text.as_str());
        let is_conjunction = CONJUNCTION.contains(&token.text.as_str());
        if token.is_stop || is_boundary || is_conjunction {
            // A stopword inside a phrase ends it; a verb ends it; a conjunction
            // ends it and is itself dropped.
            if is_conjunction {
                flush(&mut current, tokens, &mut out);
                continue;
            }
            if token.is_stop && !current.is_empty() {
                // A determiner or a preposition before the phrase's words is part
                // of the phrase; anything else closes it.
                if matches!(
                    token.text.as_str(),
                    "the"
                        | "a"
                        | "an"
                        | "of"
                        | "for"
                        | "in"
                        | "on"
                        | "with"
                        | "to"
                        | "from"
                        | "by"
                        | "at"
                        | "as"
                        | "into"
                        | "over"
                        | "under"
                ) {
                    flush(&mut current, tokens, &mut out);
                } else {
                    flush(&mut current, tokens, &mut out);
                }
            }
            continue;
        }
        current.push(index);
    }
    flush(&mut current, tokens, &mut out);
    out
}

/// The concepts of `q`, by the rule-based chunker.
#[must_use]
pub fn concepts(q: &str, lang: Lang, protected: &[ProtectedSpan]) -> Vec<Concept> {
    if lang != Lang::En {
        return Vec::new();
    }
    let tokens = tokenize(q, protected);
    let found = chunks(&tokens);
    if found.is_empty() {
        return Vec::new();
    }
    let dict = AliasDict::v1();
    let mut out: Vec<Concept> = Vec::new();
    let mut seen: Vec<String> = Vec::new();

    // The protected spans come first and always: an acronym, a quoted phrase, a
    // hyphenated term, a name and version and a known method are concepts
    // whatever the boundaries say.
    for span in protected {
        let key = span.surface.to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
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

    for chunk in &found {
        let surface = q[chunk.start..chunk.end].trim().to_owned();
        if surface.is_empty() {
            continue;
        }
        let key = surface.to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let alternatives: Vec<String> = dict
            .alternatives(&surface)
            .into_iter()
            .filter(|a| !a.eq_ignore_ascii_case(&surface))
            .take(4)
            .collect();
        // A longer phrase carries more of the question than a short one.
        let weight = (chunk.words.len() as f32 / 8.0).min(1.0);
        out.push(Concept {
            id: out.len() as u8,
            surface,
            alternatives,
            required: false,
            weight,
            protected: false,
            origin: Origin::Chunk,
        });
        if out.len() >= 16 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::plan::protect::protected_spans;

    #[test]
    fn a_verb_ends_a_phrase() {
        let q = "Which paper from Nvidia improves upon GRPO by decoupling the normalization of individual reward components?";
        let spans = protected_spans(q);
        let concepts = concepts(q, Lang::En, &spans);
        let surfaces: Vec<&str> = concepts.iter().map(|c| c.surface.as_str()).collect();
        assert!(
            !surfaces.iter().any(|s| s.contains("improves")),
            "the verb stayed inside a phrase: {surfaces:?}"
        );
        assert!(
            concepts.iter().any(|c| c.surface.contains("decoupling")),
            "no decoupling concept in {surfaces:?}"
        );
    }

    #[test]
    fn a_protected_span_is_never_split() {
        let q = "How does Llama 3.1 compare with GRPO?";
        let spans = protected_spans(q);
        let concepts = concepts(q, Lang::En, &spans);
        let surfaces: Vec<&str> = concepts.iter().map(|c| c.surface.as_str()).collect();
        assert!(
            surfaces.iter().any(|s| s.contains("Llama 3.1")),
            "the name and version was split: {surfaces:?}"
        );
    }

    #[test]
    fn a_non_english_question_yields_nothing() {
        let q = "Welche Papiere nutzen GRPO?";
        let spans = protected_spans(q);
        assert!(concepts(q, Lang::De, &spans).is_empty());
    }
}
