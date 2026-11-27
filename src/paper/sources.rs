//! The two metadata services behind `webfold paper`: OpenAlex (the citation graph) and Crossref
//! (the fallback for a DOI OpenAlex does not hold). Pure: URL builders and parsers over the JSON
//! the services return. Nothing here touches the network.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::Value;

use crate::search::resolve::enc;

pub const OPENALEX_HOST: &str = "api.openalex.org";
pub const CROSSREF_HOST: &str = "api.crossref.org";

/// Fields asked for on the paper itself.
const SELECT_WORK: &str = "id,doi,title,publication_year,publication_date,type,cited_by_count,\
referenced_works_count,authorships,primary_location,open_access,ids,abstract_inverted_index,\
referenced_works,related_works";
/// Fields asked for on every listed paper.
const SELECT_BRIEF: &str = "id,doi,title,publication_year,cited_by_count,ids";

/// Most OpenAlex ids one `filter=openalex:A|B|…` request carries.
pub const BATCH: usize = 50;
/// Largest page OpenAlex serves.
pub const PAGE: usize = 200;

/// A paper in full.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Paper {
    /// `openalex` or `crossref` or `arxiv`: which service this record came from.
    pub source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub openalex_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doi: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arxiv: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pmid: Option<String>,
    pub title: String,
    pub authors: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub venue: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abstract_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cited_by_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub references_count: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdf_url: Option<String>,
    /// OpenAlex ids of the works this one cites. Not serialised: [`Listing`] carries the result.
    #[serde(skip)]
    pub referenced_works: Vec<String>,
    /// OpenAlex ids of the works OpenAlex computes as related. Not serialised.
    #[serde(skip)]
    pub related_works: Vec<String>,
}

/// A paper in a list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Brief {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub openalex_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doi: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arxiv: Option<String>,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub year: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cited_by_count: Option<u64>,
}

/// One page of a works list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// Total matching works, across every page.
    pub total: u64,
    pub next_cursor: Option<String>,
    pub items: Vec<Brief>,
}

/// A response that could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError(pub String);

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ParseError {}

fn key_param(key: Option<&str>) -> String {
    key.map(|k| format!("&api_key={}", enc(k)))
        .unwrap_or_default()
}

/// The paper itself, by DOI.
#[must_use]
pub fn work_url(doi: &str, key: Option<&str>) -> String {
    format!(
        "https://{OPENALEX_HOST}/works/doi:{}?select={SELECT_WORK}{}",
        enc(doi),
        key_param(key)
    )
}

/// One page of the works that cite `openalex_id`. Start with cursor `*`.
#[must_use]
pub fn cited_by_url(openalex_id: &str, cursor: &str, per_page: usize, key: Option<&str>) -> String {
    format!(
        "https://{OPENALEX_HOST}/works?filter=cites:{}&per-page={}&select={SELECT_BRIEF}&cursor={}{}",
        enc(openalex_id),
        per_page.clamp(1, PAGE),
        enc(cursor),
        key_param(key)
    )
}

/// Several works by OpenAlex id, at most [`BATCH`].
#[must_use]
pub fn batch_url(ids: &[String], key: Option<&str>) -> String {
    let ids = &ids[..ids.len().min(BATCH)];
    format!(
        "https://{OPENALEX_HOST}/works?filter=openalex:{}&per-page={}&select={SELECT_BRIEF}{}",
        ids.join("|"),
        ids.len().max(1),
        key_param(key)
    )
}

/// The Crossref record for a DOI.
#[must_use]
pub fn crossref_url(doi: &str) -> String {
    format!("https://{CROSSREF_HOST}/works/{}", enc(doi))
}

/// `https://openalex.org/W123` → `W123`.
#[must_use]
pub fn short_id(url_or_id: &str) -> String {
    url_or_id.rsplit('/').next().unwrap_or(url_or_id).to_owned()
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// `https://doi.org/10.1/x` → `10.1/x`.
fn bare_doi(s: &str) -> String {
    s.trim_start_matches("https://doi.org/")
        .trim_start_matches("http://doi.org/")
        .to_ascii_lowercase()
}

/// `https://arxiv.org/abs/2607.15832` → `2607.15832`.
fn bare_arxiv(s: &str) -> String {
    s.trim_start_matches("https://arxiv.org/abs/")
        .trim_start_matches("http://arxiv.org/abs/")
        .to_owned()
}

fn id_list(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(short_id).collect())
        .unwrap_or_default()
}

/// Rebuilds the abstract from OpenAlex's inverted index (word → positions).
#[must_use]
pub fn abstract_from_inverted(index: &Value) -> Option<String> {
    let map = index.as_object()?;
    let mut slots: HashMap<usize, &str> = HashMap::new();
    let mut max = None::<usize>;
    for (word, positions) in map {
        for p in positions.as_array()? {
            let p = usize::try_from(p.as_u64()?).ok()?;
            slots.insert(p, word.as_str());
            max = Some(max.map_or(p, |m| m.max(p)));
        }
    }
    let max = max?;
    let words: Vec<&str> = (0..=max).filter_map(|i| slots.get(&i).copied()).collect();
    (!words.is_empty()).then(|| words.join(" "))
}

fn brief_of(w: &Value) -> Brief {
    let ids = w.get("ids").unwrap_or(&Value::Null);
    Brief {
        openalex_id: text(w, "id").map(|s| short_id(&s)),
        doi: text(w, "doi").map(|s| bare_doi(&s)),
        arxiv: text(ids, "arxiv").map(|s| bare_arxiv(&s)),
        title: text(w, "title").unwrap_or_default(),
        year: w.get("publication_year").and_then(Value::as_i64),
        cited_by_count: w.get("cited_by_count").and_then(Value::as_u64),
    }
}

fn parse_json(body: &str, what: &str) -> Result<Value, ParseError> {
    serde_json::from_str(body).map_err(|e| {
        let head: String = body.trim_start().chars().take(60).collect();
        let hint = if head.starts_with('<') {
            " (the response is HTML, not JSON: a block page or a challenge)"
        } else {
            ""
        };
        ParseError(format!("{what}: not JSON: {e}{hint}"))
    })
}

/// Reads OpenAlex's `works/{id}` response.
///
/// # Errors
///
/// `ParseError` when the body is not JSON or carries no work id.
pub fn parse_work(body: &str) -> Result<Paper, ParseError> {
    let v = parse_json(body, "OpenAlex work")?;
    let id =
        text(&v, "id").ok_or_else(|| ParseError("OpenAlex work: no id in the response".into()))?;
    let ids = v.get("ids").unwrap_or(&Value::Null);
    let loc = v.get("primary_location").unwrap_or(&Value::Null);
    let authors = v
        .get("authorships")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.get("author")?.get("display_name")?.as_str())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let oa_pdf = v
        .get("open_access")
        .and_then(|o| text(o, "oa_url"))
        .or_else(|| text(loc, "pdf_url"));
    Ok(Paper {
        source: "openalex",
        openalex_id: Some(short_id(&id)),
        doi: text(&v, "doi").map(|s| bare_doi(&s)),
        arxiv: text(ids, "arxiv").map(|s| bare_arxiv(&s)),
        pmid: text(ids, "pmid").map(|s| s.rsplit('/').next().unwrap_or(&s).to_owned()),
        title: text(&v, "title").unwrap_or_default(),
        authors,
        year: v.get("publication_year").and_then(Value::as_i64),
        date: text(&v, "publication_date"),
        venue: loc.get("source").and_then(|s| text(s, "display_name")),
        kind: text(&v, "type"),
        abstract_text: v
            .get("abstract_inverted_index")
            .and_then(abstract_from_inverted),
        cited_by_count: v.get("cited_by_count").and_then(Value::as_u64),
        references_count: v.get("referenced_works_count").and_then(Value::as_u64),
        pdf_url: oa_pdf,
        referenced_works: id_list(&v, "referenced_works"),
        related_works: id_list(&v, "related_works"),
    })
}

/// Reads an OpenAlex works list (a cited-by page or a batch lookup).
///
/// # Errors
///
/// `ParseError` when the body is not JSON or has no `results` array.
pub fn parse_page(body: &str) -> Result<Page, ParseError> {
    let v = parse_json(body, "OpenAlex works list")?;
    let results = v.get("results").and_then(Value::as_array).ok_or_else(|| {
        ParseError("OpenAlex works list: no results array in the response".into())
    })?;
    let meta = v.get("meta").unwrap_or(&Value::Null);
    Ok(Page {
        total: meta
            .get("count")
            .and_then(Value::as_u64)
            .unwrap_or(results.len() as u64),
        next_cursor: text(meta, "next_cursor"),
        items: results.iter().map(brief_of).collect(),
    })
}

/// Reads Crossref's `works/{doi}` response. Crossref holds metadata and counts, not the graph.
///
/// # Errors
///
/// `ParseError` when the body is not JSON or carries no `message`.
pub fn parse_crossref(body: &str) -> Result<Paper, ParseError> {
    let v = parse_json(body, "Crossref work")?;
    let m = v
        .get("message")
        .ok_or_else(|| ParseError("Crossref work: no message in the response".into()))?;
    let first = |key: &str| {
        m.get(key)
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let authors = m
        .get("author")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|x| {
                    let given = text(x, "given").unwrap_or_default();
                    let family = text(x, "family")
                        .or_else(|| text(x, "name"))
                        .unwrap_or_default();
                    format!("{given} {family}").trim().to_owned()
                })
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let parts = m
        .get("issued")
        .and_then(|i| i.get("date-parts"))
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_array);
    Ok(Paper {
        source: "crossref",
        doi: text(m, "DOI").map(|s| s.to_ascii_lowercase()),
        title: first("title").unwrap_or_default(),
        authors,
        year: parts.and_then(|p| p.first()).and_then(Value::as_i64),
        venue: first("container-title"),
        kind: text(m, "type"),
        abstract_text: text(m, "abstract").map(|a| strip_tags(&a)),
        cited_by_count: m.get("is-referenced-by-count").and_then(Value::as_u64),
        references_count: m.get("references-count").and_then(Value::as_u64),
        ..Paper::default()
    })
}

/// Crossref abstracts are JATS XML; keep the text.
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: &str = include_str!("../../tests/fixtures/paper/openalex_work.json");
    const CITED_BY: &str = include_str!("../../tests/fixtures/paper/openalex_citedby_page.json");
    const BATCH_BODY: &str = include_str!("../../tests/fixtures/paper/openalex_batch.json");
    const CROSSREF: &str = include_str!("../../tests/fixtures/paper/crossref_work.json");

    #[test]
    fn the_real_openalex_work_parses_with_its_graph_ids() {
        let p = parse_work(WORK).expect("real response");
        assert_eq!(p.source, "openalex");
        assert_eq!(p.openalex_id.as_deref(), Some("W7169810144"));
        assert_eq!(p.doi.as_deref(), Some("10.1073/pnas.2624491123"));
        assert_eq!(p.arxiv.as_deref(), Some("2607.15832"));
        assert_eq!(p.title, "A zero-one law for one-shot system identification");
        assert_eq!(p.year, Some(2026));
        assert_eq!(
            p.venue.as_deref(),
            Some("Proceedings of the National Academy of Sciences")
        );
        assert!(
            p.authors.iter().any(|a| a.contains("Townsend")),
            "{:?}",
            p.authors
        );
        assert_eq!(p.references_count, Some(30));
        assert_eq!(
            p.referenced_works.len(),
            30,
            "every reference id is kept, short form"
        );
        assert!(p.referenced_works.iter().all(|w| w.starts_with('W')));
        assert!(!p.related_works.is_empty());
        let a = p
            .abstract_text
            .expect("abstract rebuilt from the inverted index");
        assert!(
            a.starts_with("Can a model be identified from one experiment?"),
            "{a}"
        );
    }

    #[test]
    fn the_inverted_index_rebuilds_in_position_order() {
        let idx: Value = serde_json::json!({"world":[1],"hello":[0],"again":[2,3]});
        assert_eq!(
            abstract_from_inverted(&idx).as_deref(),
            Some("hello world again again")
        );
        assert_eq!(abstract_from_inverted(&Value::Null), None);
        assert_eq!(abstract_from_inverted(&serde_json::json!({})), None);
    }

    #[test]
    fn a_cited_by_page_carries_the_total_and_the_cursor() {
        let page = parse_page(CITED_BY).expect("real response");
        assert!(page.total > 1000, "a heavily cited paper: {}", page.total);
        assert_eq!(page.items.len(), 3);
        assert!(page.next_cursor.is_some(), "more pages follow");
        assert!(page
            .items
            .iter()
            .all(|b| b.openalex_id.is_some() && !b.title.is_empty()));
    }

    #[test]
    fn a_batch_lookup_returns_the_asked_for_works() {
        let page = parse_page(BATCH_BODY).expect("real response");
        let got: Vec<_> = page
            .items
            .iter()
            .filter_map(|b| b.openalex_id.clone())
            .collect();
        for want in ["W1826745533", "W1979769287", "W2049176462"] {
            assert!(got.iter().any(|g| g == want), "{want} missing from {got:?}");
        }
    }

    #[test]
    fn the_crossref_fallback_reads_metadata_and_counts() {
        let p = parse_crossref(CROSSREF).expect("real response");
        assert_eq!(p.source, "crossref");
        assert_eq!(p.doi.as_deref(), Some("10.1073/pnas.2624491123"));
        assert_eq!(p.title, "A zero-one law for one-shot system identification");
        assert!(p.authors.len() >= 4, "{:?}", p.authors);
        assert!(p.abstract_text.is_some_and(|a| !a.contains('<')));
        assert!(p.references_count.is_some());
    }

    #[test]
    fn a_block_page_is_named_as_html_not_as_a_json_fault() {
        let e = parse_work("<!DOCTYPE html><title>Just a moment...</title>").expect_err("html");
        assert!(e.0.contains("HTML"), "{e}");
        let e = parse_page("<html>").expect_err("html");
        assert!(e.0.contains("HTML"), "{e}");
    }

    #[test]
    fn a_work_without_an_id_is_refused_not_defaulted() {
        assert!(parse_work(r#"{"title":"x"}"#).is_err());
        assert!(parse_page(r#"{"meta":{}}"#).is_err());
    }

    #[test]
    fn urls_carry_the_filter_cursor_and_key() {
        let u = cited_by_url("W1", "*", 9999, Some("k"));
        assert!(u.contains("filter=cites:W1"), "{u}");
        assert!(u.contains("per-page=200"), "page size is clamped: {u}");
        assert!(u.contains("cursor=%2A") || u.contains("cursor=*"), "{u}");
        assert!(u.ends_with("&api_key=k"), "{u}");
        assert!(!cited_by_url("W1", "*", 5, None).contains("api_key"));
        let ids: Vec<String> = (0..60).map(|i| format!("W{i}")).collect();
        let b = batch_url(&ids, None);
        assert_eq!(
            b.matches('|').count(),
            BATCH - 1,
            "a batch holds at most {BATCH}"
        );
        assert!(work_url("10.1073/pnas.2624491123", None)
            .contains("works/doi:10.1073/pnas.2624491123?"));
    }
}
