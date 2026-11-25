//! Consensus ranking over several engines' normalized results, and a verdict per engine.
//!
//! Several engines are not several opinions: DuckDuckGo and Yahoo serve Bing's index, and
//! Ecosia serves another engine's. Counting them separately would turn one index's mistake into
//! "five engines agree". Engines are therefore grouped into index families; each family casts one
//! ranked list (its engines' lists fused first), and the family lists are fused by reciprocal rank.
//! `agree` is the number of independent families that returned the page.
//!
//! The family table is an assumption about how those engines are built, taken from public
//! descriptions, not something this crate can observe. A wrong entry makes `agree` too high or
//! too low; it never changes which pages an engine returned.

use crate::serp::{normalize_url, SerpResponse};
use serde::Serialize;
use std::collections::BTreeMap;

/// Standard RRF constant (Cormack, Clarke and Buettcher, SIGIR 2009).
pub const RRF_K: f64 = 60.0;

/// Index family of an engine. Unknown engines are their own family.
pub fn family(engine: &str) -> String {
    let name = engine.to_ascii_lowercase();
    // The registry is the one place that says which index an engine speaks
    // for, so the family map and the engine table cannot drift apart.
    if let Some(spec) = crate::search::engine::registry::default_registry().get(&name) {
        return spec.family().to_string();
    }
    match name.as_str() {
        "bing_uk" | "bing_in" | "bing_de" => "bing".into(),
        "ddg" => "duckduckgo".into(),
        // Every other engine, including the API ones, is its own index.
        other => other.to_string(),
    }
}

/// One page with the evidence for it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ConsensusHit {
    pub url: String,
    pub title: String,
    pub snippet: String,
    /// Independent index families that returned this page.
    pub agree: usize,
    pub families: Vec<String>,
    pub engines: Vec<String>,
    pub score: f64,
}

/// Fuse `responses` (only those classified `results`; ads are ignored) into one ranking.
/// Deterministic: ties fall back to first appearance.
pub fn consensus(responses: &[SerpResponse]) -> Vec<ConsensusHit> {
    // family -> engine -> ordered organic urls
    let mut fam: BTreeMap<String, BTreeMap<String, Vec<String>>> = BTreeMap::new();
    let mut meta: BTreeMap<String, (String, String)> = BTreeMap::new(); // url -> (title, snippet)
    let mut first_seen: BTreeMap<String, usize> = BTreeMap::new();
    for resp in responses.iter().filter(|r| r.classification == "results") {
        let mut seen = std::collections::BTreeSet::new();
        for row in resp.results.iter().filter(|r| !r.ad) {
            let url = normalize_url(&row.url);
            if url.is_empty() || !seen.insert(url.clone()) {
                continue;
            }
            let n = first_seen.len();
            first_seen.entry(url.clone()).or_insert(n);
            let m = meta.entry(url.clone()).or_default();
            if m.0.is_empty() {
                *m = (row.title.clone(), row.snippet.clone());
            }
            fam.entry(family(&resp.engine))
                .or_default()
                .entry(resp.engine.to_ascii_lowercase())
                .or_default()
                .push(url);
        }
    }
    // Per family: fuse its engines' lists into one list, ranked by RRF within the family.
    let mut family_lists: Vec<(String, Vec<String>)> = Vec::new();
    for (name, engines) in &fam {
        let mut score: BTreeMap<&str, f64> = BTreeMap::new();
        for urls in engines.values() {
            for (i, u) in urls.iter().enumerate() {
                *score.entry(u.as_str()).or_insert(0.0) += 1.0 / (RRF_K + (i + 1) as f64);
            }
        }
        let mut ordered: Vec<(&str, f64)> = score.into_iter().collect();
        ordered.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(first_seen[a.0].cmp(&first_seen[b.0]))
        });
        family_lists.push((
            name.clone(),
            ordered.into_iter().map(|(u, _)| u.to_string()).collect(),
        ));
    }
    // Across families: one vote each.
    let mut total: BTreeMap<String, (f64, Vec<String>)> = BTreeMap::new();
    for (name, urls) in &family_lists {
        for (i, u) in urls.iter().enumerate() {
            let e = total.entry(u.clone()).or_default();
            e.0 += 1.0 / (RRF_K + (i + 1) as f64);
            e.1.push(name.clone());
        }
    }
    let mut hits: Vec<ConsensusHit> = total
        .into_iter()
        .map(|(url, (score, families))| {
            let engines: Vec<String> = fam
                .iter()
                .flat_map(|(_, es)| {
                    es.iter()
                        .filter(|(_, urls)| urls.contains(&url))
                        .map(|(e, _)| e.clone())
                })
                .collect();
            let (title, snippet) = meta.get(&url).cloned().unwrap_or_default();
            ConsensusHit {
                agree: families.len(),
                url,
                title,
                snippet,
                families,
                engines,
                score,
            }
        })
        .collect();
    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(first_seen[&a.url].cmp(&first_seen[&b.url]))
    });
    hits
}

/// What one request to one engine tells you about it. A single attempt cannot prove an engine
/// healthy over time; this says what the attempt showed.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Parsed result rows.
    Healthy,
    /// A challenge page or an HTTP refusal: the engine is up and refusing this client.
    Blocked,
    /// A substantial page with no rows parsed: the markup probably changed.
    SelectorRot,
    /// Rows parsed, but almost none mention the query: the engine decided this client is a bot
    /// and answered with unrelated pages instead of a challenge.
    SoftBlocked,
    /// A small or empty page with no rows.
    Empty,
    /// No response at all.
    Unreachable,
    /// The engine did not answer within its deadline. The attempt was cut off,
    /// not refused: the engine may be perfectly able to answer, and it is the
    /// deadline that ended it.
    Timeout,
    /// The engine was not asked at all: it is in the registry's cooldown after
    /// refusing, or the selection policy did not choose it.
    Skipped,
}

impl Verdict {
    /// Whether the verdict means the engine did not answer usefully: it
    /// refused, it timed out, it could not be reached, or its markup rotted.
    ///
    /// An engine that answered with no rows is not a failure: it answered.
    /// These are the verdicts the circuit breaker counts.
    #[must_use]
    pub fn is_failure(self) -> bool {
        matches!(
            self,
            Verdict::Blocked
                | Verdict::SoftBlocked
                | Verdict::SelectorRot
                | Verdict::Unreachable
                | Verdict::Timeout
        )
    }
}

/// Fraction of organic rows that mention at least half of the query's content words (stop words
/// dropped, at least one word): the page, title or snippet is about what was asked. `None` when
/// the query has no words or there are no organic rows. A heuristic: it cannot recognise a relevant
/// page that avoids the query's words.
pub fn query_overlap(resp: &SerpResponse, query: &str) -> Option<f64> {
    let terms = crate::search::answer::query_terms(query);
    let rows: Vec<_> = resp.results.iter().filter(|r| !r.ad).collect();
    if terms.iter().all(|t| t.chars().count() < 3) || rows.is_empty() {
        return None;
    }
    let terms: Vec<String> = terms
        .into_iter()
        .filter(|t| t.chars().count() >= 3)
        .collect();
    let need = terms.len().div_ceil(2).max(1);
    let hit = rows
        .iter()
        .filter(|r| {
            let text = format!("{} {} {}", r.title, r.snippet, r.url).to_lowercase();
            terms.iter().filter(|t| text.contains(t.as_str())).count() >= need
        })
        .count();
    Some(hit as f64 / rows.len() as f64)
}

/// Verdict for one attempt: `html_bytes` is the response body size, `None` when the fetch failed.
/// With a `query`, a page of results that mostly ignore it is `SoftBlocked` (needs 5+ rows).
pub fn verdict(
    resp: Option<&SerpResponse>,
    html_bytes: Option<usize>,
    query: Option<&str>,
) -> Verdict {
    match (resp, html_bytes) {
        (None, _) | (_, None) => Verdict::Unreachable,
        (Some(r), Some(n)) => match r.classification.as_str() {
            "results" => match query.and_then(|q| query_overlap(r, q)) {
                Some(o) if o < 0.3 && r.results.iter().filter(|x| !x.ad).count() >= 5 => {
                    Verdict::SoftBlocked
                }
                _ => Verdict::Healthy,
            },
            "captcha" | "blocked" => Verdict::Blocked,
            _ if n >= 20_000 => Verdict::SelectorRot,
            _ => Verdict::Empty,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serp::SerpRow;

    fn resp(engine: &str, urls: &[&str]) -> SerpResponse {
        SerpResponse {
            engine: engine.into(),
            classification: "results".into(),
            error: None,
            results: urls
                .iter()
                .enumerate()
                .map(|(i, u)| SerpRow {
                    rank: i + 1,
                    absolute_rank: i + 1,
                    url: u.to_string(),
                    title: format!("t{i}"),
                    snippet: String::new(),
                    ad: false,
                })
                .collect(),
        }
    }

    #[test]
    fn engines_of_one_family_are_one_vote() {
        let hits = consensus(&[
            resp("bing", &["https://a.test/p", "https://b.test/p"]),
            resp("duckduckgo", &["https://a.test/p", "https://b.test/p"]),
            resp("yahoo", &["https://a.test/p"]),
        ]);
        assert_eq!(hits[0].url, "https://a.test/p");
        assert_eq!(hits[0].agree, 1, "three Bing-derived engines are one index");
        assert_eq!(hits[0].engines.len(), 3);
    }

    #[test]
    fn independent_families_agreeing_outrank_a_single_family() {
        let hits = consensus(&[
            resp("bing", &["https://solo.test/p", "https://both.test/p"]),
            resp("ecosia", &["https://both.test/p"]),
        ]);
        assert_eq!(hits[0].url, "https://both.test/p");
        assert_eq!(hits[0].agree, 2);
    }

    #[test]
    fn ads_blocked_engines_and_duplicates_do_not_count() {
        let mut blocked = resp("ecosia", &["https://a.test/p"]);
        blocked.classification = "captcha".into();
        let mut ad = resp(
            "bing",
            &[
                "https://ad.test/p",
                "https://a.test/p",
                "https://a.test/p#frag",
            ],
        );
        ad.results[0].ad = true;
        let hits = consensus(&[blocked, ad]);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].url, "https://a.test/p");
        assert_eq!(hits[0].agree, 1);
    }

    #[test]
    fn output_is_deterministic_and_empty_input_is_empty() {
        assert!(consensus(&[]).is_empty());
        let a = consensus(&[
            resp("bing", &["https://x.test/p", "https://y.test/p"]),
            resp("ecosia", &["https://y.test/p", "https://x.test/p"]),
        ]);
        let b = consensus(&[
            resp("bing", &["https://x.test/p", "https://y.test/p"]),
            resp("ecosia", &["https://y.test/p", "https://x.test/p"]),
        ]);
        assert_eq!(a, b);
    }

    #[test]
    fn verdicts_distinguish_blocked_rot_empty_and_unreachable() {
        let mut r = resp("bing", &[]);
        r.classification = "empty".into();
        assert_eq!(verdict(Some(&r), Some(50_000), None), Verdict::SelectorRot);
        assert_eq!(verdict(Some(&r), Some(300), None), Verdict::Empty);
        r.classification = "captcha".into();
        assert_eq!(verdict(Some(&r), Some(300), None), Verdict::Blocked);
        assert_eq!(verdict(None, None, None), Verdict::Unreachable);
        let ok = resp("bing", &["https://a.test/p"]);
        assert_eq!(verdict(Some(&ok), Some(10), None), Verdict::Healthy);
        // The two verdicts the service path adds: the engine did not answer in
        // time, and the engine was not asked at all.
        assert!(Verdict::Timeout.is_failure());
        assert!(Verdict::Blocked.is_failure());
        assert!(Verdict::Unreachable.is_failure());
        assert!(!Verdict::Skipped.is_failure());
        assert!(!Verdict::Empty.is_failure());
        assert!(!Verdict::Healthy.is_failure());
    }

    #[test]
    fn rows_that_ignore_the_query_are_a_soft_block() {
        let tokyo = resp(
            "bing",
            &[
                "https://a.test/tokyo",
                "https://b.test/tokyo-guide",
                "https://c.test/japan",
                "https://d.test/osaka",
                "https://e.test/kyoto",
            ],
        );
        assert_eq!(
            verdict(
                Some(&tokyo),
                Some(90_000),
                Some("tokio runtime documentation")
            ),
            Verdict::SoftBlocked
        );
        let ok = resp(
            "bing",
            &[
                "https://tokio.rs/runtime/documentation",
                "https://docs.rs/tokio/runtime",
                "https://a.test/tokio-runtime",
                "https://b.test/p",
                "https://c.test/p",
            ],
        );
        assert_eq!(
            verdict(Some(&ok), Some(90_000), Some("tokio runtime documentation")),
            Verdict::Healthy
        );
        // too few rows or no usable query words: no verdict beyond healthy
        let few = resp("bing", &["https://a.test/x"]);
        assert_eq!(
            verdict(Some(&few), Some(9_000), Some("tokio")),
            Verdict::Healthy
        );
        assert_eq!(query_overlap(&few, "a b"), None);
        // stop words alone must not make unrelated pages look relevant ("does" is in the query)
        let dict = resp(
            "bing",
            &[
                "https://m.test/dictionary/does",
                "https://e.test/do-vs-does",
                "https://c.test/english/does",
                "https://d.test/does",
                "https://f.test/does-it",
            ],
        );
        assert_eq!(
            verdict(
                Some(&dict),
                Some(90_000),
                Some("how does rust ownership work")
            ),
            Verdict::SoftBlocked
        );
    }
}
