//! JSON-record ingestion for the persistent index.
//!
//! A crawl indexes HTML pages; this path indexes a source that already
//! publishes its records as JSON, one index document per record. The first
//! adapter is the DevEx Compass dataset (HASEL, University of Zurich): a
//! `data.json` of metric and taxonomy records, a `source_ids.json` mapping the
//! reference numbers the records cite to names and URLs, and the site sitemap,
//! which says which metrics have their own canonical `/library/<slug>-metric.html`
//! page.
//!
//! The output is `webfold-index-jsonl-v1` records, the same shape the crawl
//! writes, plus the record fields a page does not have (`name`, `aliases`,
//! `source`, `attribution`, `license`, `fetched_at_ms`, resolved `related` /
//! `companies` / `research`). Readers that do not know the extra fields ignore
//! them. The index is internal: it is for search and citation, and every
//! record carries the canonical URL and the attribution to cite.

use crate::fetch::{FetchBackend, FetchOptions};
use serde_json::{json, Value};
use std::collections::HashMap;

pub const FORMAT: &str = "webfold-index-jsonl-v1";
pub const SOURCE_TAG: &str = "devexcompass";
pub const SITE_BASE: &str = "https://devexcompass.com";
pub const DATA_URL: &str = "https://devexcompass.com/data/data.json";
pub const SOURCE_IDS_URL: &str = "https://devexcompass.com/data/source_ids.json";
pub const SITEMAP_URL: &str = "https://devexcompass.com/sitemap.xml";
pub const ATTRIBUTION: &str =
    "DevEx Compass, HASEL, University of Zurich (Meyer, Meyer, Murphy & Fritz)";
/// The site publishes `/LICENSE` (MIT, (c) 2026 the authors above, HASEL UZH).
pub const LICENSE: &str = "MIT (https://devexcompass.com/LICENSE)";

/// A cited reference (a company or a research source) resolved through `source_ids.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceRef {
    pub ref_number: String,
    pub name: String,
    pub url: String,
}

/// A related metric, resolved to its name and URL.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelatedRef {
    pub id: u64,
    pub name: String,
    pub url: String,
}

/// One metric record, ready to be written as an index document.
#[derive(Clone, Debug)]
pub struct MetricDoc {
    pub id: u64,
    pub name: String,
    pub url: String,
    /// True when `url` is the metric's own library page (it is in the sitemap).
    pub canonical_page: bool,
    pub aliases: Vec<String>,
    pub body: String,
    pub related: Vec<RelatedRef>,
    pub companies: Vec<SourceRef>,
    pub research: Vec<SourceRef>,
}

/// Result of parsing the dataset.
#[derive(Debug)]
pub struct Parsed {
    pub metrics: Vec<MetricDoc>,
    /// Records without a description/type: taxonomy nodes, not metrics.
    pub taxonomy_nodes: usize,
    /// Reference numbers (and related ids) that did not resolve.
    pub unresolved: Vec<String>,
}

/// Lower-case alphanumeric words joined by one space. No length filter: this
/// is the exact-name key, so `DAU/WAU/MAU for AI tools` keeps its `ai`.
pub fn normalize_name(s: &str) -> String {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// `Change Failure Rate` -> `change-failure-rate`.
pub fn slugify(name: &str) -> String {
    normalize_name(name).replace(' ', "-")
}

/// Boost an index record's score by how exactly the query names it: the
/// record's own name beats any alias, and both beat plain term matching.
/// Records without a `name` field (ordinary crawled pages) get 0.
pub fn exact_name_boost(record: &Value, query: &str) -> f64 {
    let q = normalize_name(query);
    if q.is_empty() {
        return 0.0;
    }
    if record
        .get("name")
        .and_then(Value::as_str)
        .is_some_and(|n| normalize_name(n) == q)
    {
        return 1_000_000.0;
    }
    let alias_hit = record
        .get("aliases")
        .and_then(Value::as_array)
        .is_some_and(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .any(|n| normalize_name(n) == q)
        });
    if alias_hit {
        100_000.0
    } else {
        0.0
    }
}

fn data_url_for(id: u64) -> String {
    format!("{DATA_URL}#{id}")
}

/// `<loc>` values of a sitemap, by plain scan (no XML dependency needed for this shape).
pub fn sitemap_locs(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<loc>") {
        rest = &rest[i + 5..];
        let Some(j) = rest.find("</loc>") else { break };
        out.push(rest[..j].trim().to_string());
        rest = &rest[j + 6..];
    }
    out
}

fn split_ids(v: Option<&Value>) -> Vec<String> {
    let Some(s) = v.and_then(Value::as_str) else {
        return Vec::new();
    };
    s.split(';')
        .map(str::trim)
        .filter(|p| !p.is_empty() && *p != "-")
        .map(str::to_string)
        .collect()
}

fn str_field<'a>(r: &'a Value, k: &str) -> &'a str {
    r.get(k).and_then(Value::as_str).unwrap_or("").trim()
}

/// Parse the dataset. A record with a `type` and a `description` is a metric;
/// every other record is a taxonomy node (a category, not a metric).
pub fn parse_devex(data: &str, source_ids: &str, sitemap: &str) -> Result<Parsed, String> {
    let records: Vec<Value> =
        serde_json::from_str(data).map_err(|e| format!("data.json is not a JSON array: {e}"))?;
    let refs: Vec<Value> = serde_json::from_str(source_ids)
        .map_err(|e| format!("source_ids.json is not a JSON array: {e}"))?;
    let mut by_ref: HashMap<String, SourceRef> = HashMap::new();
    for r in &refs {
        let n = str_field(r, "ref_number");
        if n.is_empty() {
            continue;
        }
        by_ref.insert(
            n.to_string(),
            SourceRef {
                ref_number: n.to_string(),
                name: str_field(r, "ref_name").to_string(),
                url: str_field(r, "ref_link").to_string(),
            },
        );
    }
    let pages: std::collections::HashSet<String> = sitemap_locs(sitemap).into_iter().collect();
    let is_metric = |r: &Value| r.get("type").is_some() && r.get("description").is_some();

    // Pass 1: name and URL per metric id, so related ids resolve to names/URLs.
    let mut name_url: HashMap<u64, (String, String, bool)> = HashMap::new();
    for r in records.iter().filter(|r| is_metric(r)) {
        let (Some(id), name) = (r.get("id").and_then(Value::as_u64), str_field(r, "name")) else {
            continue;
        };
        let page = format!("{SITE_BASE}/library/{}-metric.html", slugify(name));
        let canonical = pages.contains(&page);
        let url = if canonical { page } else { data_url_for(id) };
        name_url.insert(id, (name.to_string(), url, canonical));
    }

    let mut metrics = Vec::new();
    let mut unresolved = Vec::new();
    let mut taxonomy_nodes = 0;
    for r in &records {
        if !is_metric(r) {
            taxonomy_nodes += 1;
            continue;
        }
        let Some(id) = r.get("id").and_then(Value::as_u64) else {
            continue;
        };
        let Some((name, url, canonical_page)) = name_url.get(&id).cloned() else {
            continue;
        };
        let aliases: Vec<String> = str_field(r, "alsoknownas")
            .split(';')
            .map(str::trim)
            .filter(|a| !a.is_empty() && *a != "-")
            .map(str::to_string)
            .collect();
        let mut related = Vec::new();
        for rid in split_ids(r.get("related_metrics")) {
            match rid
                .parse::<u64>()
                .ok()
                .and_then(|n| name_url.get(&n).map(|v| (n, v)))
            {
                Some((n, (rn, ru, _))) => related.push(RelatedRef {
                    id: n,
                    name: rn.clone(),
                    url: ru.clone(),
                }),
                None => unresolved.push(format!("metric {id}: related {rid}")),
            }
        }
        let mut resolve = |key: &str| -> Vec<SourceRef> {
            let mut out = Vec::new();
            for n in split_ids(r.get(key)) {
                match by_ref.get(&n) {
                    Some(s) => out.push(s.clone()),
                    None => unresolved.push(format!("metric {id}: {key} {n}")),
                }
            }
            out
        };
        let companies = resolve("company");
        let research = resolve("research");
        let mut body = format!("# {name}\n");
        if !aliases.is_empty() {
            body.push_str(&format!("Also known as: {}\n", aliases.join("; ")));
        }
        body.push_str(&format!("{}\n", str_field(r, "description")));
        for (label, key) in [
            ("Outcome goals", "outcome_goals"),
            ("Ease of collection", "ease_of_collection"),
            ("Type", "type"),
            ("AI-specific category", "ai_specific_category"),
        ] {
            let v = str_field(r, key);
            if !v.is_empty() {
                body.push_str(&format!("{label}: {v}\n"));
            }
        }
        if !related.is_empty() {
            let names: Vec<&str> = related.iter().map(|x| x.name.as_str()).collect();
            body.push_str(&format!("Related metrics: {}\n", names.join("; ")));
        }
        metrics.push(MetricDoc {
            id,
            name,
            url,
            canonical_page,
            aliases,
            body,
            related,
            companies,
            research,
        });
    }
    Ok(Parsed {
        metrics,
        taxonomy_nodes,
        unresolved,
    })
}

fn refs_json(v: &[SourceRef]) -> Vec<Value> {
    v.iter()
        .map(|s| json!({"ref": s.ref_number, "name": s.name, "url": s.url}))
        .collect()
}

/// One `webfold-index-jsonl-v1` document for a metric.
pub fn metric_record(doc: &MetricDoc, fetched_at_ms: u64) -> Value {
    let mut tf: HashMap<String, u32> = HashMap::new();
    let mut total = 0u64;
    // The name and aliases count twice: a metric is mostly *about* its name.
    let weighted = format!(
        "{} {} {} {}",
        doc.name,
        doc.aliases.join(" "),
        doc.body,
        doc.name
    );
    for t in super::tokenize(&weighted) {
        *tf.entry(t).or_insert(0) += 1;
        total += 1;
    }
    let mut terms: Vec<(String, u32)> = tf.into_iter().collect();
    terms.sort();
    let terms: Vec<Value> = terms.into_iter().map(|(t, c)| json!([t, c])).collect();
    json!({
        "format": FORMAT,
        "kind": "metric",
        "source": SOURCE_TAG,
        "source_seed": DATA_URL,
        "record_id": doc.id,
        "url": doc.url,
        "canonical_page": doc.canonical_page,
        "title": doc.name,
        "name": doc.name,
        "aliases": doc.aliases,
        "attribution": ATTRIBUTION,
        "license": LICENSE,
        "terms": total,
        "term_freq": terms,
        "related": doc.related.iter()
            .map(|r| json!({"id": r.id, "name": r.name, "url": r.url}))
            .collect::<Vec<_>>(),
        "companies": refs_json(&doc.companies),
        "research": refs_json(&doc.research),
        "outlinks": [],
        "markdown_bytes": doc.body.len(),
        "crawled_at_ms": fetched_at_ms,
        "fetched_at_ms": fetched_at_ms,
        "markdown": doc.body
    })
}

/// One ranked hit over a slice of index records.
#[derive(Clone, Debug)]
pub struct RecordHit {
    /// Position in the slice that was searched.
    pub index: usize,
    pub score: f64,
    pub matches: u64,
    /// The exact-name boost that was applied (0 when the query does not name the record).
    pub name_boost: f64,
}

fn record_term_count(record: &Value, term: &str) -> Option<u64> {
    let rows = record.get("term_freq")?.as_array()?;
    Some(
        rows.iter()
            .filter(|r| r.get(0).and_then(Value::as_str) == Some(term))
            .filter_map(|r| r.get(1).and_then(Value::as_u64))
            .sum(),
    )
}

/// Rank `records` for `query`: term matches over `ln(1 + total terms)` (the
/// crawl index's own score) plus [`exact_name_boost`], so a record the query
/// names exactly comes first. Records with no term match are not returned.
pub fn rank_records(records: &[Value], query: &str, top: usize) -> Vec<RecordHit> {
    let terms: Vec<String> = super::tokenize(query).collect();
    let mut hits = Vec::new();
    for (index, r) in records.iter().enumerate() {
        let markdown = r.get("markdown").and_then(Value::as_str).unwrap_or("");
        let has_tf = r
            .get("term_freq")
            .and_then(Value::as_array)
            .is_some_and(|a| !a.is_empty());
        let matches: u64 = if has_tf {
            terms
                .iter()
                .map(|t| record_term_count(r, t).unwrap_or(0))
                .sum()
        } else {
            let hay = markdown.to_lowercase();
            terms
                .iter()
                .map(|t| hay.matches(t.as_str()).count() as u64)
                .sum()
        };
        if matches == 0 {
            continue;
        }
        let total = super::tokenize(markdown).count().max(1) as f64;
        let boost = exact_name_boost(r, query);
        hits.push(RecordHit {
            index,
            score: matches as f64 / total.ln_1p() + boost,
            matches,
            name_boost: boost,
        });
    }
    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    hits.truncate(top);
    hits
}

async fn get<B: FetchBackend + ?Sized>(backend: &B, url: &str) -> Result<String, String> {
    let opts = FetchOptions {
        follow_redirects: true,
        max_redirects: 5,
        timeout_ms: 30000,
        rate_limit_ms: 1000,
        ..Default::default()
    };
    let resp = backend.fetch(url, &opts).await?;
    if resp.status >= 400 {
        return Err(format!("{url}: HTTP {}", resp.status));
    }
    String::from_utf8(resp.body).map_err(|_| format!("{url}: invalid utf-8"))
}

/// What an ingestion run produced.
#[derive(Debug)]
pub struct Ingest {
    pub records: Vec<Value>,
    pub metrics: usize,
    pub taxonomy_nodes: usize,
    pub canonical_pages: usize,
    pub unresolved: Vec<String>,
}

/// Fetch the three source documents through `backend` (robots and rate limit
/// are the backend's), parse them, and build the index records.
pub async fn ingest_devex<B: FetchBackend + ?Sized>(
    backend: &B,
    data_url: &str,
    source_ids_url: &str,
    sitemap_url: &str,
    fetched_at_ms: u64,
) -> Result<Ingest, String> {
    let data = get(backend, data_url).await?;
    let ids = get(backend, source_ids_url).await?;
    let sitemap = get(backend, sitemap_url).await?;
    let parsed = parse_devex(&data, &ids, &sitemap)?;
    let records: Vec<Value> = parsed
        .metrics
        .iter()
        .map(|m| metric_record(m, fetched_at_ms))
        .collect();
    Ok(Ingest {
        metrics: parsed.metrics.len(),
        canonical_pages: parsed.metrics.iter().filter(|m| m.canonical_page).count(),
        taxonomy_nodes: parsed.taxonomy_nodes,
        unresolved: parsed.unresolved,
        records,
    })
}

#[cfg(test)]
mod tests;
