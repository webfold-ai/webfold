//! arXiv API query construction and paper-id normalisation.
//!
//! Std only, so the scratch harness compiles this file unchanged. Behaviour follows the
//! reference crate (`arxiv-search-rs-mcp-core`, `arxiv.rs`) except where noted on each item.

use std::fmt;
use std::fmt::Write as _;

/// arXiv's Atom API endpoint.
pub const API_URL: &str = "https://export.arxiv.org/api/query";
/// Largest page the API serves per request.
pub const MAX_PAGE: u32 = 50;

/// Result ordering for a search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortBy {
    #[default]
    Relevance,
    SubmittedDate,
}

impl SortBy {
    /// Parses `relevance` (default when empty) or `date`. Unknown values are an error; the
    /// reference silently mapped them to relevance.
    pub fn parse(s: &str) -> Result<Self, QueryError> {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "relevance" => Ok(Self::Relevance),
            "date" | "submitteddate" => Ok(Self::SubmittedDate),
            _ => Err(QueryError::BadSort(s.to_owned())),
        }
    }

    /// The `sortBy` value the API expects.
    #[must_use]
    pub fn api_name(self) -> &'static str {
        match self {
            Self::Relevance => "relevance",
            Self::SubmittedDate => "submittedDate",
        }
    }
}

/// Search criteria as the caller states them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchSpec {
    pub query: String,
    pub max_results: u32,
    pub start: u32,
    /// `YYYY-MM-DD`, inclusive from 00:00.
    pub date_from: Option<String>,
    /// `YYYY-MM-DD`, inclusive through 23:59. The reference used 00:00 here, which dropped
    /// every paper submitted on the final day.
    pub date_to: Option<String>,
    /// arXiv category names such as `cs.AI` or `hep-th`; OR-combined.
    pub categories: Vec<String>,
    pub sort: SortBy,
}

impl SearchSpec {
    #[must_use]
    pub fn new(query: impl Into<String>) -> Self {
        Self {
            query: query.into(),
            max_results: 10,
            start: 0,
            date_from: None,
            date_to: None,
            categories: Vec::new(),
            sort: SortBy::Relevance,
        }
    }
}

/// A validated request, ready to be turned into a URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiQuery {
    pub search_query: String,
    pub start: u32,
    pub max_results: u32,
    pub sort: SortBy,
}

impl ApiQuery {
    /// Full request URL for [`API_URL`], with every parameter percent-encoded.
    #[must_use]
    pub fn url(&self) -> String {
        format!(
            "{API_URL}?search_query={}&start={}&max_results={}&sortBy={}&sortOrder=descending",
            encode_component(&self.search_query),
            self.start,
            self.max_results,
            self.sort.api_name()
        )
    }
}

/// Why a request or identifier was refused. Each variant is a caller error, not a network one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryError {
    EmptyQuery,
    BadDate(String),
    BadCategory(String),
    BadSort(String),
    BadId(String),
    /// A compiled expression was refused.
    BadCompiled(String),
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyQuery => f.write_str("query is empty"),
            Self::BadDate(d) => write!(f, "invalid date {d:?}: expected YYYY-MM-DD"),
            Self::BadCategory(c) => write!(f, "invalid arXiv category {c:?}"),
            Self::BadSort(s) => write!(f, "invalid sort {s:?}: expected relevance or date"),
            Self::BadId(i) => write!(f, "invalid arXiv id {i:?}"),
            Self::BadCompiled(e) => write!(f, "invalid compiled expression: {e}"),
        }
    }
}

impl std::error::Error for QueryError {}

/// Builds the Lucene `search_query` for the Atom API.
///
/// Plain words are AND-ed (arXiv defaults to OR). Field prefixes, quotes and explicit boolean
/// operators pass through. Lucene metacharacters are escaped, except `:` and `"`, which carry
/// field syntax and phrases. When a category or date filter is added, the user part is wrapped
/// in parentheses so an explicit `OR` in the user text cannot bind across the filter.
///
/// # Errors
///
/// `EmptyQuery` for a blank query, `BadCategory` for a name outside `letters[.letters]` with
/// hyphens, and `BadDate` for anything other than a real `YYYY-MM-DD`.
pub fn build_query(spec: &SearchSpec) -> Result<ApiQuery, QueryError> {
    let text = qualify(&sanitize_lucene(spec.query.trim()));
    if text.is_empty() {
        return Err(QueryError::EmptyQuery);
    }
    let filtered =
        !spec.categories.is_empty() || spec.date_from.is_some() || spec.date_to.is_some();
    let mut q = if filtered { format!("({text})") } else { text };

    if !spec.categories.is_empty() {
        let mut terms = Vec::with_capacity(spec.categories.len());
        for c in &spec.categories {
            if !valid_category(c) {
                return Err(QueryError::BadCategory(c.clone()));
            }
            terms.push(format!("cat:{c}"));
        }
        q = format!("{q} AND ({})", terms.join(" OR "));
    }

    if spec.date_from.is_some() || spec.date_to.is_some() {
        let from = match &spec.date_from {
            Some(d) => date_bound(d, "0000")?,
            None => "*".to_owned(),
        };
        let to = match &spec.date_to {
            Some(d) => date_bound(d, "2359")?,
            None => "*".to_owned(),
        };
        q = format!("{q} AND submittedDate:[{from} TO {to}]");
    }

    Ok(ApiQuery {
        search_query: q,
        start: spec.start,
        max_results: spec.max_results.clamp(1, MAX_PAGE),
        sort: spec.sort,
    })
}

/// Escapes Lucene metacharacters that would act as wildcards or operators (`C*-algebra`).
/// `:` and `"` are left alone on purpose (field syntax, phrases). Same set as the reference.
#[must_use]
pub fn sanitize_lucene(q: &str) -> String {
    let mut out = String::with_capacity(q.len() + 8);
    for ch in q.chars() {
        if matches!(
            ch,
            '+' | '!' | '(' | ')' | '{' | '}' | '[' | ']' | '^' | '~' | '*' | '?' | '\\' | '/'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Inserts `AND` between whitespace-separated words unless the query already has field
/// qualifiers or boolean operators. Quoted phrases stay one term. Port of the reference's
/// `qualify_query`.
fn qualify(q: &str) -> String {
    let upper = q.to_uppercase();
    if q.contains(':')
        || upper.contains(" AND ")
        || upper.contains(" OR ")
        || upper.contains(" ANDNOT ")
    {
        return q.to_owned();
    }
    let mut terms: Vec<&str> = Vec::new();
    let mut in_quotes = false;
    let mut start = 0usize;
    for (i, ch) in q.char_indices() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ' ' if !in_quotes => {
                let t = q[start..i].trim();
                if !t.is_empty() {
                    terms.push(t);
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    let tail = q[start..].trim();
    if !tail.is_empty() {
        terms.push(tail);
    }
    if terms.len() <= 1 {
        q.to_owned()
    } else {
        terms.join(" AND ")
    }
}

/// arXiv category: `archive` or `archive.subject`, letters and hyphens only
/// (`cs.AI`, `hep-th`, `cond-mat.str-el`).
fn valid_category(c: &str) -> bool {
    let word = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-');
    match c.split_once('.') {
        Some((archive, subject)) => word(archive) && word(subject),
        None => word(c),
    }
}

/// `YYYY-MM-DD` to the Lucene timestamp `YYYYMMDDHHMM` with the given time suffix.
fn date_bound(d: &str, time: &str) -> Result<String, QueryError> {
    let bad = || QueryError::BadDate(d.to_owned());
    let parts: Vec<&str> = d.split('-').collect();
    let [y, m, day] = parts.as_slice() else {
        return Err(bad());
    };
    let all_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if y.len() != 4 || m.len() != 2 || day.len() != 2 {
        return Err(bad());
    }
    if !(all_digits(y) && all_digits(m) && all_digits(day)) {
        return Err(bad());
    }
    let year: u32 = y.parse().map_err(|_| bad())?;
    let month: u32 = m.parse().map_err(|_| bad())?;
    let dom: u32 = day.parse().map_err(|_| bad())?;
    if !(1..=12).contains(&month) || dom < 1 || dom > days_in_month(year, month) {
        return Err(bad());
    }
    Ok(format!("{y}{m}{day}{time}"))
}

fn days_in_month(year: u32, month: u32) -> u32 {
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// RFC 3986 unreserved-only percent-encoding for one query-string value.
#[must_use]
pub fn encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + s.len() / 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Lookup URL for up to [`MAX_PAGE`] canonical ids in one request (`id_list=`).
#[must_use]
pub fn id_list_url(ids: &[String]) -> String {
    format!(
        "{API_URL}?id_list={}&max_results={}",
        encode_component(&ids.join(",")),
        ids.len().clamp(1, MAX_PAGE as usize)
    )
}

/// A canonical arXiv identifier (no version) and the version it was written with, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArxivId {
    /// `2301.12345` or `hep-th/9901001`.
    pub id: String,
    pub version: Option<u32>,
}

impl ArxivId {
    /// The id as the caller wrote it: `2301.12345v2` when a version was given, else the bare id
    /// (arXiv then serves the latest version).
    #[must_use]
    pub fn versioned(&self) -> String {
        match self.version {
            Some(v) => format!("{}v{v}", self.id),
            None => self.id.clone(),
        }
    }

    #[must_use]
    pub fn abs_url(&self) -> String {
        format!("https://arxiv.org/abs/{}", self.versioned())
    }

    #[must_use]
    pub fn html_url(&self) -> String {
        format!("https://arxiv.org/html/{}", self.versioned())
    }

    #[must_use]
    pub fn pdf_url(&self) -> String {
        format!("https://arxiv.org/pdf/{}", self.versioned())
    }

    /// The LaTeX source package (a gzip tar, or a single gzip TeX file) for this version.
    #[must_use]
    pub fn eprint_url(&self) -> String {
        format!("https://arxiv.org/e-print/{}", self.versioned())
    }
}

/// Canonical `https://arxiv.org/abs/<id>` for a bare canonical id.
#[must_use]
pub fn abs_url(canonical_id: &str) -> String {
    format!("https://arxiv.org/abs/{canonical_id}")
}

/// Canonical `https://arxiv.org/pdf/<id>` for a bare canonical id.
#[must_use]
pub fn pdf_url(canonical_id: &str) -> String {
    format!("https://arxiv.org/pdf/{canonical_id}")
}

/// Normalises an identifier to its canonical form.
///
/// Accepts `2301.12345`, `2301.12345v2`, old style `hep-th/9901001` (with or without version),
/// an `arXiv:` prefix (any case), and `http(s)://arxiv.org|www.arxiv.org|export.arxiv.org/
/// {abs,pdf,html}/<id>` URLs with `.pdf`, query or fragment. Anything else is `BadId`.
///
/// Stricter than the reference, which accepted any string with a digit: this one checks the
/// YYMM month and the sequence width, and rejects foreign hosts.
///
/// # Errors
///
/// `BadId` for empty input, a non-arXiv host, or a shape that is not an arXiv id.
pub fn normalize_id(raw: &str) -> Result<ArxivId, QueryError> {
    let bad = || QueryError::BadId(raw.to_owned());
    let mut s = raw.trim();
    if s.get(..6).is_some_and(|p| p.eq_ignore_ascii_case("arxiv:")) {
        s = &s[6..];
    }
    let s = match strip_arxiv_url(s) {
        Ok(Some(id)) => id,
        Ok(None) => s,
        Err(()) => return Err(bad()),
    };
    let s = s.split(['?', '#']).next().unwrap_or("");
    let s = s.strip_suffix(".pdf").unwrap_or(s);
    let (body, version) = split_version(s).ok_or_else(bad)?;
    if valid_new(body) || valid_old(body) {
        Ok(ArxivId {
            id: body.to_owned(),
            version,
        })
    } else {
        Err(bad())
    }
}

/// Case-insensitive prefix strip that never panics on a non-boundary.
fn strip_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .map(|_| &s[prefix.len()..])
}

/// `Ok(Some(rest))` for an arXiv URL (rest is the id part), `Ok(None)` for a bare id,
/// `Err` for a URL on another host or of another kind.
fn strip_arxiv_url(s: &str) -> Result<Option<&str>, ()> {
    let has_scheme = s.contains("://");
    let rest = if has_scheme {
        strip_ci(s, "https://")
            .or_else(|| strip_ci(s, "http://"))
            .ok_or(())?
    } else {
        s
    };
    let host_rest = strip_ci(rest, "www.")
        .or_else(|| strip_ci(rest, "export."))
        .unwrap_or(rest);
    let Some(path) = strip_ci(host_rest, "arxiv.org/") else {
        return if has_scheme { Err(()) } else { Ok(None) };
    };
    ["abs/", "pdf/", "html/", "e-print/", "src/"]
        .iter()
        .find_map(|kind| strip_ci(path, kind))
        .map(Some)
        .ok_or(())
}

/// Splits a trailing `vN`. A `v` that is not followed only by digits belongs to the id
/// (`solv-int/...`). `None` for a bare trailing `v`.
fn split_version(s: &str) -> Option<(&str, Option<u32>)> {
    let Some(pos) = s.rfind('v') else {
        return Some((s, None));
    };
    let tail = &s[pos + 1..];
    if tail.is_empty() {
        return None;
    }
    if tail.bytes().all(|b| b.is_ascii_digit()) {
        let v: u32 = tail.parse().ok()?;
        Some((&s[..pos], Some(v)))
    } else {
        Some((s, None))
    }
}

fn all_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn valid_month(mm: &str) -> bool {
    mm.parse::<u32>().is_ok_and(|m| (1..=12).contains(&m))
}

/// `YYMM.NNNN` or `YYMM.NNNNN`.
fn valid_new(b: &str) -> bool {
    let Some((yymm, seq)) = b.split_once('.') else {
        return false;
    };
    yymm.len() == 4
        && all_digits(yymm)
        && valid_month(&yymm[2..])
        && (4..=5).contains(&seq.len())
        && all_digits(seq)
}

/// `archive/YYMMNNN` (archive may carry a `.subject`).
fn valid_old(b: &str) -> bool {
    let Some((archive, num)) = b.split_once('/') else {
        return false;
    };
    let archive_ok = archive
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphabetic)
        && archive
            .bytes()
            .all(|c| c.is_ascii_alphabetic() || c == b'-' || c == b'.');
    archive_ok && num.len() == 7 && all_digits(num) && valid_month(&num[2..4])
}

/// Normalises and de-duplicates ids, then splits them into request batches of `size`
/// (clamped to 1..=[`MAX_PAGE`]). Returns `(batches of canonical ids, rejected raw inputs)`.
#[must_use]
pub fn id_batches(raw: &[String], size: usize) -> (Vec<Vec<String>>, Vec<String>) {
    let size = size.clamp(1, MAX_PAGE as usize);
    let mut seen = std::collections::HashSet::new();
    let mut ids: Vec<String> = Vec::new();
    let mut rejected = Vec::new();
    for r in raw {
        match normalize_id(r) {
            Ok(id) => {
                if seen.insert(id.id.clone()) {
                    ids.push(id.id);
                }
            }
            Err(_) => rejected.push(r.clone()),
        }
    }
    let batches = ids.chunks(size).map(<[String]>::to_vec).collect();
    (batches, rejected)
}

/// The longest compiled expression this module accepts.
pub const MAX_COMPILED_LEN: usize = 1_000;

/// The fields a compiled expression may name.
const COMPILED_FIELDS: &[&str] = &[
    "all",
    "ti",
    "au",
    "abs",
    "co",
    "jr",
    "cat",
    "rn",
    "id",
    "submittedDate",
];

/// Validates an expression that was compiled elsewhere.
///
/// A compiled expression is one the planner wrote: it may name the fields
/// above, use quotes for phrases, use `AND`, `OR` and `ANDNOT`, and group with
/// parentheses. Anything else is refused, because the arXiv query parser reads
/// a field prefix as syntax and a stray bracket as an unbalanced group.
///
/// # Errors
///
/// [`QueryError::BadCompiled`] when the expression is empty, too long, names an
/// unknown field, has unbalanced parentheses or quotes, or carries a character
/// that has no meaning in the query language.
pub fn validate_compiled(expr: &str) -> Result<(), QueryError> {
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Err(QueryError::BadCompiled("the expression is empty".into()));
    }
    if trimmed.chars().count() > MAX_COMPILED_LEN {
        return Err(QueryError::BadCompiled(format!(
            "the expression is {} characters, over the cap of {MAX_COMPILED_LEN}",
            trimmed.chars().count()
        )));
    }
    for c in trimmed.chars() {
        if !(c.is_alphanumeric() || c.is_whitespace() || "()[]\"':_-.,+*".contains(c)) {
            return Err(QueryError::BadCompiled(format!(
                "the expression carries {c:?}, which the query language has no meaning for"
            )));
        }
    }
    // The fields the expression names must be ones the API knows.
    let mut rest = trimmed;
    while let Some(position) = rest.find(':') {
        let field = rest[..position]
            .rsplit(|c: char| !c.is_alphanumeric() && c != '_')
            .next()
            .unwrap_or("");
        if !COMPILED_FIELDS.contains(&field) {
            return Err(QueryError::BadCompiled(format!(
                "the expression names the unknown field {field:?}"
            )));
        }
        rest = &rest[position + 1..];
    }
    // Balanced parentheses and quotes.
    let mut depth = 0i32;
    let mut in_quotes = false;
    let mut escaped = false;
    for c in trimmed.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '(' => {
                if !in_quotes {
                    depth += 1;
                }
            }
            ')' => {
                if !in_quotes {
                    depth -= 1;
                    if depth < 0 {
                        return Err(QueryError::BadCompiled(
                            "the expression closes a group it never opened".into(),
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err(QueryError::BadCompiled(
            "the expression has an unclosed group".into(),
        ));
    }
    if in_quotes {
        return Err(QueryError::BadCompiled(
            "the expression has an unclosed quote".into(),
        ));
    }
    Ok(())
}

/// Builds a request from an expression that was compiled elsewhere.
///
/// This is the entry point for a planned query. The expression goes to the API
/// **as written**: it is not AND-joined, not escaped and not re-interpreted,
/// because a compiler has already decided what the query means.
///
/// # Errors
///
/// [`QueryError::BadCompiled`] when the expression does not validate.
pub fn build_compiled(
    expr: &str,
    categories: &[String],
    date_from: Option<&str>,
    date_to: Option<&str>,
    start: u32,
    max_results: u32,
    sort: SortBy,
) -> Result<ApiQuery, QueryError> {
    validate_compiled(expr)?;
    let mut q = expr.trim().to_owned();
    if !categories.is_empty() {
        let mut terms: Vec<String> = Vec::with_capacity(categories.len());
        for c in categories {
            if !valid_category(c) {
                return Err(QueryError::BadCategory(c.clone()));
            }
            terms.push(format!("cat:{c}"));
        }
        q = format!("({q}) AND ({})", terms.join(" OR "));
    }
    if let Some(from) = date_from {
        let bound = date_bound(from, "0000")?;
        q = format!("{q} AND submittedDate:[{bound} TO *]");
    }
    if let Some(to) = date_to {
        let bound = date_bound(to, "2359")?;
        q = format!("{q} AND submittedDate:[* TO {bound}]");
    }
    Ok(ApiQuery {
        search_query: q,
        start,
        max_results,
        sort,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(spec: SearchSpec) -> String {
        build_query(&spec)
            .map(|a| a.search_query)
            .unwrap_or_default()
    }

    #[test]
    fn plain_words_are_and_ed() {
        assert_eq!(
            q(SearchSpec::new("attention mechanism")),
            "attention AND mechanism"
        );
        assert_eq!(
            q(SearchSpec::new("GLiNER model NER")),
            "GLiNER AND model AND NER"
        );
    }

    #[test]
    fn quoted_phrase_stays_one_term() {
        assert_eq!(
            q(SearchSpec::new(r#"GLiNER "named entity recognition""#)),
            r#"GLiNER AND "named entity recognition""#
        );
        assert_eq!(
            q(SearchSpec::new(r#""named entity recognition""#)),
            r#""named entity recognition""#
        );
    }

    #[test]
    fn field_and_boolean_queries_are_untouched() {
        assert_eq!(q(SearchSpec::new("ti:attention")), "ti:attention");
        assert_eq!(
            q(SearchSpec::new("ti:attention AND au:vaswani")),
            "ti:attention AND au:vaswani"
        );
        assert_eq!(
            q(SearchSpec::new("attention OR transformer")),
            "attention OR transformer"
        );
        assert_eq!(
            q(SearchSpec::new("attention ANDNOT transformer")),
            "attention ANDNOT transformer"
        );
    }

    #[test]
    fn lucene_metacharacters_are_escaped_but_field_syntax_kept() {
        assert_eq!(sanitize_lucene("attention*"), "attention\\*");
        assert_eq!(sanitize_lucene("ti:attention"), "ti:attention");
        assert_eq!(
            sanitize_lucene("all:\"deep learning\""),
            "all:\"deep learning\""
        );
        assert_eq!(sanitize_lucene("1+1"), "1\\+1");
        assert_eq!(sanitize_lucene("(A AND B)"), "\\(A AND B\\)");
        assert_eq!(sanitize_lucene("a/b"), "a\\/b");
    }

    #[test]
    fn categories_are_or_ed_and_wrapped_with_the_user_text() {
        let mut s = SearchSpec::new("transformers");
        s.categories = vec!["cs.AI".into(), "cs.LG".into()];
        assert_eq!(q(s), "(transformers) AND (cat:cs.AI OR cat:cs.LG)");
    }

    #[test]
    fn explicit_or_cannot_bind_across_the_category_filter() {
        let mut s = SearchSpec::new("bert OR gpt");
        s.categories = vec!["cs.CL".into()];
        assert_eq!(q(s), "(bert OR gpt) AND (cat:cs.CL)");
    }

    #[test]
    fn bad_category_is_refused_before_it_reaches_the_query() {
        let mut s = SearchSpec::new("x");
        s.categories = vec!["cs.AI) OR (all:secret".into()];
        assert!(matches!(build_query(&s), Err(QueryError::BadCategory(_))));
        for ok in ["hep-th", "cond-mat.str-el", "q-bio.NC", "math.GT"] {
            assert!(valid_category(ok), "{ok}");
        }
        for bad in ["", "cs.", ".AI", "cs1", "cs.AI.x", "cs AI"] {
            assert!(!valid_category(bad), "{bad}");
        }
    }

    #[test]
    fn dates_become_submitted_date_ranges_with_inclusive_end_of_day() {
        let mut s = SearchSpec::new("bert");
        s.date_from = Some("2020-01-01".into());
        s.date_to = Some("2020-12-31".into());
        s.sort = SortBy::SubmittedDate;
        let a = build_query(&s).expect("valid dates");
        assert_eq!(
            a.search_query,
            "(bert) AND submittedDate:[202001010000 TO 202012312359]"
        );
        assert_eq!(a.sort, SortBy::SubmittedDate);
    }

    #[test]
    fn open_ended_date_range_uses_wildcard() {
        let mut s = SearchSpec::new("bert");
        s.date_to = Some("2020-06-30".into());
        assert_eq!(q(s), "(bert) AND submittedDate:[* TO 202006302359]");
    }

    #[test]
    fn invalid_dates_are_refused() {
        for bad in [
            "2020/01/01",
            "2020-13-01",
            "2020-02-30",
            "2020-1-01",
            "20x0-01-01",
            "2020-01-00",
            "",
        ] {
            assert!(date_bound(bad, "0000").is_err(), "{bad}");
        }
        assert!(date_bound("2024-02-29", "0000").is_ok());
        assert!(date_bound("2023-02-29", "0000").is_err());
    }

    #[test]
    fn empty_query_is_refused() {
        assert_eq!(
            build_query(&SearchSpec::new("   ")),
            Err(QueryError::EmptyQuery)
        );
    }

    #[test]
    fn max_results_is_clamped_to_one_through_fifty() {
        let mut s = SearchSpec::new("x");
        s.max_results = 200;
        assert_eq!(build_query(&s).map(|a| a.max_results), Ok(50));
        s.max_results = 0;
        assert_eq!(build_query(&s).map(|a| a.max_results), Ok(1));
    }

    #[test]
    fn url_percent_encodes_every_parameter() {
        let a = build_query(&SearchSpec::new("a+b c")).expect("valid");
        let url = a.url();
        assert!(
            url.starts_with("https://export.arxiv.org/api/query?search_query=a%5C%2Bb%20AND%20c")
        );
        assert!(url.ends_with("&start=0&max_results=10&sortBy=relevance&sortOrder=descending"));
        assert!(!url.contains(' '));
    }

    #[test]
    fn sort_parses_and_rejects() {
        assert_eq!(SortBy::parse("date"), Ok(SortBy::SubmittedDate));
        assert_eq!(SortBy::parse(""), Ok(SortBy::Relevance));
        assert_eq!(SortBy::parse("Relevance"), Ok(SortBy::Relevance));
        assert!(matches!(
            SortBy::parse("popular"),
            Err(QueryError::BadSort(_))
        ));
    }

    #[test]
    fn id_bare_and_versioned() {
        assert_eq!(
            normalize_id("2103.12345").map(|i| i.id),
            Ok("2103.12345".into())
        );
        let v = normalize_id("2103.12345v2").expect("versioned");
        assert_eq!((v.id.as_str(), v.version), ("2103.12345", Some(2)));
        assert_eq!(
            normalize_id("2103.1234").map(|i| i.id),
            Ok("2103.1234".into())
        );
    }

    #[test]
    fn id_prefix_is_case_insensitive() {
        assert_eq!(
            normalize_id("arxiv:2103.12345").map(|i| i.id),
            Ok("2103.12345".into())
        );
        assert_eq!(
            normalize_id("ArXiv:2103.12345").map(|i| i.id),
            Ok("2103.12345".into())
        );
        assert_eq!(
            normalize_id("  arXiv:2103.12345v1 ").map(|i| i.id),
            Ok("2103.12345".into())
        );
    }

    #[test]
    fn id_old_style_with_and_without_version() {
        let a = normalize_id("hep-th/9901001").expect("old style");
        assert_eq!((a.id.as_str(), a.version), ("hep-th/9901001", None));
        let b = normalize_id("math.GT/0309136v3").expect("old style versioned");
        assert_eq!((b.id.as_str(), b.version), ("math.GT/0309136", Some(3)));
        assert_eq!(
            normalize_id("solv-int/9901001").map(|i| i.id),
            Ok("solv-int/9901001".into())
        );
    }

    #[test]
    fn id_urls_abs_pdf_html() {
        for raw in [
            "https://arxiv.org/abs/2103.12345v1",
            "http://arxiv.org/abs/2103.12345",
            "https://www.arxiv.org/pdf/2103.12345v4.pdf",
            "https://export.arxiv.org/abs/2103.12345?context=cs",
            "https://arxiv.org/html/2103.12345#S3",
            "arxiv.org/abs/2103.12345",
        ] {
            assert_eq!(
                normalize_id(raw).map(|i| i.id),
                Ok("2103.12345".into()),
                "{raw}"
            );
        }
        assert_eq!(
            normalize_id("https://arxiv.org/abs/hep-th/9901001v2").map(|i| i.id),
            Ok("hep-th/9901001".into())
        );
    }

    #[test]
    fn id_rejects_foreign_hosts_and_bad_shapes() {
        for bad in [
            "",
            "   ",
            "https://example.com/abs/2103.12345",
            "https://arxiv.org.evil.test/abs/2103.12345",
            "https://arxiv.org/list/cs.AI/recent",
            "2103",
            "2113.12345",
            "2103.123",
            "2103.123456",
            "abc123",
            "2103.12345v",
            "hep-th/990100",
            "9901/9901001",
            "hep-th/99010011",
        ] {
            assert!(normalize_id(bad).is_err(), "accepted {bad:?}");
        }
    }

    #[test]
    fn id_never_panics_on_multibyte_input() {
        for s in ["arxiv:é", "éééééééé", "https://é.org/abs/x", "2103.1234é"] {
            assert!(normalize_id(s).is_err(), "{s}");
        }
    }

    #[test]
    fn id_batches_dedupes_splits_and_reports_rejects() {
        let raw: Vec<String> = [
            "2103.12345",
            "arxiv:2103.12345v2",
            "bogus",
            "hep-th/9901001",
            "2104.00001",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let (batches, rejected) = id_batches(&raw, 2);
        assert_eq!(
            batches,
            vec![
                vec!["2103.12345".to_owned(), "hep-th/9901001".to_owned()],
                vec!["2104.00001".to_owned()],
            ]
        );
        assert_eq!(rejected, vec!["bogus".to_owned()]);
    }

    #[test]
    fn id_list_url_joins_and_encodes() {
        let u = id_list_url(&["2103.12345".into(), "hep-th/9901001".into()]);
        assert_eq!(
            u,
            "https://export.arxiv.org/api/query?id_list=2103.12345%2Chep-th%2F9901001&max_results=2"
        );
    }

    #[test]
    fn urls_follow_the_requested_version() {
        let id = normalize_id("2103.12345v2").expect("valid");
        assert_eq!(id.versioned(), "2103.12345v2");
        assert_eq!(id.abs_url(), "https://arxiv.org/abs/2103.12345v2");
        assert_eq!(id.html_url(), "https://arxiv.org/html/2103.12345v2");
        assert_eq!(id.pdf_url(), "https://arxiv.org/pdf/2103.12345v2");
        assert_eq!(id.eprint_url(), "https://arxiv.org/e-print/2103.12345v2");
        // the canonical id used for metadata lookups never carries the version
        assert_eq!(id.id, "2103.12345");
    }

    #[test]
    fn a_bare_id_asks_for_the_latest_version() {
        let id = normalize_id("2103.12345").expect("valid");
        assert_eq!(id.versioned(), "2103.12345");
        assert_eq!(id.abs_url(), "https://arxiv.org/abs/2103.12345");
        assert_eq!(id.pdf_url(), "https://arxiv.org/pdf/2103.12345");
        let old = normalize_id("hep-th/9901001v3").expect("valid");
        assert_eq!(old.pdf_url(), "https://arxiv.org/pdf/hep-th/9901001v3");
        assert_eq!(
            old.eprint_url(),
            "https://arxiv.org/e-print/hep-th/9901001v3"
        );
    }

    #[test]
    fn source_and_eprint_urls_are_accepted_as_ids() {
        for u in [
            "https://arxiv.org/e-print/2103.12345v2",
            "https://arxiv.org/src/2103.12345",
            "https://export.arxiv.org/e-print/hep-th/9901001",
        ] {
            assert!(normalize_id(u).is_ok(), "{u}");
        }
    }
}
