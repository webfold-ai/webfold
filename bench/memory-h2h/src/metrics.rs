/// Rank (1-based) of the first relevant id in `ranked`, if any.
pub fn first_rank(ranked: &[String], relevant: &[String]) -> Option<usize> {
    ranked.iter().position(|d| relevant.contains(d)).map(|p| p + 1)
}

pub fn recall_at(ranked: &[String], relevant: &[String], k: usize) -> f64 {
    if relevant.is_empty() {
        return 0.0;
    }
    // distinct relevant docs found in the top k (a doc that appears as several frames counts once)
    let hit = relevant.iter().filter(|r| ranked.iter().take(k).any(|d| d == *r)).count();
    hit as f64 / relevant.len() as f64
}

pub fn rr(ranked: &[String], relevant: &[String]) -> f64 {
    first_rank(ranked, relevant).map(|r| 1.0 / r as f64).unwrap_or(0.0)
}

/// Binary-relevance nDCG@k.
pub fn ndcg_at(ranked: &[String], relevant: &[String], k: usize) -> f64 {
    let dcg: f64 = ranked
        .iter()
        .take(k)
        .enumerate()
        .filter(|(_, d)| relevant.contains(d))
        .map(|(i, _)| 1.0 / ((i + 2) as f64).log2())
        .sum();
    let ideal: f64 = (0..relevant.len().min(k)).map(|i| 1.0 / ((i + 2) as f64).log2()).sum();
    if ideal == 0.0 { 0.0 } else { dcg / ideal }
}

pub fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

pub fn median_p95(mut v: Vec<f64>) -> (f64, f64) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (percentile(&v, 0.5), percentile(&v, 0.95))
}

/// Character error rate: Levenshtein(ref, hyp) / len(ref), on normalised text.
pub fn cer(reference: &str, hypothesis: &str) -> f64 {
    let a: Vec<char> = reference.chars().collect();
    let b: Vec<char> = hypothesis.chars().collect();
    if a.is_empty() {
        return if b.is_empty() { 0.0 } else { 1.0 };
    }
    lev(&a, &b) as f64 / a.len() as f64
}

/// Word error rate over whitespace tokens.
pub fn wer(reference: &str, hypothesis: &str) -> f64 {
    let a: Vec<&str> = reference.split_whitespace().collect();
    let b: Vec<&str> = hypothesis.split_whitespace().collect();
    if a.is_empty() {
        return if b.is_empty() { 0.0 } else { 1.0 };
    }
    lev(&a, &b) as f64 / a.len() as f64
}

fn lev<T: PartialEq>(a: &[T], b: &[T]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let sub = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            cur[j] = sub.min(prev[j] + 1).min(cur[j - 1] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(x: &[&str]) -> Vec<String> { x.iter().map(|s| s.to_string()).collect() }

    #[test]
    fn rank_metrics() {
        let r = v(&["a", "b", "c"]);
        assert_eq!(first_rank(&r, &v(&["c"])), Some(3));
        assert_eq!(recall_at(&r, &v(&["c"]), 2), 0.0);
        assert_eq!(recall_at(&r, &v(&["c"]), 3), 1.0);
        assert!((rr(&r, &v(&["b"])) - 0.5).abs() < 1e-12);
        assert!((ndcg_at(&r, &v(&["a"]), 10) - 1.0).abs() < 1e-12);
        assert!((ndcg_at(&r, &v(&["b"]), 10) - 1.0 / 3f64.log2()).abs() < 1e-12);
        assert_eq!(rr(&r, &v(&["zzz"])), 0.0);
    }

    #[test]
    fn error_rates() {
        assert_eq!(cer("abcd", "abcd"), 0.0);
        assert_eq!(cer("abcd", "abXd"), 0.25);
        assert_eq!(wer("the quick fox", "the slow fox"), 1.0 / 3.0);
        assert_eq!(cer("", ""), 0.0);
    }

    #[test]
    fn percentiles() {
        let (m, p95) = median_p95((1..=100).map(|x| x as f64).collect());
        assert!((m - 50.0).abs() <= 1.0);
        assert!((p95 - 95.0).abs() <= 1.0);
    }
}
