//! Retrieval-quality metrics for search results against labelled queries.
//!
//! A query carries `relevant`: URL substrings that mark an acceptable page (a domain, a path, a
//! Wikipedia article name). A result is relevant when its URL contains any of them,
//! case-insensitively. Each substring is one relevant "slot": recall asks how many distinct slots
//! the top k covers. The labels are authored, small and binary; they show whether a change moved
//! quality, not an absolute truth about the web.

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct LabelledQuery {
    pub query: String,
    pub kind: String,
    pub relevant: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Metrics {
    pub ndcg10: f64,
    pub mrr: f64,
    pub recall20: f64,
    /// Share of queries with at least one relevant result in the top 10.
    pub hit10: f64,
}

fn slot(url: &str, relevant: &[String]) -> Option<usize> {
    let u = url.to_lowercase();
    relevant.iter().position(|r| u.contains(&r.to_lowercase()))
}

/// Metrics for one query; `urls` is the ranked result list.
pub fn score_query(urls: &[String], relevant: &[String]) -> Metrics {
    if relevant.is_empty() {
        return Metrics::default();
    }
    let mut seen_slots = std::collections::BTreeSet::new();
    let mut gains = Vec::with_capacity(urls.len());
    for u in urls {
        // a result counts once per slot: a second page of the same slot adds nothing
        match slot(u, relevant) {
            Some(s) if seen_slots.insert(s) => gains.push(1.0),
            _ => gains.push(0.0),
        }
    }
    let dcg = |g: &[f64], k: usize| -> f64 {
        g.iter()
            .take(k)
            .enumerate()
            .map(|(i, x)| x / ((i + 2) as f64).log2())
            .sum()
    };
    let ideal: Vec<f64> = vec![1.0; relevant.len().min(10)];
    let ndcg10 = dcg(&gains, 10) / dcg(&ideal, 10);
    let mrr = gains
        .iter()
        .position(|&g| g > 0.0)
        .map_or(0.0, |i| 1.0 / (i + 1) as f64);
    let covered20 = gains.iter().take(20).filter(|&&g| g > 0.0).count();
    Metrics {
        ndcg10,
        mrr,
        recall20: covered20 as f64 / relevant.len() as f64,
        hit10: if gains.iter().take(10).any(|&g| g > 0.0) {
            1.0
        } else {
            0.0
        },
    }
}

/// Mean of per-query metrics.
pub fn mean(ms: &[Metrics]) -> Metrics {
    let n = ms.len().max(1) as f64;
    Metrics {
        ndcg10: ms.iter().map(|m| m.ndcg10).sum::<f64>() / n,
        mrr: ms.iter().map(|m| m.mrr).sum::<f64>() / n,
        recall20: ms.iter().map(|m| m.recall20).sum::<f64>() / n,
        hit10: ms.iter().map(|m| m.hit10).sum::<f64>() / n,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn perfect_ranking_scores_one_and_an_empty_ranking_zero() {
        let rel = s(&["a.test", "b.test"]);
        let m = score_query(
            &s(&["https://a.test/1", "https://b.test/2", "https://x.test"]),
            &rel,
        );
        assert!(
            (m.ndcg10 - 1.0).abs() < 1e-9 && m.mrr == 1.0 && m.recall20 == 1.0 && m.hit10 == 1.0
        );
        assert_eq!(score_query(&[], &rel), Metrics::default());
    }

    #[test]
    fn rank_position_and_repeated_slots_are_handled() {
        let rel = s(&["a.test", "b.test"]);
        let late = score_query(
            &s(&["https://x.test", "https://y.test", "https://a.test/1"]),
            &rel,
        );
        assert_eq!(late.mrr, 1.0 / 3.0);
        assert!(late.ndcg10 < 1.0 && late.ndcg10 > 0.0);
        assert_eq!(late.recall20, 0.5);
        // three pages of one slot count once
        let dup = score_query(
            &s(&["https://a.test/1", "https://a.test/2", "https://a.test/3"]),
            &rel,
        );
        assert_eq!(dup.recall20, 0.5);
        assert!(dup.ndcg10 < 0.7);
    }

    #[test]
    fn matching_is_case_insensitive_and_labels_do_not_leak_between_queries() {
        let m = score_query(
            &s(&["HTTPS://EN.WIKIPEDIA.ORG/wiki/Canberra"]),
            &s(&["wikipedia.org/wiki/canberra"]),
        );
        assert_eq!(m.hit10, 1.0);
        assert_eq!(
            score_query(&s(&["https://a.test"]), &[]),
            Metrics::default()
        );
    }

    #[test]
    fn mean_averages_each_metric() {
        let a = Metrics {
            ndcg10: 1.0,
            mrr: 1.0,
            recall20: 1.0,
            hit10: 1.0,
        };
        let b = Metrics::default();
        assert_eq!(
            mean(&[a, b]),
            Metrics {
                ndcg10: 0.5,
                mrr: 0.5,
                recall20: 0.5,
                hit10: 0.5
            }
        );
        assert_eq!(mean(&[]), Metrics::default());
    }
}
