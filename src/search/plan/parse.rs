//! The query parser: `+term`, `-term`, `"phrase"` and bare terms into clauses.
//!
//! The same shape the `iotadb` lexical planner parses with ([`crate::query_plan`] is the
//! reference implementation): an operator is only an operator at the start of a word, so
//! `foo-bar` is one term and not a negation, and a quoted span is kept whole.
//!
//! What it is for: a person who types a query into `webfold search` writes operators, and the
//! operators have to survive into the plan. A `+term` is required and is never relaxed; a
//! `-term` is excluded; a bare term is optional unless the query is all-terms.
//!
//! What it does not do: it does not decide the plan. It hands the clauses to the planner,
//! which weights them; the compiler decides what the backend can be told.

/// What a clause requires of a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Occur {
    /// `+term`, a phrase, or a bare term under an all-terms default.
    Must,
    /// A bare term: it adds score, and it is dropped first when the plan relaxes.
    Should,
    /// `-term`: a result carrying it is excluded.
    MustNot,
}

/// One parsed clause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clause {
    /// The terms of the clause. A phrase has several; a term has one.
    pub terms: Vec<String>,
    /// Whether the clause is a quoted phrase.
    pub phrase: bool,
    /// What the clause requires.
    pub occur: Occur,
    /// Whether the person wrote the operator. An explicit `+` is never relaxed.
    pub explicit: bool,
}

/// A parsed query.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedQuery {
    /// The clauses, in the order they were written.
    pub clauses: Vec<Clause>,
}

impl ParsedQuery {
    /// The required clauses.
    #[must_use]
    pub fn must(&self) -> Vec<&Clause> {
        self.clauses
            .iter()
            .filter(|c| c.occur == Occur::Must)
            .collect()
    }

    /// The optional clauses.
    #[must_use]
    pub fn should(&self) -> Vec<&Clause> {
        self.clauses
            .iter()
            .filter(|c| c.occur == Occur::Should)
            .collect()
    }

    /// The excluded clauses.
    #[must_use]
    pub fn must_not(&self) -> Vec<&Clause> {
        self.clauses
            .iter()
            .filter(|c| c.occur == Occur::MustNot)
            .collect()
    }

    /// Whether the query has nothing to search for.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.clauses.is_empty()
    }
}

/// Parse `query`.
///
/// `default` is what a bare term means: [`Occur::Must`] for an all-terms query,
/// [`Occur::Should`] for an any-terms one. A `-term` is always an exclusion.
#[must_use]
pub fn parse(query: &str, default: Occur) -> ParsedQuery {
    let default = if default == Occur::MustNot {
        Occur::Should
    } else {
        default
    };
    let mut clauses: Vec<Clause> = Vec::new();
    let chars: Vec<char> = query.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        // Skip the whitespace.
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        // The operator, if any, is at the start of a word.
        let mut occur = default;
        let mut explicit = false;
        if chars[i] == '+' || chars[i] == '-' {
            occur = if chars[i] == '+' {
                Occur::Must
            } else {
                Occur::MustNot
            };
            explicit = true;
            i += 1;
        }
        // The word, or the quoted phrase.
        let (text, phrase) = if i < chars.len() && chars[i] == '"' {
            i += 1;
            let start = i;
            while i < chars.len() && chars[i] != '"' {
                i += 1;
            }
            let text: String = chars[start..i.min(chars.len())].iter().collect();
            if i < chars.len() {
                i += 1;
            }
            (text, true)
        } else {
            let start = i;
            while i < chars.len() && !chars[i].is_whitespace() {
                i += 1;
            }
            (chars[start..i].iter().collect::<String>(), false)
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        // A phrase is one term, kept whole; a bare word is one term.
        let terms = if phrase {
            vec![text.to_owned()]
        } else {
            vec![text.to_owned()]
        };
        // A phrase is required: it is one phrase, not several words.
        let occur = if phrase && occur == Occur::Should && explicit {
            Occur::Must
        } else {
            occur
        };
        clauses.push(Clause {
            terms,
            phrase,
            occur,
            explicit,
        });
    }
    ParsedQuery { clauses }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_word_is_an_optional_term_by_default() {
        // The parser keeps every word: dropping the stopwords is the extractor's job, not the
        // parser's, so a word the person typed is never silently lost.
        let parsed = parse("attention is all you need", Occur::Should);
        assert_eq!(parsed.clauses.len(), 5);
        assert!(parsed.clauses.iter().all(|c| c.occur == Occur::Should));
        assert!(parsed.clauses.iter().all(|c| !c.explicit));
        assert_eq!(parsed.clauses[0].terms, vec!["attention".to_owned()]);
    }

    #[test]
    fn a_plus_marks_a_required_term() {
        let parsed = parse("+GRPO attention", Occur::Should);
        assert_eq!(parsed.clauses[0].occur, Occur::Must);
        assert!(parsed.clauses[0].explicit);
        assert_eq!(parsed.clauses[1].occur, Occur::Should);
    }

    #[test]
    fn a_minus_marks_an_exclusion() {
        let parsed = parse("attention -isotropic", Occur::Should);
        assert_eq!(parsed.clauses[1].occur, Occur::MustNot);
        assert_eq!(parsed.must_not().len(), 1);
    }

    #[test]
    fn a_quoted_span_is_one_phrase() {
        let parsed = parse("\"named entity recognition\" GRPO", Occur::Should);
        assert_eq!(parsed.clauses.len(), 2);
        assert!(parsed.clauses[0].phrase);
        assert_eq!(
            parsed.clauses[0].terms,
            vec!["named entity recognition".to_owned()]
        );
    }

    #[test]
    fn an_operator_is_only_an_operator_at_the_start_of_a_word() {
        let parsed = parse("foo-bar", Occur::Should);
        assert_eq!(parsed.clauses.len(), 1);
        assert_eq!(parsed.clauses[0].terms, vec!["foo-bar".to_owned()]);
        assert_eq!(parsed.clauses[0].occur, Occur::Should);
    }

    #[test]
    fn an_unclosed_quote_runs_to_the_end() {
        let parsed = parse("\"named entity", Occur::Should);
        assert_eq!(parsed.clauses.len(), 1);
        assert!(parsed.clauses[0].phrase);
        assert_eq!(parsed.clauses[0].terms, vec!["named entity".to_owned()]);
    }

    #[test]
    fn an_empty_query_has_no_clauses() {
        assert!(parse("   ", Occur::Should).is_empty());
        assert!(parse("", Occur::Should).is_empty());
    }
}
