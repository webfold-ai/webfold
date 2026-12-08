//! Protected spans: the parts of a question that must not be split.
//!
//! What it is: a recogniser over one question that finds the spans an extractor has to keep
//! whole — an acronym (`GRPO`, `LoRA`), a quoted string, a hyphenated technical term
//! (`Chain-of-Thought`), a name with its version (`Llama 3.1`, `GPT-4`, `BERT base`) and a known
//! method name (`direct preference optimization`). Every span carries the reason it was
//! protected, so a plan can explain itself.
//!
//! What it guarantees: the spans are non-overlapping and sorted by position; no span starts or
//! ends inside another; a span's surface is exactly the text it covers; every span names one of
//! the five reasons and maps to exactly one [`Origin`]; a word with a single capital letter is
//! never an acronym, so a sentence-initial word such as "Does" is not one; the result is a pure
//! function of the question — the same question always yields the same spans, in the same
//! order.
//!
//! What it deliberately does not do: it does not split the question into concepts, rank them or
//! compile them — the extractors do that and take these spans as their input. It does not know
//! the alias dictionary: the method names here are a local list, and the dictionary replaces that
//! list when it lands. It holds no lexicon of English words, so a proper noun shaped like a
//! capitalised acronym (`McDonald`) is protected as one; that is a false positive, and it is a
//! cheap one, because a protected proper noun is only ever kept whole. It never panics, never
//! slices on a non-char boundary and never touches the network.
//!
//! # Order of the rules
//!
//! The rules overlap, so the spans they produce are resolved by precedence: a quoted string
//! beats everything, a name with its version beats an acronym, an acronym beats a known method
//! name, and a known method name beats a hyphenated term. Where two candidates of the same rank
//! overlap, the longer one wins. The result is a set of spans that never overlap and never split
//! one another.
//!
//! # Negative mutation control
//!
//! The acronym rule is the one that can go wrong silently, so it is pinned by a test: relax
//! [`MIN_UPPERCASE`] from `2` to `1` and the test `a_sentence_initial_capitalised_word_is_not_an_acronym`
//! turns red, because "Does" and "How" become acronyms. Put the constant back and the test is
//! green again.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::search::plan::types::Origin;

/// The reason a span was protected: it is an acronym.
pub const WHY_ACRONYM: &str = "acronym";

/// The reason a span was protected: it is a quoted string.
pub const WHY_QUOTED: &str = "quoted";

/// The reason a span was protected: it is a hyphenated technical term.
pub const WHY_HYPHENATED: &str = "hyphenated";

/// The reason a span was protected: it is a name with its version.
pub const WHY_NAME_VERSION: &str = "name_version";

/// The reason a span was protected: it is a known method name.
pub const WHY_KNOWN_METHOD: &str = "known_method";

/// The number of capital letters a word needs before it counts as an acronym.
///
/// Two capitals are the rule: `GRPO`, `LoRA` and `ReAct` qualify, a plain capitalised word such
/// as "Does" does not. One capital is what a sentence-initial word looks like, so one capital is
/// never enough.
pub const MIN_UPPERCASE: usize = 2;

/// The method names this module protects.
///
/// The list is local: the alias dictionary owns the canonical version of it, and this list is
/// what stands in until the dictionary lands. The names are written without hyphens, so a
/// hyphenated spelling of the same name is protected by the hyphenated rule instead.
pub const KNOWN_METHODS: &[&str] = &[
    "actor critic",
    "bayesian optimization",
    "beam search",
    "best of n",
    "chain of thought",
    "computer vision",
    "context window",
    "contrastive learning",
    "cross attention",
    "cross validation",
    "curriculum learning",
    "direct preference optimization",
    "dropout",
    "federated learning",
    "gradient descent",
    "group relative policy optimization",
    "human feedback",
    "importance sampling",
    "in context learning",
    "knowledge distillation",
    "large language model",
    "large language models",
    "meta learning",
    "mixture of experts",
    "model merging",
    "monte carlo tree search",
    "multi head attention",
    "natural language processing",
    "policy gradient",
    "proximal policy optimization",
    "proximal policy",
    "reinforcement learning",
    "reinforcement learning from human feedback",
    "representation learning",
    "retrieval augmented generation",
    "self attention",
    "self consistency",
    "self supervised learning",
    "semi supervised learning",
    "speculative decoding",
    "stochastic gradient descent",
    "supervised fine tuning",
    "supervised learning",
    "tree of thought",
    "trust region optimization",
    "unsupervised learning",
    "vision language model",
    "zero shot learning",
];

/// The words that a sentence may begin with, which are therefore not names.
///
/// A capitalised word is a name when it names something; these are the ordinary words that only
/// carry a capital because they start a sentence, and a name that follows one of them is a
/// version number in prose, not a model.
const NOT_A_NAME: &[&str] = &[
    "a",
    "about",
    "after",
    "all",
    "an",
    "and",
    "another",
    "any",
    "approach",
    "are",
    "as",
    "at",
    "based",
    "be",
    "been",
    "before",
    "being",
    "between",
    "both",
    "but",
    "by",
    "can",
    "case",
    "cases",
    "chapter",
    "compare",
    "compared",
    "could",
    "data",
    "dataset",
    "definition",
    "do",
    "does",
    "during",
    "each",
    "equation",
    "example",
    "examples",
    "experiment",
    "experiments",
    "figure",
    "first",
    "for",
    "from",
    "have",
    "here",
    "how",
    "in",
    "into",
    "is",
    "it",
    "its",
    "item",
    "items",
    "last",
    "layer",
    "lemma",
    "level",
    "list",
    "method",
    "methods",
    "model",
    "models",
    "next",
    "no",
    "not",
    "of",
    "on",
    "only",
    "or",
    "our",
    "over",
    "paper",
    "papers",
    "part",
    "parts",
    "phase",
    "problem",
    "question",
    "questions",
    "result",
    "results",
    "section",
    "should",
    "show",
    "so",
    "stage",
    "step",
    "steps",
    "such",
    "table",
    "than",
    "that",
    "the",
    "their",
    "then",
    "theorem",
    "there",
    "these",
    "they",
    "this",
    "those",
    "to",
    "unit",
    "use",
    "using",
    "version",
    "versions",
    "was",
    "we",
    "were",
    "what",
    "when",
    "where",
    "which",
    "while",
    "who",
    "why",
    "will",
    "with",
    "would",
    "you",
];

/// The words that name a size of a model, and so can be the version of a name.
const VERSION_VARIANTS: &[&str] = &[
    "base", "huge", "large", "medium", "mini", "nano", "small", "tiny", "turbo", "xl",
];

/// The precedence of each rule. Lower wins.
const RANK_QUOTED: u8 = 0;
const RANK_NAME_VERSION: u8 = 1;
const RANK_ACRONYM: u8 = 2;
const RANK_KNOWN_METHOD: u8 = 3;
const RANK_HYPHENATED: u8 = 4;

/// A span of the question that must be kept whole.
///
/// The offsets are byte offsets into the question, and both of them fall on a character
/// boundary, so `question[span.start..span.end]` is the span's text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtectedSpan {
    /// The offset of the first byte of the span.
    pub start: usize,
    /// The offset just past the last byte of the span.
    pub end: usize,
    /// The text of the span.
    pub surface: String,
    /// Why the span was protected: `acronym`, `quoted`, `hyphenated`, `name_version` or
    /// `known_method`.
    pub why: Cow<'static, str>,
}

impl ProtectedSpan {
    /// The origin this span becomes when it is turned into a concept.
    #[must_use]
    pub fn origin(&self) -> Origin {
        match &*self.why {
            "acronym" => Origin::Acronym,
            "quoted" => Origin::Quoted,
            "hyphenated" => Origin::Hyphenated,
            "name_version" => Origin::NameVersion,
            _ => Origin::KnownMethod,
        }
    }

    /// The length of the span, in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// True when the span covers nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// True when `offset` falls inside the span.
    #[must_use]
    pub fn contains(&self, offset: usize) -> bool {
        self.start <= offset && offset < self.end
    }
}

/// The protected spans of `q`.
///
/// The spans are non-overlapping and sorted by position, and every one of them carries the
/// reason it was protected. The same question always yields the same spans.
#[must_use]
pub fn protected_spans(q: &str) -> Vec<ProtectedSpan> {
    protected_spans_with(q, KNOWN_METHODS)
}

/// The protected spans of `q`, with `methods` as the known method names.
///
/// The built-in list of [`KNOWN_METHODS`] is what [`protected_spans`] uses; a caller that holds
/// its own dictionary — the alias dictionary, once it lands — passes it here instead.
#[must_use]
pub fn protected_spans_with(q: &str, methods: &[&str]) -> Vec<ProtectedSpan> {
    let mut candidates = Vec::new();
    candidates.extend(quoted_spans(q));
    candidates.extend(name_version_spans(q));
    candidates.extend(acronym_spans(q));
    candidates.extend(known_method_spans(q, methods));
    candidates.extend(hyphenated_spans(q));
    resolve(candidates, q)
}

/// True when `offset` falls inside one of the spans.
///
/// An extractor asks this of every token it is about to split, so a protected span is never
/// broken into pieces.
#[must_use]
pub fn is_protected(spans: &[ProtectedSpan], offset: usize) -> bool {
    spans.iter().any(|span| span.contains(offset))
}

/// A byte range in the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Range {
    start: usize,
    end: usize,
}

impl Range {
    /// The length of the range, in bytes.
    fn len(self) -> usize {
        self.end.saturating_sub(self.start)
    }
}

/// A span a rule found, with the rule that found it.
#[derive(Debug, Clone, Copy)]
struct Candidate {
    range: Range,
    why: &'static str,
    rank: u8,
}

/// Resolves the candidates the rules produced into spans that never overlap.
///
/// The candidates are taken in precedence order, and a candidate that overlaps one already
/// taken is dropped. The result is sorted by position.
fn resolve(candidates: Vec<Candidate>, text: &str) -> Vec<ProtectedSpan> {
    let mut ordered = candidates;
    ordered.sort_by(|left, right| {
        left.rank
            .cmp(&right.rank)
            .then(right.range.len().cmp(&left.range.len()))
            .then(left.range.start.cmp(&right.range.start))
    });

    let mut taken: Vec<Range> = Vec::new();
    let mut spans: Vec<ProtectedSpan> = Vec::new();
    for candidate in ordered {
        if candidate.range.len() == 0 {
            continue;
        }
        if taken.iter().any(|kept| overlaps(*kept, candidate.range)) {
            continue;
        }
        taken.push(candidate.range);
        spans.push(ProtectedSpan {
            start: candidate.range.start,
            end: candidate.range.end,
            surface: text[candidate.range.start..candidate.range.end].to_owned(),
            why: Cow::Borrowed(candidate.why),
        });
    }
    spans.sort_by_key(|span| span.start);
    spans
}

/// True when two ranges share a byte.
fn overlaps(left: Range, right: Range) -> bool {
    left.start < right.end && right.start < left.end
}

/// The spans that lie between a pair of quotes.
///
/// The quotes themselves are not part of the span: the text they hold is what must not be split.
/// A quote that is never closed protects nothing, and a pair that holds no letter or digit
/// protects nothing either.
fn quoted_spans(text: &str) -> Vec<Candidate> {
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < text.len() {
        let Some(open) = text[index..].chars().next() else {
            break;
        };
        let close = match open {
            '"' => '"',
            '\u{201C}' => '\u{201D}',
            _ => {
                index += open.len_utf8();
                continue;
            }
        };

        let Some(offset) = text[index + open.len_utf8()..].find(close) else {
            index += open.len_utf8();
            continue;
        };
        let closing = index + open.len_utf8() + offset;
        let inner = Range {
            start: index + open.len_utf8(),
            end: closing,
        };
        let trimmed = trim(text, inner);
        if trimmed.len() > 0
            && text[trimmed.start..trimmed.end]
                .chars()
                .any(char::is_alphanumeric)
        {
            out.push(Candidate {
                range: trimmed,
                why: WHY_QUOTED,
                rank: RANK_QUOTED,
            });
        }
        index = closing + close.len_utf8();
    }
    out
}

/// The spans that are a name with its version.
///
/// A name is a capitalised word that is not an ordinary word of a sentence, and a version is a
/// number (`GPT-4`, `Llama 3.1`) or the size of a model (`BERT base`). The two are joined by a
/// hyphen or by a space, and nothing may come between them.
fn name_version_spans(text: &str) -> Vec<Candidate> {
    let mut out = Vec::new();
    for word in words(text) {
        let name = &text[word.start..word.end];
        if !is_name_shape(name) {
            continue;
        }

        // A hyphen binds the version to the name: "GPT-4".
        if text[word.end..].starts_with('-') {
            if let Some(version) = version_at(text, word.end + 1) {
                out.push(Candidate {
                    range: Range {
                        start: word.start,
                        end: version.end,
                    },
                    why: WHY_NAME_VERSION,
                    rank: RANK_NAME_VERSION,
                });
                continue;
            }
        }

        // A space separates them: "Llama 3.1", "BERT base".
        let after = skip_whitespace(text, word.end);
        if after == word.end {
            continue;
        }
        if let Some(version) = version_at(text, after) {
            out.push(Candidate {
                range: Range {
                    start: word.start,
                    end: version.end,
                },
                why: WHY_NAME_VERSION,
                rank: RANK_NAME_VERSION,
            });
        }
    }
    out
}

/// The spans that are acronyms.
///
/// A word is an acronym when it carries at least [`MIN_UPPERCASE`] capital letters. A word
/// with one capital is a word that happens to be capitalised, and a sentence-initial word
/// always looks like that.
fn acronym_spans(text: &str) -> Vec<Candidate> {
    let mut out = Vec::new();
    for word in words(text) {
        let candidate = &text[word.start..word.end];
        if is_acronym_shape(candidate) {
            out.push(Candidate {
                range: word,
                why: WHY_ACRONYM,
                rank: RANK_ACRONYM,
            });
        }
    }
    out
}

/// The spans that are known method names.
fn known_method_spans(text: &str, methods: &[&str]) -> Vec<Candidate> {
    let mut out = Vec::new();
    for method in methods {
        for range in find_phrases(text, method) {
            out.push(Candidate {
                range,
                why: WHY_KNOWN_METHOD,
                rank: RANK_KNOWN_METHOD,
            });
        }
    }
    out
}

/// The spans that are hyphenated technical terms.
///
/// A term is a run of words joined by hyphens, with a letter or a digit on both sides of every
/// hyphen. A run of numbers joined by hyphens is a date or a range, not a term, and is left
/// alone.
fn hyphenated_spans(text: &str) -> Vec<Candidate> {
    let mut out = Vec::new();
    for (index, c) in text.char_indices() {
        if !c.is_alphanumeric() {
            continue;
        }
        // The run has to start here: a run that starts in the middle of a word is part of it.
        if let Some(previous) = text[..index].chars().next_back() {
            if previous.is_alphanumeric() || previous == '-' {
                continue;
            }
        }
        let range = hyphen_run(text, index);
        if range.start != index || range.len() == 0 {
            continue;
        }
        let term = &text[range.start..range.end];
        if !has_internal_hyphen(term) || all_numeric_parts(term) {
            continue;
        }
        out.push(Candidate {
            range,
            why: WHY_HYPHENATED,
            rank: RANK_HYPHENATED,
        });
    }
    out
}

/// True when a word carries enough capital letters to be an acronym.
fn is_acronym_shape(word: &str) -> bool {
    let mut letters = 0usize;
    let mut capitals = 0usize;
    for c in word.chars() {
        if !c.is_alphabetic() {
            continue;
        }
        letters += 1;
        if c.is_uppercase() {
            capitals += 1;
        }
    }
    letters >= 2 && capitals >= MIN_UPPERCASE
}

/// True when a word is a name: capitalised, and not an ordinary word of a sentence.
fn is_name_shape(word: &str) -> bool {
    let Some(first) = word.chars().next() else {
        return false;
    };
    if !first.is_uppercase() || word.chars().count() < 2 {
        return false;
    }
    let lower = word.to_lowercase();
    !NOT_A_NAME.contains(&lower.as_str())
}

/// The version that starts at `from`, when there is one.
fn version_at(text: &str, from: usize) -> Option<Range> {
    let mut end = from;
    for (offset, c) in text[from..].char_indices() {
        if c.is_alphanumeric() || c == '.' {
            end = from + offset + c.len_utf8();
        } else {
            break;
        }
    }
    // A sentence's full stop does not belong to the version.
    while end > from && text[..end].ends_with('.') {
        end -= 1;
    }
    if end == from {
        return None;
    }
    let token = &text[from..end];
    if is_numeric_version(token) || is_variant_word(token) {
        Some(Range { start: from, end })
    } else {
        None
    }
}

/// True when a token is a version number: `4`, `3.1`, `v2`, `2.0.1`.
fn is_numeric_version(token: &str) -> bool {
    let mut parts = token.split('.');
    let Some(first) = parts.next() else {
        return false;
    };
    let digits = first
        .strip_prefix('v')
        .or_else(|| first.strip_prefix('V'))
        .unwrap_or(first);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    parts.all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// True when a token names the size of a model: `base`, `large`, `xl`.
fn is_variant_word(token: &str) -> bool {
    if token.is_empty() || !token.chars().all(char::is_alphabetic) {
        return false;
    }
    VERSION_VARIANTS.contains(&token.to_lowercase().as_str())
}

/// True when a term holds a hyphen with a word on both sides of it.
fn has_internal_hyphen(term: &str) -> bool {
    let chars: Vec<char> = term.chars().collect();
    for index in 1..chars.len().saturating_sub(1) {
        if chars[index] == '-'
            && chars[index - 1].is_alphanumeric()
            && chars[index + 1].is_alphanumeric()
        {
            return true;
        }
    }
    false
}

/// True when every part of a hyphenated term is a number: `2024-01-01`, `3-10`.
fn all_numeric_parts(term: &str) -> bool {
    term.split('-')
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// The maximal run of word characters starting at `from`.
fn hyphen_run(text: &str, from: usize) -> Range {
    let mut end = from;
    for (offset, c) in text[from..].char_indices() {
        if !c.is_alphanumeric() && c != '-' {
            break;
        }
        end = from + offset + c.len_utf8();
    }
    Range { start: from, end }
}

/// The maximal runs of word characters in the text.
///
/// A word is a run of letters and digits; punctuation, spaces and hyphens end it.
fn words(text: &str) -> Vec<Range> {
    let mut out = Vec::new();
    let mut index = 0usize;
    while index < text.len() {
        let Some(c) = text[index..].chars().next() else {
            break;
        };
        if !c.is_alphanumeric() {
            index += c.len_utf8();
            continue;
        }
        let mut end = index;
        for (offset, ch) in text[index..].char_indices() {
            if !ch.is_alphanumeric() {
                break;
            }
            end = index + offset + ch.len_utf8();
        }
        out.push(Range { start: index, end });
        index = end;
    }
    out
}

/// The offset just past the whitespace that follows `from`.
fn skip_whitespace(text: &str, from: usize) -> usize {
    let mut index = from;
    while index < text.len() {
        let Some(c) = text[index..].chars().next() else {
            break;
        };
        if !c.is_whitespace() {
            break;
        }
        index += c.len_utf8();
    }
    index
}

/// A range with the whitespace at both of its ends taken off.
fn trim(text: &str, range: Range) -> Range {
    let mut start = range.start;
    let mut end = range.end;
    while start < end {
        let Some(c) = text[start..].chars().next() else {
            break;
        };
        if !c.is_whitespace() {
            break;
        }
        start += c.len_utf8();
    }
    while end > start {
        let Some(c) = text[..end].chars().next_back() else {
            break;
        };
        if !c.is_whitespace() {
            break;
        }
        end -= c.len_utf8();
    }
    Range { start, end }
}

/// The ranges of `phrase` in `text`, when the phrase is there as whole words.
///
/// The match ignores case and needs the words of the phrase to be separated by whitespace, so
/// "self attention" does not match inside "self-attention".
fn find_phrases(text: &str, phrase: &str) -> Vec<Range> {
    let parts: Vec<&str> = phrase.split(' ').filter(|part| !part.is_empty()).collect();
    let mut out = Vec::new();
    if parts.is_empty() {
        return out;
    }
    let word_spans = words(text);
    for index in 0..word_spans.len() {
        let first = &text[word_spans[index].start..word_spans[index].end];
        if !first.eq_ignore_ascii_case(parts[0]) {
            continue;
        }
        let mut cursor = index;
        let mut matched = true;
        for part in &parts[1..] {
            cursor += 1;
            let Some(next) = word_spans.get(cursor) else {
                matched = false;
                break;
            };
            let gap = &text[word_spans[cursor - 1].end..next.start];
            if gap.is_empty() || !gap.chars().all(char::is_whitespace) {
                matched = false;
                break;
            }
            let candidate = &text[next.start..next.end];
            if !candidate.eq_ignore_ascii_case(part) {
                matched = false;
                break;
            }
        }
        if matched {
            out.push(Range {
                start: word_spans[index].start,
                end: word_spans[cursor].end,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The question the plan names.
    const QUESTION: &str = "How does GRPO improve reward normalization in Llama 3.1 compared to \
                           \"named entity recognition\" and Chain-of-Thought?";

    /// The spans of `question` with the given reason.
    fn spans_with(question: &str, why: &str) -> Vec<String> {
        protected_spans(question)
            .into_iter()
            .filter(|span| span.why == why)
            .map(|span| span.surface)
            .collect()
    }

    /// The surfaces of every span of `question`.
    fn surfaces(question: &str) -> Vec<String> {
        protected_spans(question)
            .into_iter()
            .map(|span| span.surface)
            .collect()
    }

    #[test]
    fn the_plan_sentence_yields_all_four_kinds() {
        let spans = protected_spans(QUESTION);
        let kinds: Vec<&str> = spans.iter().map(|span| span.why.as_ref()).collect();
        assert!(kinds.contains(&WHY_ACRONYM), "{kinds:?}");
        assert!(kinds.contains(&WHY_QUOTED), "{kinds:?}");
        assert!(kinds.contains(&WHY_HYPHENATED), "{kinds:?}");
        assert!(kinds.contains(&WHY_NAME_VERSION), "{kinds:?}");

        assert_eq!(spans_with(QUESTION, WHY_ACRONYM), vec!["GRPO"]);
        assert_eq!(
            spans_with(QUESTION, WHY_QUOTED),
            vec!["named entity recognition"]
        );
        assert_eq!(
            spans_with(QUESTION, WHY_HYPHENATED),
            vec!["Chain-of-Thought"]
        );
        assert_eq!(spans_with(QUESTION, WHY_NAME_VERSION), vec!["Llama 3.1"]);
    }

    #[test]
    fn a_sentence_initial_capitalised_word_is_not_an_acronym() {
        for question in [
            "Does GRPO improve reward normalization?",
            "How does GRPO work?",
            "What is LoRA?",
            "Reward normalization matters. GRPO helps.",
        ] {
            let acronyms = spans_with(question, WHY_ACRONYM);
            assert!(
                acronyms
                    .iter()
                    .all(|span| span.chars().filter(|c| c.is_uppercase()).count() >= 2),
                "{question}: {acronyms:?}"
            );
            assert!(!acronyms.contains(&"Does".to_owned()), "{question}");
            assert!(!acronyms.contains(&"How".to_owned()), "{question}");
            assert!(!acronyms.contains(&"What".to_owned()), "{question}");
            assert!(!acronyms.contains(&"Reward".to_owned()), "{question}");
        }
        // The word that starts the sentence is not protected, but the acronym in it is.
        assert_eq!(spans_with("Does GRPO work?", WHY_ACRONYM), vec!["GRPO"]);
        assert!(surfaces("Does GRPO work?")
            .iter()
            .all(|span| span != "Does"));
    }

    #[test]
    fn a_word_needs_two_capitals_to_be_an_acronym() {
        assert!(is_acronym_shape("GRPO"));
        assert!(is_acronym_shape("LoRA"));
        assert!(is_acronym_shape("ReAct"));
        assert!(is_acronym_shape("GPT4"));
        assert!(!is_acronym_shape("Does"));
        assert!(!is_acronym_shape("Reward"));
        assert!(!is_acronym_shape("A"));
        assert!(!is_acronym_shape("4"));
    }

    #[test]
    fn the_spans_never_overlap_and_never_split_a_span() {
        let spans = protected_spans(QUESTION);
        assert_eq!(spans.len(), 4);
        for pair in spans.windows(2) {
            assert!(pair[0].end <= pair[1].start, "{pair:?}");
        }
        for span in &spans {
            assert_eq!(&QUESTION[span.start..span.end], span.surface);
            assert!(!span.is_empty());
        }
        // Every span is inside the question and lands on a character boundary.
        for span in &spans {
            assert!(span.end <= QUESTION.len());
            assert!(QUESTION.is_char_boundary(span.start));
            assert!(QUESTION.is_char_boundary(span.end));
        }
    }

    #[test]
    fn a_quoted_phrase_is_one_span() {
        let spans = protected_spans("the \"named entity recognition\" approach");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].surface, "named entity recognition");
        assert_eq!(spans[0].why, WHY_QUOTED);
        // The quotes are not part of the span, but the text they hold is.
        assert_eq!(spans[0].start, 5);
        assert_eq!(spans[0].end, 29);
    }

    #[test]
    fn a_hyphenated_term_is_one_span() {
        for (question, term) in [
            ("Chain-of-Thought prompting", "Chain-of-Thought"),
            ("a multi-agent system", "multi-agent"),
            ("state-of-the-art results", "state-of-the-art"),
            ("fine-tuning the model", "fine-tuning"),
        ] {
            let spans = protected_spans(question);
            assert_eq!(spans.len(), 1, "{question}: {spans:?}");
            assert_eq!(spans[0].surface, term);
            assert_eq!(spans[0].why, WHY_HYPHENATED);
        }
    }

    #[test]
    fn a_name_and_a_version_are_one_span() {
        for (question, pair) in [
            ("Llama 3.1 is better", "Llama 3.1"),
            ("GPT-4 is better", "GPT-4"),
            ("BERT base is better", "BERT base"),
            ("Llama-3.1 is better", "Llama-3.1"),
            ("Llama 2 70B is better", "Llama 2"),
        ] {
            let spans = protected_spans(question);
            assert_eq!(spans.len(), 1, "{question}: {spans:?}");
            assert_eq!(spans[0].surface, pair);
            assert_eq!(spans[0].why, WHY_NAME_VERSION);
        }
    }

    #[test]
    fn a_known_method_is_one_span() {
        let spans = protected_spans("how does direct preference optimization compare?");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].surface, "direct preference optimization");
        assert_eq!(spans[0].why, WHY_KNOWN_METHOD);
        // The case of the method does not matter, and the words have to be whole words.
        assert_eq!(
            spans_with("Direct Preference Optimization", WHY_KNOWN_METHOD),
            vec!["Direct Preference Optimization"]
        );
        assert!(spans_with("direct-preference-optimization", WHY_KNOWN_METHOD).is_empty());
    }

    #[test]
    fn the_caller_can_pass_its_own_method_names() {
        let spans = protected_spans_with("the reward hacking problem", &["reward hacking"]);
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].surface, "reward hacking");
        assert_eq!(spans[0].why, WHY_KNOWN_METHOD);
        // The built-in list does not know it.
        assert!(protected_spans("the reward hacking problem").is_empty());
    }

    #[test]
    fn an_unmatched_quote_protects_nothing() {
        assert!(protected_spans("the \"named entity recognition").is_empty());
        assert!(protected_spans("the \"named entity recognition\" approach").len() == 1);
        // A pair that holds no word protects nothing.
        assert!(protected_spans("the \"  \" approach").is_empty());
    }

    #[test]
    fn a_numeric_range_is_not_a_hyphenated_term() {
        for question in [
            "published 2024-01-01 in the archive",
            "the 3-10 range of the metric",
        ] {
            assert!(protected_spans(question).is_empty(), "{question}");
        }
    }

    #[test]
    fn a_possessive_does_not_break_a_name_and_a_version() {
        let spans = protected_spans("Llama 3.1's reward model");
        assert_eq!(spans.len(), 1);
        assert_eq!(spans[0].surface, "Llama 3.1");
        assert_eq!(spans[0].why, WHY_NAME_VERSION);
    }

    #[test]
    fn an_ordinary_word_is_not_a_name_with_a_version() {
        // A word that only starts a sentence is not a name, so the number after it is a number.
        for question in [
            "Models 3.1 are released",
            "Section 3 of the paper",
            "Figure 1 shows the result",
        ] {
            assert!(
                spans_with(question, WHY_NAME_VERSION).is_empty(),
                "{question}"
            );
        }
    }

    #[test]
    fn the_offsets_are_char_boundaries_in_any_script() {
        let question = "Как работает GRPO в Llama 3.1? 🦀";
        let spans = protected_spans(question);
        assert!(!spans.is_empty());
        for span in &spans {
            assert!(question.is_char_boundary(span.start));
            assert!(question.is_char_boundary(span.end));
            assert_eq!(&question[span.start..span.end], span.surface);
        }
        assert!(spans_with(question, WHY_ACRONYM).contains(&"GRPO".to_owned()));
    }

    #[test]
    fn an_empty_question_has_no_spans() {
        assert!(protected_spans("").is_empty());
        assert!(protected_spans("   ").is_empty());
    }

    #[test]
    fn every_span_carries_a_reason_and_an_origin() {
        let spans = protected_spans(QUESTION);
        for span in &spans {
            let why = span.why.as_ref();
            assert!(
                [
                    WHY_ACRONYM,
                    WHY_QUOTED,
                    WHY_HYPHENATED,
                    WHY_NAME_VERSION,
                    WHY_KNOWN_METHOD
                ]
                .contains(&why),
                "{why}"
            );
            let origin = span.origin();
            assert_ne!(origin, Origin::Llm);
            assert_eq!(origin == Origin::Acronym, why == WHY_ACRONYM);
            assert_eq!(origin == Origin::Quoted, why == WHY_QUOTED);
            assert_eq!(origin == Origin::Hyphenated, why == WHY_HYPHENATED);
            assert_eq!(origin == Origin::NameVersion, why == WHY_NAME_VERSION);
            assert_eq!(origin == Origin::KnownMethod, why == WHY_KNOWN_METHOD);
        }
    }

    #[test]
    fn the_result_is_deterministic() {
        assert_eq!(protected_spans(QUESTION), protected_spans(QUESTION));
        assert_eq!(surfaces(QUESTION), surfaces(QUESTION));
    }

    #[test]
    fn a_protected_offset_is_inside_a_span() {
        let spans = protected_spans(QUESTION);
        let at = spans[0].start;
        assert!(is_protected(&spans, at));
        assert!(!is_protected(&spans, 0));
        assert!(spans[0].contains(at));
    }
}
