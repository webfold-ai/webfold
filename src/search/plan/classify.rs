//! The query classifier: what kind of question the caller asked.
//!
//! What it is: a total, deterministic classifier over one string. It answers a single question —
//! is this an empty input, a paper identifier, an explicit arXiv query, a legal citation, a
//! piece of code, a question in prose, or a list of keywords? — and it answers it with the ids
//! of the rules that fired, so a plan can explain the decision afterwards.
//!
//! What it guarantees: every input has a kind. The rules run in the order of the plan — empty,
//! paper id, explicit syntax, legal, code, prose, keywords — and the first rule that matches
//! decides the kind; the rules that fired are listed in [`Classified::rules`]. The classifier
//! never panics: it reads a string of any length, in any script, and it never slices on a
//! non-char boundary. The empty input is the only kind that is an error, and it is the only
//! kind that stops a run.
//!
//! What it deliberately does not do: it does not plan, compile, fetch or rank, and it does not
//! decide what the question means — only what shape it has. It does not read a file, touch the
//! network or keep any state between calls. It does not guess: a text whose shape fits no rule
//! is [`QueryKind::Keywords`], a term list to be planned as it stands. The legal and code
//! shapes are hand-written recognisers over the shapes themselves, not a regular-expression
//! engine, so they match the common forms and nothing else; a question about a paper's
//! "section 3" is prose, and a question about "the Act" is prose unless it also carries a
//! citation shape.

use std::borrow::Cow;

use crate::arxiv::query::normalize_id;
use crate::search::plan::lang;
use crate::search::plan::types::{Classified, QueryKind};

/// The longest input the planner accepts. A longer input is still classified, but it is
/// flagged for truncation: the planner cuts it before it plans it.
pub const MAX_INPUT_CHARS: usize = 2000;

/// The number of words at which a text is prose rather than a term list.
pub const NL_MIN_WORDS: usize = 7;

/// The arXiv field prefixes that mark an explicit query.
const FIELD_PREFIXES: &[&str] = &[
    "ti",
    "abs",
    "au",
    "cat",
    "all",
    "co",
    "jr",
    "rn",
    "id",
    "submitteddate",
];

/// The uppercase boolean operators that mark an explicit query.
const BOOLEANS: &[&str] = &["AND", "OR", "ANDNOT"];

/// The file extensions that mark a token as code.
const CODE_EXTENSIONS: &[&str] = &[
    "rs", "py", "pyi", "ipynb", "js", "jsx", "mjs", "cjs", "ts", "tsx", "c", "h", "hpp", "cc",
    "cpp", "cxx", "go", "java", "kt", "kts", "swift", "rb", "php", "pl", "pm", "lua", "r", "jl",
    "scala", "clj", "ex", "exs", "erl", "hs", "ml", "dart", "cs", "fs", "vb", "sql", "sh", "bash",
    "zsh", "fish", "ps1", "toml", "yaml", "yml", "json", "xml", "md", "txt", "csv", "tsv", "html",
    "htm", "css", "scss", "sass", "less", "tex", "bib", "rst", "gradle", "proto", "graphql",
];

/// The words that name a statute or a case, in any case. They are legal words in every sense.
const STATUTE_TERMS: &[&str] = &[
    "statute",
    "statutes",
    "plaintiff",
    "plaintiffs",
    "defendant",
    "defendants",
    "appellant",
    "appellants",
    "appellee",
    "injunction",
    "injunctions",
    "tort",
    "torts",
    "tribunal",
    "verdict",
    "easement",
    "testament",
    "probate",
    "affidavit",
    "subpoena",
    "precedent",
];

/// The words that name a statute or a case only when they are capitalised. The lower case
/// spelling belongs to ordinary English: "the law of large numbers", "civil engineering".
const STATUTE_TERMS_CAPITALIZED: &[&str] = &[
    "Act",
    "Law",
    "Code",
    "Regulation",
    "Clause",
    "Article",
    "Constitution",
    "Treaty",
    "Ordinance",
    "Judgment",
    "Ruling",
    "Damages",
    "Remedy",
    "Writ",
    "Lease",
    "Trademark",
    "Patent",
    "Copyright",
    "Offence",
    "Offense",
    "Penalty",
    "Charter",
    "Court",
    "Crime",
    "Criminal",
    "Civil",
    "Breach",
    "Defence",
    "Defense",
];

/// Classifies `input`.
///
/// The result is never an error and never empty: every input has a kind, and only
/// [`QueryKind::Empty`] means "there is nothing to search for". The rules that fired are
/// listed in the order they were tried, the deciding one first.
#[must_use]
pub fn classify(input: &str) -> Classified {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Classified {
            kind: QueryKind::Empty,
            rules: vec![Cow::Borrowed("empty.blank")],
            truncated: false,
        };
    }

    let mut rules: Vec<&'static str> = Vec::new();
    // The planner plans at most `MAX_INPUT_CHARS` characters. A longer input is classified on
    // its whole length and then flagged, so the planner can cut it before it plans it.
    let truncated = trimmed.chars().count() > MAX_INPUT_CHARS;
    if truncated {
        rules.push("truncate.2000");
    }

    let tokens: Vec<&str> = trimmed.split_whitespace().collect();

    if is_paper_id(trimmed) {
        rules.push("paper_id.all_tokens");
        return classified(QueryKind::PaperId, rules, truncated);
    }

    if let Some(rule) = explicit_syntax(&tokens) {
        rules.push(rule);
        return classified(QueryKind::ExplicitSyntax, rules, truncated);
    }

    let legal = legal_rules(&tokens, trimmed);
    if !legal.is_empty() {
        rules.extend(legal);
        return classified(QueryKind::Legal, rules, truncated);
    }

    let code = code_rules(&tokens, trimmed);
    if !code.is_empty() {
        rules.extend(code);
        return classified(QueryKind::Code, rules, truncated);
    }

    let language = lang::detect(trimmed, None).0;
    let mut prose: Vec<&'static str> = Vec::new();
    if ends_with_question_mark(trimmed) {
        prose.push("nl.question_mark");
    }
    if lang::starts_with_frame_word(trimmed, language) {
        prose.push("nl.frame_word");
    }
    if word_count(&tokens) >= NL_MIN_WORDS {
        prose.push("nl.word_count");
    }
    if !prose.is_empty() {
        rules.extend(prose);
        return classified(QueryKind::NaturalLanguage, rules, truncated);
    }

    rules.push("keywords.fallback");
    classified(QueryKind::Keywords, rules, truncated)
}

/// Builds the result of a classification.
fn classified(kind: QueryKind, rules: Vec<&'static str>, truncated: bool) -> Classified {
    Classified {
        kind,
        rules: rules.into_iter().map(Cow::Borrowed).collect(),
        truncated,
    }
}

/// True when every token of `text` is a paper identifier.
fn is_paper_id(text: &str) -> bool {
    let mut any = false;
    for token in text.split(|c: char| c.is_whitespace() || c == ',') {
        if token.is_empty() {
            continue;
        }
        any = true;
        if normalize_id(token).is_err() {
            return false;
        }
    }
    any
}

/// The explicit-syntax rule that fired, if any.
fn explicit_syntax(tokens: &[&str]) -> Option<&'static str> {
    for token in tokens {
        let lower = token.to_lowercase();
        if let Some((field, _)) = lower.split_once(':') {
            if FIELD_PREFIXES.contains(&field) {
                return Some("syntax.field_prefix");
            }
        }
    }
    // A boolean operator between two terms: "ti:x AND au:y". On its own it is a word.
    if tokens.len() >= 3 {
        for (index, token) in tokens.iter().enumerate() {
            if index > 0 && index + 1 < tokens.len() && BOOLEANS.contains(token) {
                return Some("syntax.boolean");
            }
        }
    }
    None
}

/// The legal rules that fired, if any.
fn legal_rules(tokens: &[&str], text: &str) -> Vec<&'static str> {
    let mut rules = Vec::new();
    if has_act_year(tokens) {
        rules.push("legal.act_year");
    }
    if has_section_number(tokens) {
        rules.push("legal.section_number");
    }
    if text.contains('§') || text.contains('¶') {
        rules.push("legal.paragraph_symbol");
    }
    if has_versus(tokens) {
        rules.push("legal.versus");
    }
    if has_article_number(tokens) {
        rules.push("legal.article_number");
    }
    if has_court_citation(tokens) {
        rules.push("legal.court_citation");
    }
    if has_statute_citation(tokens, text) {
        rules.push("legal.statute_citation");
    }
    rules
}

/// True when an "Act" is followed by a year: "Copyright Act 1968".
fn has_act_year(tokens: &[&str]) -> bool {
    for (index, token) in tokens.iter().enumerate() {
        if strip(token) != "Act" {
            continue;
        }
        if tokens
            .iter()
            .skip(index + 1)
            .take(3)
            .any(|next| is_year(next))
        {
            return true;
        }
    }
    false
}

/// True when a section is cited in the short form: "s 52", "ss 52".
fn has_section_number(tokens: &[&str]) -> bool {
    tokens.iter().enumerate().any(|(index, token)| {
        let word = strip(token).to_lowercase();
        matches!(word.as_str(), "s" | "ss")
            && tokens.get(index + 1).is_some_and(|next| is_number(next))
    })
}

/// True when a section is cited in the long form: "section 42".
///
/// The long form alone is not a citation — "section 3 of the paper" is a question about a
/// paper — so it only counts when a statute is named as well.
fn has_numbered_section(tokens: &[&str]) -> bool {
    tokens.iter().enumerate().any(|(index, token)| {
        let word = strip(token).to_lowercase();
        matches!(word.as_str(), "sec" | "section")
            && tokens.get(index + 1).is_some_and(|next| is_number(next))
    })
}

/// True when a case is named with a "v": "Roe v. Wade".
fn has_versus(tokens: &[&str]) -> bool {
    tokens.iter().enumerate().any(|(index, token)| {
        (*token == "v" || *token == "v.") && index > 0 && index + 1 < tokens.len()
    })
}

/// True when an article is cited: "Article 12", "Art. 12".
fn has_article_number(tokens: &[&str]) -> bool {
    tokens.iter().enumerate().any(|(index, token)| {
        let word = strip(token).to_lowercase();
        matches!(word.as_str(), "art" | "article" | "articolo")
            && tokens.get(index + 1).is_some_and(|next| is_number(next))
    })
}

/// True when a court is cited: "[2023] UKSC 12", "2023 EWHC 456".
fn has_court_citation(tokens: &[&str]) -> bool {
    tokens.iter().enumerate().any(|(index, token)| {
        is_year(token)
            && tokens.get(index + 1).is_some_and(|court| is_court(court))
            && tokens
                .get(index + 2)
                .is_some_and(|number| is_number(number))
    })
}

/// True when a statute or a case is named and a citation shape is present.
fn has_statute_citation(tokens: &[&str], text: &str) -> bool {
    let named = tokens.iter().any(|token| {
        let word = strip(token);
        STATUTE_TERMS.contains(&word.to_lowercase().as_str())
            || STATUTE_TERMS_CAPITALIZED.contains(&word)
    });
    if !named {
        return false;
    }
    text.contains('§')
        || text.contains('¶')
        || tokens.iter().any(|token| is_reporter(token))
        || has_section_number(tokens)
        || has_numbered_section(tokens)
        || has_article_number(tokens)
        || (tokens
            .iter()
            .any(|token| strip(token).eq_ignore_ascii_case("no"))
            && tokens.iter().any(|token| is_number(token)))
}

/// The code rules that fired, if any.
fn code_rules(tokens: &[&str], text: &str) -> Vec<&'static str> {
    let mut rules = Vec::new();
    if text.contains('`') {
        rules.push("code.backtick");
    }
    if text.contains("::") {
        rules.push("code.double_colon");
    }
    if has_code_keyword(text) {
        rules.push("code.keyword");
    }
    if tokens.iter().any(|token| has_error_code(token)) {
        rules.push("code.error_code");
    }
    if has_flag(text) {
        rules.push("code.flag");
    }
    if tokens.iter().any(|token| has_package_version(token)) {
        rules.push("code.package_version");
    }
    if has_stack_trace(tokens, text) {
        rules.push("code.stack_trace");
    }
    if tokens.iter().any(|token| has_file_extension(token)) {
        rules.push("code.file_extension");
    }
    if tokens.iter().any(|token| has_code_path(token)) {
        rules.push("code.path");
    }
    rules
}

/// True when the text opens a code statement: "fn main", "def parse", "import numpy".
///
/// The keyword has to stand on its own: "definition" and "important" are English words.
fn has_code_keyword(text: &str) -> bool {
    for keyword in ["fn", "def", "import"] {
        let mut start = 0usize;
        while let Some(found) = text[start..].find(keyword) {
            let at = start + found;
            let before = at == 0 || text[..at].ends_with(char::is_whitespace);
            let after = &text[at + keyword.len()..];
            let after_ok = after.starts_with(|c: char| c.is_whitespace());
            if before && after_ok {
                return true;
            }
            start = at + keyword.len();
        }
    }
    false
}

/// True when a token holds a compiler error code: "error[E0308]".
fn has_error_code(token: &str) -> bool {
    let bytes = token.as_bytes();
    for index in 0..bytes.len() {
        if bytes[index] != b'E' {
            continue;
        }
        let end = index + 5;
        if end > bytes.len() {
            break;
        }
        if !bytes[index + 1..end].iter().all(|b| b.is_ascii_digit()) {
            continue;
        }
        match bytes.get(end) {
            None => return true,
            Some(byte) if !byte.is_ascii_digit() => return true,
            Some(_) => {}
        }
    }
    false
}

/// True when the text holds a command-line flag: "--verbose".
fn has_flag(text: &str) -> bool {
    let bytes = text.as_bytes();
    for index in 0..bytes.len().saturating_sub(2) {
        if bytes[index] == b'-'
            && bytes[index + 1] == b'-'
            && bytes[index + 2].is_ascii_alphabetic()
        {
            return true;
        }
    }
    false
}

/// True when a token names a package at a version: "npm@1.2.3".
fn has_package_version(token: &str) -> bool {
    let Some((_, rest)) = token.split_once('@') else {
        return false;
    };
    let rest = rest.trim_matches(|c: char| !c.is_alphanumeric() && c != '.');
    let mut parts = rest.split('.');
    let Some(first) = parts.next() else {
        return false;
    };
    if first.is_empty() || !first.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    parts.all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

/// True when the text holds a stack trace.
fn has_stack_trace(tokens: &[&str], text: &str) -> bool {
    if text.contains("Traceback (most recent call last)")
        || text.contains("panicked at")
        || text.contains("Exception in thread")
    {
        return true;
    }
    tokens.iter().any(|token| has_file_line(token))
}

/// True when a token is a file and a line: "main.rs:42", "main.rs:42:7".
fn has_file_line(token: &str) -> bool {
    let Some((path, rest)) = token.split_once(':') else {
        return false;
    };
    let line = rest.split(':').next().unwrap_or("");
    if line.is_empty() || !line.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| CODE_EXTENSIONS.contains(&extension))
}

/// True when a token is a file name: "train.py".
fn has_file_extension(token: &str) -> bool {
    if token.contains('/') || token.contains('\\') || token.contains(':') {
        return false;
    }
    strip(token)
        .rsplit_once('.')
        .is_some_and(|(_, extension)| CODE_EXTENSIONS.contains(&extension))
}

/// True when a token is a path to a source file: "src/train.py".
fn has_code_path(token: &str) -> bool {
    if !token.contains('/') || token.contains("://") {
        return false;
    }
    let name = token.rsplit('/').next().unwrap_or(token);
    name.rsplit_once('.')
        .is_some_and(|(_, extension)| CODE_EXTENSIONS.contains(&extension))
}

/// True when the text ends with a question mark, in any of the scripts that have one.
fn ends_with_question_mark(text: &str) -> bool {
    text.ends_with('?') || text.ends_with('？') || text.ends_with('؟')
}

/// How many of the tokens hold a letter or a digit.
fn word_count(tokens: &[&str]) -> usize {
    tokens
        .iter()
        .filter(|token| token.chars().any(char::is_alphanumeric))
        .count()
}

/// Strips the punctuation that clings to a token.
fn strip(token: &str) -> &str {
    token.trim_matches(|c: char| !c.is_alphanumeric())
}

/// True when the token is a year in the range this module accepts: "1968", "[2023]".
fn is_year(token: &str) -> bool {
    let text = strip(token);
    text.len() == 4
        && text.bytes().all(|b| b.is_ascii_digit())
        && matches!(text.as_bytes()[0], b'1' | b'2')
}

/// True when the token is a plain number.
fn is_number(token: &str) -> bool {
    let text = strip(token);
    !text.is_empty() && text.len() <= 6 && text.bytes().all(|b| b.is_ascii_digit())
}

/// True when the token names a court: "UKSC", "EWHC".
fn is_court(token: &str) -> bool {
    let text = strip(token);
    let letters: Vec<char> = text.chars().filter(|c| *c != '.').collect();
    (2..=6).contains(&letters.len()) && letters.iter().all(char::is_ascii_uppercase)
}

/// True when the token is a reporter citation: "F.3d", "U.S.C.", "S.W.2d".
fn is_reporter(token: &str) -> bool {
    let text = strip(token);
    let mut segments = text.split('.').filter(|segment| !segment.is_empty());
    let mut any_upper = false;
    let mut count = 0usize;
    for segment in segments.by_ref() {
        if !segment.chars().all(|c| c.is_ascii_alphanumeric()) {
            return false;
        }
        if segment.chars().all(|c| c.is_ascii_uppercase()) {
            any_upper = true;
        }
        count += 1;
    }
    any_upper && count >= 2 && text.contains('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(input: &str) -> QueryKind {
        classify(input).kind
    }

    #[test]
    fn the_table_from_the_plan() {
        assert_eq!(
            kind("How does GRPO improve reward normalization in reinforcement learning from human feedback?"),
            QueryKind::NaturalLanguage
        );
        assert_eq!(kind("2301.12345"), QueryKind::PaperId);
        assert_eq!(kind("ti:x AND au:y"), QueryKind::ExplicitSyntax);
        assert_eq!(kind("Copyright Act 1968 s 52"), QueryKind::Legal);
        assert_eq!(kind("error[E0308]"), QueryKind::Code);
        assert_eq!(kind(""), QueryKind::Empty);
    }

    #[test]
    fn an_empty_input_is_the_only_error() {
        for input in ["", " ", "\t\n", "\r\n  "] {
            let classified = classify(input);
            assert_eq!(classified.kind, QueryKind::Empty);
            assert_eq!(classified.rules, vec![Cow::Borrowed("empty.blank")]);
            assert!(!classified.truncated);
        }
        // A zero-width space is not whitespace: the input is not blank, it is a term list with
        // no terms in it.
        assert_eq!(kind("\u{200b}"), QueryKind::Keywords);
    }

    #[test]
    fn the_paper_id_rule_accepts_only_identifiers() {
        assert_eq!(kind("2301.12345"), QueryKind::PaperId);
        assert_eq!(kind("2301.12345v2"), QueryKind::PaperId);
        assert_eq!(kind("cs/0301001"), QueryKind::PaperId);
        assert_eq!(kind("2301.12345, 2301.12346"), QueryKind::PaperId);
        assert_eq!(kind("arxiv:2301.12345"), QueryKind::PaperId);
        assert_eq!(kind("2301.12345 GRPO"), QueryKind::Keywords);
        assert_eq!(kind("what is 2301.12345"), QueryKind::NaturalLanguage);
    }

    #[test]
    fn the_explicit_syntax_rule_fires_on_a_field_or_a_boolean() {
        for input in [
            "ti:attention",
            "abs:reinforcement learning",
            "au:vaswani",
            "cat:cs.LG",
            "all:GRPO",
            "co:deep learning",
            "jr:2024",
            "rn:smith",
            "id:2301.12345",
            "submittedDate:[202401010000 TO 202412312359]",
        ] {
            assert_eq!(kind(input), QueryKind::ExplicitSyntax, "{input}");
        }
        assert_eq!(kind("ti:x AND au:y"), QueryKind::ExplicitSyntax);
        assert_eq!(kind("ti:x OR abs:y"), QueryKind::ExplicitSyntax);
        assert_eq!(kind("ti:x ANDNOT abs:y"), QueryKind::ExplicitSyntax);
        // A boolean on its own is a word, not a query.
        assert_eq!(kind("AND"), QueryKind::Keywords);
        // A lower case boolean is ordinary prose.
        assert_eq!(kind("reward and normalization"), QueryKind::Keywords);
    }

    #[test]
    fn the_legal_rule_fires_on_the_citation_shapes() {
        for input in [
            "Copyright Act 1968 s 52",
            "s. 52 of the Copyright Act",
            "s 52 of the Copyright Act",
            "section 42 of the Copyright Act",
            "Article 12 of the Treaty",
            "Roe v. Wade",
            "[2023] UKSC 12",
            "2023 EWHC 456",
            "12 U.S.C. § 101",
            "Smith v. Jones, 123 F.3d 456",
            "See 42 F.3d 456 for the statute",
        ] {
            assert_eq!(kind(input), QueryKind::Legal, "{input}");
        }
    }

    #[test]
    fn the_code_rule_fires_on_the_code_shapes() {
        for input in [
            "error[E0308]",
            "fn main() { println!(\"hi\"); }",
            "def parse(text):",
            "import numpy as np",
            "std::collections::HashMap",
            "`cargo build`",
            "cargo build --release",
            "npm@1.2.3",
            "main.rs:42",
            "open train.py",
            "src/search/plan/mod.rs",
            "at main.rs:42:7",
        ] {
            assert_eq!(kind(input), QueryKind::Code, "{input}");
        }
    }

    #[test]
    fn prose_is_prose() {
        for input in [
            "What is GRPO?",
            "How does GRPO improve reward normalization in reinforcement learning from human feedback?",
            "find papers about reinforcement learning from human feedback with GRPO",
            "what is the difference between GRPO and PPO",
        ] {
            assert_eq!(kind(input), QueryKind::NaturalLanguage, "{input}");
        }
    }

    #[test]
    fn a_section_of_a_paper_is_not_a_legal_citation() {
        // The long form of a section reference is a citation only when a statute is named.
        assert_eq!(
            kind("What does section 3 of the paper say?"),
            QueryKind::NaturalLanguage
        );
        assert_eq!(kind("section 42 of the Copyright Act"), QueryKind::Legal);
        // The short form is a citation on its own.
        assert_eq!(kind("s 52"), QueryKind::Legal);
        // "the Act" is prose until it carries a year.
        assert_eq!(kind("what does the Act change"), QueryKind::NaturalLanguage);
    }

    #[test]
    fn a_short_term_list_is_keywords() {
        for input in [
            "GRPO normalization",
            "reward model",
            "llama 3.1",
            "e.g. this",
            "U.S.C",
        ] {
            assert_eq!(kind(input), QueryKind::Keywords, "{input}");
        }
    }

    #[test]
    fn the_rules_name_the_rule_that_decided() {
        let classified = classify("2301.12345");
        assert_eq!(classified.rules, vec![Cow::Borrowed("paper_id.all_tokens")]);
        let classified = classify("ti:x AND au:y");
        assert_eq!(classified.rules, vec![Cow::Borrowed("syntax.field_prefix")]);
        let classified = classify("GRPO normalization");
        assert_eq!(classified.rules, vec![Cow::Borrowed("keywords.fallback")]);
        let classified = classify("");
        assert_eq!(classified.rules, vec![Cow::Borrowed("empty.blank")]);
    }

    #[test]
    fn a_long_input_is_flagged_for_truncation() {
        let short = "what is GRPO".to_owned();
        assert!(!classify(&short).truncated);
        let long = "a".repeat(MAX_INPUT_CHARS + 1);
        let classified = classify(&long);
        assert!(classified.truncated);
        assert!(classified.rules.contains(&Cow::Borrowed("truncate.2000")));
        // The length is counted in characters, not in bytes: a multibyte text of the same
        // length is not over the cap.
        let multibyte = "é".repeat(MAX_INPUT_CHARS);
        assert!(!classify(&multibyte).truncated);
    }

    /// A small deterministic generator: the property test needs many inputs, not random ones.
    fn next_u64(state: &mut u64) -> u64 {
        *state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        *state >> 11
    }

    /// The pieces the generated inputs are built from.
    const LETTERS: &[&str] = &["a", "B", "z", "0", "9"];
    const SPACES: &[&str] = &[" ", "  ", "\t", "\n"];
    const PUNCTUATION: &[&str] = &[
        ".", ",", ":", ";", "?", "!", "-", "--", "::", "(", ")", "[", "]", "/", "\\", "@", "#",
        "$", "%", "&", "*", "+", "=", "|", "~", "^", "\"", "'", "`",
    ];
    const SYMBOLS: &[&str] = &["…", "—", "–", "©", "€", "🦀", "🔥", "", "‍", "﻿"];
    const MULTIBYTE: &[&str] = &[
        "é", "ü", "ñ", "ı", "ş", "ğ", "İ", "ß", "Ω", "α", "д", "ж", "あ", "ア", "漢", "字", "한",
        "글", "ا", "ب", "א", "ב", "क", "ख", "ก", "ข",
    ];
    const SHAPES: &[&str] = &[
        "ti:",
        "au:",
        "cat:",
        "AND",
        "OR",
        "s",
        "v",
        "Act",
        "1968",
        "§",
        "E0308",
        "fn",
        "def",
        "import",
        "src/main.rs",
        "GRPO",
        "llama",
        "3.1",
        "what",
        "how",
        "is",
    ];

    #[test]
    fn every_generated_input_gets_a_kind() {
        let pieces: Vec<&str> = LETTERS
            .iter()
            .chain(SPACES.iter())
            .chain(PUNCTUATION.iter())
            .chain(SYMBOLS.iter())
            .chain(MULTIBYTE.iter())
            .chain(SHAPES.iter())
            .copied()
            .collect();
        let mut state = 0x5eed_1234_9abc_def0u64;
        for index in 0..1_000_u32 {
            let length = (next_u64(&mut state) % 24) as usize;
            let mut text = String::new();
            for _ in 0..length {
                let piece = pieces[(next_u64(&mut state) as usize) % pieces.len()];
                text.push_str(piece);
            }
            let classified = classify(&text);
            assert!(
                matches!(
                    classified.kind,
                    QueryKind::Empty
                        | QueryKind::PaperId
                        | QueryKind::ExplicitSyntax
                        | QueryKind::Legal
                        | QueryKind::Code
                        | QueryKind::NaturalLanguage
                        | QueryKind::Keywords
                ),
                "input {index} ({text:?}) had no kind"
            );
            assert!(!classified.rules.is_empty(), "input {index} ({text:?})");
            assert_eq!(
                classified.truncated,
                text.trim().chars().count() > MAX_INPUT_CHARS,
                "input {index} ({text:?})"
            );
        }
    }

    #[test]
    fn the_classifier_never_panics_on_multibyte_text() {
        for text in [
            "深層学習の研究では、変換器モデルが広く使われています。",
            "Что такое GRPO в машинном обучении?",
            "🦀🦀🦀",
            "𝔘𝔫𝔦𝔠𝔬𝔡𝔢 𝔠𝔬𝔡𝔢",
            "\u{10FFFF}\u{1F600}\u{0301}",
            "e\u{0301}e\u{0308}",
        ] {
            let classified = classify(text);
            assert!(!classified.rules.is_empty());
        }
    }
}
