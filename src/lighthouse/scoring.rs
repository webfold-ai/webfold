//! The log-normal score, score normalisation and category scores. This file owns everything here.

/// Lighthouse's log-normal score: 0.9 at `p10`, 0.5 at `median`, clamped to 0.0..=1.0 and rounded
/// to two decimals. (`core/lib/statistics.js` `getLogNormalScore`.)
pub fn log_normal_score(p10: f64, median: f64, value: f64) -> f64 {
    let _ = (p10, median, value);
    0.0
}

/// The weighted mean of audit scores for a category, as Lighthouse computes it
/// (`core/scoring.js` `arithmeticMean`): audits with weight 0 or no score are left out; `None`
/// when nothing is left.
pub fn category_score(weighted: &[(Option<f64>, f64)]) -> Option<f64> {
    let _ = weighted;
    None
}
