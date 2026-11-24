//! The query side of the reference protocol: the tokenizer and the three shapes.
//!
//! The reference engines all tokenize with Tantivy's default chain — `SimpleTokenizer`
//! (split on any non-alphanumeric character), `RemoveLongFilter(40)` (drop tokens longer
//! than 40 bytes) and `LowerCaser`. The corpus the reference ships is *already* normalised
//! (`[^a-zA-Z]+` → a space, lowercased), so on that corpus the chain reduces to "split on
//! whitespace, lowercase, drop tokens longer than 40 bytes" — but the tokenizer below is
//! written as the full chain so it stays right on any input.
//!
//! The shape of a query is carried by the query string, the way the reference's query
//! parser reads it:
//!
//! | the query string | the shape | the clauses |
//! |---|---|---|
//! | `a b` | union | two `should` terms |
//! | `+a +b` | intersection | two `must` terms |
//! | `"a b"` | phrase | one `should` phrase |
//! | `+"a b" +c` | intersection | a `must` phrase and a `must` term |
//!
//! `-a` is a `must_not` clause: the reference query set contains none, but the parser
//! accepts one because the reference's parser does.

/// The reference tokenizer's length filter: Tantivy's `RemoveLongFilter(40)`.
pub const MAX_TOKEN_LEN: usize = 40;

/// One clause of a parsed query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Clause {
    /// A single term.
    Term(String),
    /// A consecutive run of terms — a phrase.
    Phrase(Vec<String>),
}

impl Clause {
    /// The terms this clause is made of. A phrase contributes all of its terms.
    #[must_use]
    pub fn terms(&self) -> Vec<String> {
        match self {
            Self::Term(t) => vec![t.clone()],
            Self::Phrase(ts) => ts.clone(),
        }
    }
}

/// The three shapes the reference protocol runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Every `must` clause has to match.
    Intersection,
    /// Any `should` clause may match.
    Union,
    /// One phrase, matched on consecutive positions.
    Phrase,
}

/// A parsed query: the clauses, and the shape they make.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedQuery {
    /// Clauses that all have to match.
    pub must: Vec<Clause>,
    /// Clauses of which any may match.
    pub should: Vec<Clause>,
    /// Clauses that must not match.
    pub must_not: Vec<Clause>,
}

impl ParsedQuery {
    /// The shape of this query.
    ///
    /// A query with any `must` clause is an intersection; a query with no `must` clause and
    /// exactly one `should` clause that is a phrase is a phrase; anything else is a union.
    #[must_use]
    pub fn shape(&self) -> Shape {
        if !self.must.is_empty() {
            return Shape::Intersection;
        }
        if self.should.len() == 1 {
            if let Some(Clause::Phrase(_)) = self.should.first() {
                return Shape::Phrase;
            }
        }
        Shape::Union
    }

    /// Every term of every clause, in clause order, with duplicates kept: the BM25 score
    /// of a document is the sum over the query's terms, so a term that appears twice counts
    /// twice, exactly as the reference's query parser would score it.
    #[must_use]
    pub fn terms(&self) -> Vec<String> {
        let mut out = Vec::new();
        for clause in self.must.iter().chain(self.should.iter()) {
            out.extend(clause.terms());
        }
        out
    }

    /// The `must` clauses, or the `should` clauses when there is no `must` — the clauses
    /// that decide whether a document matches.
    #[must_use]
    pub fn deciding_clauses(&self) -> &[Clause] {
        if self.must.is_empty() {
            &self.should
        } else {
            &self.must
        }
    }

    /// True when the query has no clause at all, and therefore matches nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.must.is_empty() && self.should.is_empty() && self.must_not.is_empty()
    }
}

/// Tokenize exactly as the reference engines do: alphanumeric runs, lowercased, tokens
/// longer than [`MAX_TOKEN_LEN`] dropped.
#[must_use]
pub fn tokenize(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            current.push(ch);
        } else if !current.is_empty() {
            push_token(&mut out, &mut current);
        }
    }
    if !current.is_empty() {
        push_token(&mut out, &mut current);
    }
    out
}

/// Move the pending token into the output, dropping it when it is too long.
fn push_token(out: &mut Vec<String>, current: &mut String) {
    if current.len() <= MAX_TOKEN_LEN {
        out.push(std::mem::take(current).to_lowercase());
    } else {
        current.clear();
    }
}

/// Parse a query string the way the reference's query parser reads it.
///
/// `+` marks a clause required, `-` marks a clause excluded, a quoted run is a phrase, and
/// anything else is optional. Returns `None` when the string has no clause at all — there
/// is nothing to count and nothing to rank.
#[must_use]
pub fn parse(query: &str) -> Option<ParsedQuery> {
    let mut parsed = ParsedQuery::default();
    let chars: Vec<char> = query.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        let mut occurrence = Occurrence::Should;
        if ch == '+' || ch == '-' {
            occurrence = if ch == '+' {
                Occurrence::Must
            } else {
                Occurrence::MustNot
            };
            i += 1;
            if i >= chars.len() {
                break;
            }
        }
        if chars[i] == '"' {
            // A quoted run: the phrase, up to the closing quote.
            i += 1;
            let mut phrase = String::new();
            while i < chars.len() && chars[i] != '"' {
                phrase.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                i += 1; // the closing quote
            }
            let terms = tokenize(&phrase);
            if terms.is_empty() {
                continue;
            }
            let clause = Clause::Phrase(terms);
            match occurrence {
                Occurrence::Must => parsed.must.push(clause),
                Occurrence::MustNot => parsed.must_not.push(clause),
                Occurrence::Should => parsed.should.push(clause),
            }
            continue;
        }
        // A bare word, up to the next whitespace.
        let mut word = String::new();
        while i < chars.len() && !chars[i].is_whitespace() {
            word.push(chars[i]);
            i += 1;
        }
        let terms = tokenize(&word);
        if terms.is_empty() {
            continue;
        }
        // A word may itself be several tokens ("new york"); the reference's parser would
        // read that as a phrase, so the clause keeps them together.
        let clause = if terms.len() == 1 {
            Clause::Term(terms[0].clone())
        } else {
            Clause::Phrase(terms)
        };
        match occurrence {
            Occurrence::Must => parsed.must.push(clause),
            Occurrence::MustNot => parsed.must_not.push(clause),
            Occurrence::Should => parsed.should.push(clause),
        }
    }
    if parsed.is_empty() {
        None
    } else {
        Some(parsed)
    }
}

/// How a clause has to occur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Occurrence {
    /// The clause has to match.
    Must,
    /// The clause may match.
    Should,
    /// The clause must not match.
    MustNot,
}
