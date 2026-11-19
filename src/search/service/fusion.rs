use super::SearchResult;
use std::collections::{BTreeMap, BTreeSet};

/// Sum independent voter scores per full URL (not a hash). One voter cannot vote twice
/// for the same URL; replicated cache/index copies use the maximum contribution.
pub fn fuse_and_rank(lists: Vec<Vec<SearchResult>>, _query: &str, n: usize) -> Vec<SearchResult> {
    let mut votes: BTreeMap<(String, String), SearchResult> = BTreeMap::new();
    for r in lists.into_iter().flatten() {
        if !r.score.is_finite() || r.score < 0.0 {
            continue;
        }
        let key = (r.url.clone(), r.engine.clone());
        let v = votes.entry(key).or_insert_with(|| r.clone());
        if r.score > v.score {
            v.score = r.score;
        }
        if r.title.len() > v.title.len() {
            v.title = r.title;
        }
        if r.snippet.len() > v.snippet.len() {
            v.snippet = r.snippet;
        }
    }
    let mut urls: BTreeMap<String, (SearchResult, BTreeSet<String>)> = BTreeMap::new();
    for r in votes.into_values() {
        let (v, sources) = urls.entry(r.url.clone()).or_insert_with(|| {
            let mut v = r.clone();
            v.score = 0.0;
            (v, BTreeSet::new())
        });
        v.score += r.score;
        sources.insert(r.engine);
        if r.title.len() > v.title.len() {
            v.title = r.title;
        }
        if r.snippet.len() > v.snippet.len() {
            v.snippet = r.snippet;
        }
        v.freshness_secs = v.freshness_secs.into_iter().chain(r.freshness_secs).min();
    }
    let mut out: Vec<_> = urls
        .into_values()
        .map(|(mut r, sources)| {
            r.engine = sources.into_iter().collect::<Vec<_>>().join("+");
            r
        })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.url.cmp(&b.url)));
    out.truncate(n);
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    fn hit(engine: &str, score: f64) -> SearchResult {
        SearchResult {
            url: "https://example.org".into(),
            title: "A".into(),
            snippet: "B".into(),
            engine: engine.into(),
            score,
            freshness_secs: None,
        }
    }
    #[test]
    fn independent_votes_add_but_cache_copies_do_not() {
        let r = fuse_and_rank(
            vec![
                vec![hit("crossref", 1.2), hit("crossref", 1.2)],
                vec![hit("openalex", 0.8)],
                vec![hit("webfold-index", 1.0)],
            ],
            "",
            10,
        );
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].score, 3.0);
    }
    #[test]
    fn nonfinite_votes_cannot_poison_ranking() {
        assert!(fuse_and_rank(vec![vec![hit("bad", f64::NAN)]], "", 10).is_empty());
    }
}
