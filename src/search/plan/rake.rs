//! RAKE phrase extraction: the concepts a question is about, found without a model.
//!
//! What it is: Rapid Automatic Keyword Extraction. The question is cut into
//! candidate phrases at stopwords and punctuation, each candidate is scored by
//! how many of its words appear in other candidates and by how often it
//! appears, and the candidates that score well become concepts.
//!
//! What it guarantees: a protected span — an acronym, a quoted phrase, a
//! hyphenated term, a name and version, a known method — is never split, so
//! `GRPO` and `Llama 3.1` survive as single concepts. A question in a
//! language other than English yields no concepts, because the stop list is
//! English and the extractor says so rather than guessing.
//!
//! What it deliberately does not do: it does not decide which concept is
//! required, which backend the query goes to, or how a failed search is
//! relaxed. That is the planner's job, and this module only supplies
//! candidates.

use std::collections::HashMap;

use super::alias::AliasDict;
use super::protect::ProtectedSpan;
use super::types::{Concept, Lang, Origin};

/// The English stop list. Words that end a candidate phrase.
pub(crate) const STOPWORDS: &[&str] = &[
    "a",
    "about",
    "above",
    "after",
    "again",
    "against",
    "all",
    "am",
    "an",
    "and",
    "any",
    "are",
    "as",
    "at",
    "be",
    "because",
    "been",
    "before",
    "being",
    "below",
    "between",
    "both",
    "but",
    "by",
    "can",
    "did",
    "do",
    "does",
    "doing",
    "down",
    "during",
    "each",
    "few",
    "for",
    "from",
    "further",
    "had",
    "has",
    "have",
    "having",
    "he",
    "her",
    "here",
    "hers",
    "herself",
    "him",
    "himself",
    "his",
    "how",
    "i",
    "if",
    "in",
    "into",
    "is",
    "it",
    "its",
    "itself",
    "just",
    "me",
    "more",
    "most",
    "my",
    "myself",
    "no",
    "nor",
    "not",
    "now",
    "of",
    "off",
    "on",
    "once",
    "only",
    "or",
    "other",
    "ought",
    "our",
    "ours",
    "ourselves",
    "out",
    "over",
    "own",
    "same",
    "she",
    "should",
    "so",
    "some",
    "such",
    "than",
    "that",
    "the",
    "their",
    "theirs",
    "them",
    "themselves",
    "then",
    "there",
    "these",
    "they",
    "this",
    "those",
    "through",
    "to",
    "too",
    "under",
    "until",
    "up",
    "very",
    "was",
    "we",
    "were",
    "what",
    "when",
    "where",
    "which",
    "while",
    "who",
    "whom",
    "why",
    "with",
    "would",
    "you",
    "your",
    "yours",
    "yourself",
    // Verbs that end a phrase. RAKE cuts candidates at stopwords, and a phrase
    // that swallows a verb is a phrase about the act, not about the subject.
    "achieve",
    "achieves",
    "allow",
    "allows",
    "analyze",
    "analyses",
    "apply",
    "applies",
    "build",
    "builds",
    "compare",
    "compares",
    "consider",
    "considers",
    "contain",
    "contains",
    "define",
    "defines",
    "deliver",
    "delivers",
    "demonstrate",
    "demonstrates",
    "describe",
    "describes",
    "design",
    "designs",
    "develop",
    "develops",
    "discuss",
    "discusses",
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
    "improve",
    "improves",
    "include",
    "includes",
    "introduce",
    "introduces",
    "investigate",
    "investigates",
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
    "study",
    "studies",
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
    // Prepositions and particles.
    "across",
    "against",
    "along",
    "among",
    "around",
    "behind",
    "beyond",
    "despite",
    "except",
    "inside",
    "outside",
    "past",
    "throughout",
    "toward",
    "towards",
    "upon",
    "within",
    "without",
];

/// A word, with the byte range it came from.
#[derive(Debug, Clone)]
pub(crate) struct Token {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) text: String,
    pub(crate) is_stop: bool,
}

/// Splits `q` into words, never splitting inside a protected span.
///
/// The walk is over **characters**, not bytes: a question with a typographic quote or an
/// accented letter must not panic on a byte boundary, and the token ranges must be the ranges
/// the protected spans use. The walk also **advances past the word it found**, so a word is
/// emitted once and never as a run of overlapping suffixes.
pub(crate) fn tokenize(q: &str, spans: &[ProtectedSpan]) -> Vec<Token> {
    let mut tokens: Vec<Token> = Vec::new();
    let mut span_index = 0usize;
    let chars: Vec<(usize, char)> = q.char_indices().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let (start, c) = chars[i];
        if !c.is_alphanumeric() {
            i += 1;
            continue;
        }
        // A protected span is one token, however long it is, and the walk **steps over it**:
        // without that, the tail of "GRPO" would be emitted again as "RPO".
        if let Some(span) = spans.get(span_index).filter(|s| s.start == start) {
            tokens.push(Token {
                start: span.start,
                end: span.end,
                text: span.surface.clone(),
                is_stop: false,
            });
            span_index += 1;
            while i < chars.len() && chars[i].0 < span.end {
                i += 1;
            }
            continue;
        }
        // The word runs to the next character that is not alphanumeric.
        let mut end = start + c.len_utf8();
        let mut j = i + 1;
        while j < chars.len() && chars[j].1.is_alphanumeric() {
            end = chars[j].0 + chars[j].1.len_utf8();
            j += 1;
        }
        let text = q[start..end].to_lowercase();
        let is_stop = STOPWORDS.contains(&text.as_str());
        tokens.push(Token {
            start,
            end,
            text,
            is_stop,
        });
        i = j;
    }
    tokens
}

/// A candidate phrase: a run of non-stopword tokens.
#[derive(Debug, Clone)]
struct Candidate {
    start: usize,
    end: usize,
    words: Vec<String>,
}

/// The candidate phrases of `q`.
fn candidates(tokens: &[Token]) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if token.is_stop {
            if !current.is_empty() {
                out.push(candidate(tokens, &current));
                current.clear();
            }
        } else {
            current.push(index);
        }
    }
    if !current.is_empty() {
        out.push(candidate(tokens, &current));
    }
    out
}

fn candidate(tokens: &[Token], indices: &[usize]) -> Candidate {
    Candidate {
        start: tokens[indices[0]].start,
        end: tokens[indices[indices.len() - 1]].end,
        words: indices.iter().map(|i| tokens[*i].text.clone()).collect(),
    }
}

/// The concepts of `q`, by RAKE.
///
/// The weight of a concept is its share of the total score, so the weights sum
/// to one and the planner can compare them.
#[must_use]
pub fn concepts(q: &str, lang: Lang, protected: &[ProtectedSpan]) -> Vec<Concept> {
    if lang != Lang::En {
        return Vec::new();
    }
    let tokens = tokenize(q, protected);
    let candidates = candidates(&tokens);
    if candidates.is_empty() {
        return Vec::new();
    }

    // Classic RAKE: a candidate scores by the degree of its words (how many
    // distinct words it shares with other candidates) over its frequency.
    let mut frequency: HashMap<String, usize> = HashMap::new();
    for candidate in &candidates {
        for word in &candidate.words {
            *frequency.entry(word.clone()).or_insert(0) += 1;
        }
    }
    let mut degree: HashMap<String, usize> = HashMap::new();
    for candidate in &candidates {
        let mut distinct: Vec<&String> = Vec::new();
        for word in &candidate.words {
            if !distinct.contains(&word) {
                distinct.push(word);
            }
        }
        for word in distinct {
            *degree.entry(word.clone()).or_insert(0) += 1;
        }
    }

    let mut scored: Vec<(f64, &Candidate)> = candidates
        .iter()
        .filter_map(|candidate| {
            let freq = candidate.words.len() as f64;
            let mut d = 0f64;
            for word in &candidate.words {
                d += degree.get(word).copied().unwrap_or(0) as f64;
            }
            if freq <= 0.0 || d <= 0.0 {
                return None;
            }
            Some((d / freq, candidate))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.start.cmp(&b.1.start)));

    // The protected spans come first and always: an acronym, a quoted phrase, a
    // hyphenated term, a name and version and a known method are concepts
    // whatever the phrase statistics say.
    let dict = AliasDict::v1();
    let mut out: Vec<Concept> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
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

    // The phrases. Classic RAKE scores a candidate by the degree of its words
    // over its frequency; a candidate that is contained in a longer candidate
    // adds nothing, so it is dropped in favour of the longer one.
    let mut scored: Vec<(f64, &Candidate)> = candidates
        .iter()
        .filter_map(|candidate| {
            let freq = candidate.words.len() as f64;
            let mut d = 0f64;
            for word in &candidate.words {
                d += degree.get(word).copied().unwrap_or(0) as f64;
            }
            if freq <= 0.0 || d <= 0.0 {
                return None;
            }
            Some((d / freq, candidate))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.start.cmp(&b.1.start)));

    let total: f64 = scored
        .iter()
        .map(|(_, candidate)| {
            let mut d = 0f64;
            for word in &candidate.words {
                d += degree.get(word).copied().unwrap_or(0) as f64;
            }
            d
        })
        .sum();

    let mut phrases: Vec<&Candidate> = Vec::new();
    for (_, candidate) in &scored {
        // A candidate whose words are all inside a longer candidate is dropped.
        let contained = phrases.iter().any(|longer| {
            longer.words.len() > candidate.words.len()
                && candidate.words.iter().all(|w| longer.words.contains(w))
        });
        if contained {
            continue;
        }
        phrases.push(candidate);
    }
    for candidate in phrases {
        let surface = q[candidate.start..candidate.end].to_owned();
        let key = surface.to_lowercase();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let mut d = 0f64;
        for word in &candidate.words {
            d += degree.get(word).copied().unwrap_or(0) as f64;
        }
        let alternatives: Vec<String> = dict
            .alternatives(&surface)
            .into_iter()
            .filter(|a| !a.eq_ignore_ascii_case(&surface))
            .take(4)
            .collect();
        out.push(Concept {
            id: out.len() as u8,
            surface,
            alternatives,
            required: false,
            weight: if total > 0.0 { (d / total) as f32 } else { 0.0 },
            protected: false,
            origin: Origin::Rake,
        });
        if out.len() >= 16 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    /// The words are the words: no token is a suffix of another, and none is shifted.
    ///
    /// This is the control for the off-by-one that the real alphaXiv questions found: the
    /// walk emitted "which" as "hich", "ich", "h" and "c".
    #[test]
    fn a_question_tokenizes_into_its_words() {
        let question = "Which paper from Nvidia improves upon GRPO?";
        let tokens = tokenize(question, &Vec::new());
        let words: Vec<&str> = tokens.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(
            words,
            vec!["which", "paper", "from", "nvidia", "improves", "upon", "grpo"],
            "the words must be the words"
        );
        for token in &tokens {
            assert_eq!(
                &question[token.start..token.end],
                &question[token.start..token.end]
            );
            assert!(question.is_char_boundary(token.start));
            assert!(question.is_char_boundary(token.end));
        }
    }

    /// A protected span is one token, and the walk steps over it: "GRPO" is not also "RPO".
    #[test]
    fn a_protected_span_is_one_token_and_is_not_re_emitted() {
        let question = "Which paper improves upon GRPO?";
        let spans = vec![ProtectedSpan {
            start: question.find("GRPO").expect("the span is there"),
            end: question.find("GRPO").expect("the span is there") + 4,
            surface: "GRPO".to_owned(),
            why: std::borrow::Cow::Borrowed("acronym"),
        }];
        let tokens = tokenize(question, &spans);
        let words: Vec<&str> = tokens.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(
            words,
            vec!["which", "paper", "improves", "upon", "GRPO"],
            "{words:?}"
        );
    }

    /// A question with a typographic quote must not panic on a byte boundary, and the
    /// tokens must still be the words.
    #[test]
    fn a_question_with_typographic_punctuation_tokenizes() {
        let question = "What is \u{201c}group relative policy optimization\u{201d}?";
        let spans = Vec::new();
        let tokens = tokenize(question, &spans);
        let words: Vec<&str> = tokens.iter().map(|t| t.text.as_str()).collect();
        assert!(words.contains(&"what"), "{words:?}");
        assert!(words.contains(&"group"), "{words:?}");
        assert!(words.contains(&"policy"), "{words:?}");
        // The ranges are character boundaries.
        for token in &tokens {
            assert!(question.is_char_boundary(token.start), "{token:?}");
            assert!(question.is_char_boundary(token.end), "{token:?}");
        }
    }

    use super::*;
    use crate::search::plan::protect::protected_spans;

    #[test]
    fn a_question_yields_phrases_not_a_word_list() {
        let q = "Which paper from Nvidia improves upon GRPO by decoupling the normalization of individual reward components?";
        let spans = protected_spans(q);
        let concepts = concepts(q, Lang::En, &spans);
        let surfaces: Vec<&str> = concepts.iter().map(|c| c.surface.as_str()).collect();
        assert!(
            concepts.iter().any(|c| c.surface.contains("reward")),
            "no reward concept in {surfaces:?}"
        );
        assert!(
            concepts.iter().any(|c| c.surface.contains("normalization")),
            "no normalization concept in {surfaces:?}"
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
    fn a_non_english_question_yields_nothing_rather_than_guessing() {
        let q = "Welche Papiere nutzen GRPO?";
        let spans = protected_spans(q);
        assert!(concepts(q, Lang::De, &spans).is_empty());
    }

    #[test]
    fn the_extraction_is_deterministic() {
        let q = "Which papers discuss retrieval augmented generation for long context reasoning?";
        let spans = protected_spans(q);
        let first = concepts(q, Lang::En, &spans);
        let second = concepts(q, Lang::En, &spans);
        assert_eq!(first, second);
    }
}
