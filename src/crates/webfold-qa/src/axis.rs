//! Native deterministic AXIS scoring, repeat aggregation and baseline bands.
//!
//! Partial port of Netlify AXIS 04d79d72fa2bae8f440f1f1d208b2a20c0e183e5.
//! Copyright (c) 2026 Netlify; MIT notice retained in ../AXIS.md.
//! Accepts already judged observations; does not execute agents or manufacture judgments.
//! Public inputs are checked for finite values and bounded scores, unlike upstream's
//! permissive number types. No network, filesystem, subprocess or credential access.

use serde::{Deserialize, Serialize};

pub const UPSTREAM_REVISION: &str = "04d79d72fa2bae8f440f1f1d208b2a20c0e183e5";
pub const DEFAULT_WEIGHTS: [f64; 4] = [0.4, 0.2, 0.2, 0.2];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AxisError {
    #[error("invalid AXIS input: {0}")]
    Invalid(&'static str),
}

type Result<T> = std::result::Result<T, AxisError>;

fn bounded(value: f64, max: f64) -> Result<()> {
    if !value.is_finite() || value < 0.0 || value > max {
        return Err(AxisError::Invalid("non-finite or out-of-range score"));
    }
    Ok(())
}

/// Dimensions in goal-achievement, environment, service, agent order.
/// Preserves upstream's +/-0.01 weight-sum tolerance without renormalizing.
pub fn composite(scores: [f64; 4], weights: [f64; 4]) -> Result<f64> {
    for score in scores {
        bounded(score, 100.0)?;
    }
    if weights.iter().any(|w| !w.is_finite() || *w < 0.0) {
        return Err(AxisError::Invalid(
            "weights must be finite and non-negative",
        ));
    }
    let sum: f64 = weights.iter().sum();
    if sum == 0.0 || (sum - 1.0).abs() > 0.01 {
        return Err(AxisError::Invalid("weights must sum to approximately one"));
    }
    Ok(scores
        .iter()
        .zip(weights)
        .map(|(s, w)| s * w)
        .sum::<f64>()
        .round())
}

/// A matched criterion grade from an external judge; missing criteria must be
/// supplied explicitly with grade zero. This is not a judge-response parser.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Criterion {
    pub grade: f64,
    pub weight: f64,
}

/// Clamp/round grades to 0..10, normalize non-negative weights; empty/zero is 0.
pub fn goal_score(criteria: &[Criterion]) -> Result<f64> {
    let mut total = 0.0;
    let mut weighted = 0.0;
    for criterion in criteria {
        if !criterion.grade.is_finite() || !criterion.weight.is_finite() || criterion.weight < 0.0 {
            return Err(AxisError::Invalid("invalid criterion"));
        }
        total += criterion.weight;
        weighted += criterion.grade.round().clamp(0.0, 10.0) / 10.0 * criterion.weight;
    }
    if !total.is_finite() || !weighted.is_finite() {
        return Err(AxisError::Invalid("criterion sum overflow"));
    }
    Ok(if total == 0.0 {
        0.0
    } else {
        (weighted / total * 100.0).round()
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Environment,
    Service,
    Agent,
}

/// One interaction already classified and audited. Each category call receives
/// the audits tagged for that category (agent decisions can span every tool).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Audit {
    pub context_bytes: u64,
    pub success: f64,
    pub speed: f64,
    pub weight: f64,
    pub relevance: f64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct CategoryScore {
    pub score: f64,
    /// success, speed, weight, relevance, necessity, as percentages.
    pub dimensions: [f64; 5],
}

/// Default log-normal calibration (median 0.5, sigma 0.4), using upstream's
/// normal-CDF polynomial, including endpoint saturation.
fn calibrated(raw: f64) -> f64 {
    if raw <= 0.0 {
        return 0.0;
    }
    if raw >= 1.0 {
        return 100.0;
    }
    let x = (raw.ln() - 0.5_f64.ln()) / 0.4;
    let abs_x = x.abs() / std::f64::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.3275911 * abs_x);
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t
            * (-abs_x * abs_x).exp();
    (0.5 * (1.0 + if x < 0.0 { -y } else { y }) * 100.0).round()
}

/// Scores the explicitly supplied category audits. Missing audits default to
/// perfect, as upstream does; a perfect empty category is NOT readiness proof.
/// Speed is severity weighted; other dimensions use max(1, context_bytes).
pub fn category_score(
    category: Category,
    audits: &[Audit],
    necessity: f64,
) -> Result<CategoryScore> {
    bounded(necessity, 1.0)?;
    let mut sums = [0.0; 4];
    let mut bytes = 0.0;
    let mut speed_weight = 0.0;
    for audit in audits {
        let values = [audit.success, audit.speed, audit.weight, audit.relevance];
        for value in values {
            bounded(value, 1.0)?;
        }
        let context = audit.context_bytes.max(1) as f64;
        let severity = (1.0 - audit.speed).powi(2) + 1.0;
        for i in [0, 2, 3] {
            sums[i] += values[i] * context;
        }
        sums[1] += audit.speed * severity;
        bytes += context;
        speed_weight += severity;
    }
    let mut dimensions = [1.0, 1.0, 1.0, 1.0, necessity];
    if !audits.is_empty() {
        for i in [0, 2, 3] {
            dimensions[i] = sums[i] / bytes;
        }
        dimensions[1] = sums[1] / speed_weight;
    }
    let weights = match category {
        Category::Environment | Category::Service => [0.7, 0.3, 0.0, 0.0, 0.0],
        Category::Agent => [0.1, 0.1, 0.2, 0.2, 0.4],
    };
    let raw = dimensions.iter().zip(weights).map(|(d, w)| d * w).sum();
    Ok(CategoryScore {
        score: calibrated(raw),
        dimensions: dimensions.map(|d| (d * 100.0).round()),
    })
}

/// Failure and measurement failure are different: withheld takes precedence
/// over a crash and never enters the reliability denominator.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Run {
    pub run_index: u32,
    pub axis_score: f64,
    pub failed: bool,
    pub withheld: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Spread {
    pub median: f64,
    pub min: f64,
    pub max: f64,
    pub mean: f64,
    pub stdev: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reliability {
    pub succeeded: usize,
    pub total: usize,
    pub withheld: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Aggregate {
    /// Index into the caller's original run slice, preserving the real evidence.
    pub representative: Option<usize>,
    pub spread: Option<Spread>,
    pub reliability: Reliability,
}

fn round2(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Aggregate one scenario/agent pair. O(n log n) time, O(n) scratch.
/// Failed or withheld scores are ignored; scored values must be finite 0..100.
/// Even surviving counts use the midpoint median and earliest run-index tie.
/// Equal run indices retain input order. Empty input has no representative.
pub fn aggregate(runs: &[Run]) -> Result<Aggregate> {
    let mut scored = Vec::new();
    let mut withheld = 0;
    for (position, run) in runs.iter().enumerate() {
        if run.withheld {
            withheld += 1;
        } else if !run.failed {
            bounded(run.axis_score, 100.0)?;
            scored.push(position);
        }
    }
    let reliability = Reliability {
        succeeded: scored.len(),
        total: runs.len() - withheld,
        withheld,
    };
    if scored.is_empty() {
        return Ok(Aggregate {
            representative: None,
            spread: None,
            reliability,
        });
    }
    let mut values: Vec<f64> = scored.iter().map(|i| runs[*i].axis_score).collect();
    values.sort_by(f64::total_cmp);
    let n = values.len();
    let median = if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    };
    scored.sort_by_key(|i| runs[*i].run_index);
    let mut best = scored[0];
    for position in scored.iter().copied().skip(1) {
        if (runs[position].axis_score - median).abs() < (runs[best].axis_score - median).abs() {
            best = position;
        }
    }
    let mean = values.iter().sum::<f64>() / n as f64;
    let stdev = if n < 2 {
        0.0
    } else {
        (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1) as f64).sqrt()
    };
    Ok(Aggregate {
        representative: Some(best),
        spread: Some(Spread {
            median: round2(median),
            min: values[0],
            max: values[n - 1],
            mean: round2(mean),
            stdev: round2(stdev),
        }),
        reliability,
    })
}

/// Configuration count, not the post-failure count passed to aggregate.
pub fn validate_run_count(count: u32) -> Result<()> {
    if !(1..=19).contains(&count) || count.is_multiple_of(2) {
        return Err(AxisError::Invalid("run count must be odd, 1..19"));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Movement {
    Improved,
    Regressed,
    Unchanged,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Comparison {
    pub delta: f64,
    pub band: f64,
    pub reliability_delta: Option<f64>,
    pub verdict: Movement,
}

/// Compare a matched composite baseline row, not an entire report store.
/// Noise band max(1, 2*sigma); reliability drop >0.01 overrides score movement.
/// None means unrecorded reliability (upstream defaults it to 1 if either side
/// recorded it). No significance claim or Welch test is supplied here.
pub fn compare_baseline(
    baseline: f64,
    current: f64,
    sigma: Option<f64>,
    baseline_reliability: Option<f64>,
    current_reliability: Option<f64>,
) -> Result<Comparison> {
    bounded(baseline, 100.0)?;
    bounded(current, 100.0)?;
    let sigma = sigma.unwrap_or(0.0);
    if !sigma.is_finite() || sigma < 0.0 || !(2.0 * sigma).is_finite() {
        return Err(AxisError::Invalid("invalid baseline spread"));
    }
    for reliability in [baseline_reliability, current_reliability]
        .into_iter()
        .flatten()
    {
        bounded(reliability, 1.0)?;
    }
    let reliability_delta = if baseline_reliability.is_some() || current_reliability.is_some() {
        Some(current_reliability.unwrap_or(1.0) - baseline_reliability.unwrap_or(1.0))
    } else {
        None
    };
    let delta = current - baseline;
    let band = (2.0 * sigma).max(1.0);
    let verdict = if reliability_delta.is_some_and(|d| d < -0.01) {
        Movement::Regressed
    } else if delta.abs() <= band {
        Movement::Unchanged
    } else if delta > 0.0 {
        Movement::Improved
    } else {
        Movement::Regressed
    };
    Ok(Comparison {
        delta,
        band,
        reliability_delta,
        verdict,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(index: u32, score: f64) -> Run {
        Run {
            run_index: index,
            axis_score: score,
            failed: false,
            withheld: false,
        }
    }

    #[test]
    fn axis_composite_upstream_fixture() {
        assert_eq!(
            composite([100.0, 80.0, 60.0, 90.0], DEFAULT_WEIGHTS).unwrap(),
            86.0
        );
        assert_eq!(
            composite([75.0, 100.0, 100.0, 100.0], [1.0, 0.0, 0.0, 0.0]).unwrap(),
            75.0
        );
        assert_eq!(
            composite([100.0; 4], [0.4, 0.2, 0.2, 0.206]).unwrap(),
            101.0
        );
    }

    #[test]
    fn axis_rejects_bad_composite_inputs() {
        for weights in [[0.0; 4], [0.5; 4], [-0.4, 0.6, 0.4, 0.4], [f64::NAN; 4]] {
            assert!(composite([100.0; 4], weights).is_err());
        }
        for score in [f64::INFINITY, f64::NAN, -1.0, 101.0] {
            assert!(composite([score; 4], DEFAULT_WEIGHTS).is_err());
        }
    }

    #[test]
    fn axis_goal_weighted_clamped_and_empty() {
        assert_eq!(goal_score(&[]).unwrap(), 0.0);
        assert_eq!(
            goal_score(&[
                Criterion {
                    grade: 9.0,
                    weight: 0.75
                },
                Criterion {
                    grade: 2.0,
                    weight: 0.25
                }
            ])
            .unwrap(),
            73.0
        );
        assert_eq!(
            goal_score(&[Criterion {
                grade: 12.0,
                weight: 1.0
            }])
            .unwrap(),
            100.0
        );
        assert!(goal_score(&[Criterion {
            grade: f64::NAN,
            weight: 1.0
        }])
        .is_err());
    }

    #[test]
    fn axis_empty_audits_and_category_authority() {
        assert_eq!(
            category_score(Category::Service, &[], 0.0).unwrap().score,
            100.0
        );
        assert!(category_score(Category::Agent, &[], 0.0).unwrap().score < 100.0);
        assert_eq!(calibrated(0.5), 50.0);
        assert_eq!(calibrated(0.0), 0.0);
    }

    #[test]
    fn axis_speed_severity_and_context_weighting() {
        let audits = [
            Audit {
                context_bytes: 9,
                success: 0.0,
                speed: 0.0,
                weight: 1.0,
                relevance: 1.0,
            },
            Audit {
                context_bytes: 1,
                success: 1.0,
                speed: 1.0,
                weight: 1.0,
                relevance: 1.0,
            },
        ];
        let result = category_score(Category::Environment, &audits, 1.0).unwrap();
        assert_eq!(result.dimensions, [10.0, 33.0, 100.0, 100.0, 100.0]);
        assert!(category_score(Category::Agent, &audits, f64::NAN).is_err());
    }

    #[test]
    fn axis_representative_is_real_median_not_first_or_best() {
        let result = aggregate(&[run(1, 20.0), run(2, 90.0), run(3, 80.0)]).unwrap();
        assert_eq!(result.representative, Some(2));
        assert_eq!(result.spread.unwrap().median, 80.0);
    }

    #[test]
    fn axis_even_survivor_tie_uses_lowest_index() {
        assert_eq!(
            aggregate(&[run(9, 20.0), run(1, 80.0)])
                .unwrap()
                .representative,
            Some(1)
        );
        assert_eq!(
            aggregate(&[run(1, 20.0), run(1, 80.0)])
                .unwrap()
                .representative,
            Some(0)
        );
    }

    #[test]
    fn axis_crash_vs_withheld_reliability() {
        let mut failed = run(1, 0.0);
        failed.failed = true;
        let mut withheld = failed;
        withheld.withheld = true;
        let result = aggregate(&[failed, withheld, run(3, 90.0)]).unwrap();
        assert_eq!(
            result.reliability,
            Reliability {
                succeeded: 1,
                total: 2,
                withheld: 1
            }
        );
        assert_eq!(result.representative, Some(2));
        assert_eq!(result.spread.unwrap().min, 90.0);
    }

    #[test]
    fn axis_empty_and_unmeasurable_pairs() {
        assert_eq!(aggregate(&[]).unwrap().representative, None);
        let result = aggregate(&[Run {
            withheld: true,
            ..run(1, f64::NAN)
        }])
        .unwrap();
        assert_eq!(result.reliability.total, 0);
        assert!(result.spread.is_none());
        assert!(aggregate(&[run(1, f64::NAN)]).is_err());
    }

    #[test]
    fn axis_spread_uses_sample_not_population_deviation() {
        let spread = aggregate(&[run(1, 10.0), run(2, 20.0), run(3, 30.0)])
            .unwrap()
            .spread
            .unwrap();
        assert_eq!(
            spread,
            Spread {
                median: 20.0,
                min: 10.0,
                max: 30.0,
                mean: 20.0,
                stdev: 10.0
            }
        );
    }

    #[test]
    fn axis_configured_repeats_are_odd_and_bounded() {
        for count in [1, 3, 19] {
            assert!(validate_run_count(count).is_ok());
        }
        for count in [0, 2, 18, 20, 21, u32::MAX] {
            assert!(validate_run_count(count).is_err());
        }
    }

    #[test]
    fn axis_baseline_noise_fixtures_and_boundaries() {
        for (current, sigma, expected) in [
            (78.0, Some(5.0), Movement::Unchanged),
            (70.0, Some(2.0), Movement::Regressed),
            (84.0, None, Movement::Unchanged),
            (80.0, None, Movement::Regressed),
            (87.0, None, Movement::Improved),
        ] {
            assert_eq!(
                compare_baseline(85.0, current, sigma, None, None)
                    .unwrap()
                    .verdict,
                expected
            );
        }
    }

    #[test]
    fn axis_reliability_overrides_score_improvement() {
        let result = compare_baseline(85.0, 95.0, None, Some(1.0), Some(2.0 / 3.0)).unwrap();
        assert_eq!(result.verdict, Movement::Regressed);
        assert_eq!(
            compare_baseline(85.0, 85.0, None, Some(0.5), None)
                .unwrap()
                .verdict,
            Movement::Unchanged
        );
    }

    #[test]
    fn axis_baseline_rejects_nonfinite_and_invalid_reliability() {
        assert!(compare_baseline(85.0, 85.0, Some(-1.0), None, None).is_err());
        assert!(compare_baseline(85.0, 85.0, Some(f64::INFINITY), None, None).is_err());
        assert!(compare_baseline(85.0, 85.0, None, Some(1.1), None).is_err());
    }

    // --- Parity fixtures derived from the pinned upstream unit tests ---

    #[test]
    fn axis_composite_rounds_and_accepts_weight_tolerance() {
        // composite.test.ts: (90*0.4)+(70*0.2)+(50*0.2)+(80*0.2) = 76.
        assert_eq!(
            composite([90.0, 70.0, 50.0, 80.0], DEFAULT_WEIGHTS).unwrap(),
            76.0
        );
        assert_eq!(composite([0.0; 4], DEFAULT_WEIGHTS).unwrap(), 0.0);
        // composite.test.ts validateWeights accepts 0.7/0.1/0.1/0.1, whose
        // binary sum is one ulp below 1.0 and inside the +/-0.01 tolerance.
        assert!(composite([100.0; 4], [0.7, 0.1, 0.1, 0.1]).is_ok());
    }

    #[test]
    fn axis_statistics_match_upstream_aggregate_fixtures() {
        // aggregate.test.ts median: an even count averages the middle values.
        let even = aggregate(&[run(1, 1.0), run(2, 2.0), run(3, 3.0), run(4, 4.0)])
            .unwrap()
            .spread
            .unwrap();
        assert_eq!((even.median, even.mean), (2.5, 2.5));
        assert_eq!((even.min, even.max), (1.0, 4.0));
        // Sample (n-1) stdev over [1,2,3,4]: sqrt(5/3) = 1.29099... -> 1.29.
        assert_eq!(even.stdev, 1.29);

        // aggregate.test.ts computeSpreadStats([84, 87, 90]).
        let odd = aggregate(&[run(1, 84.0), run(2, 87.0), run(3, 90.0)])
            .unwrap()
            .spread
            .unwrap();
        assert_eq!(
            (odd.median, odd.min, odd.max, odd.mean, odd.stdev),
            (87.0, 84.0, 90.0, 87.0, 3.0)
        );
    }

    #[test]
    fn axis_representative_ignores_failed_and_withheld_runs() {
        // aggregate.test.ts: a zeroed failed run must not drag the median off
        // the run that is typical of the successes.
        let mut failed = run(4, 0.0);
        failed.failed = true;
        let with_failure = aggregate(&[run(1, 70.0), run(2, 80.0), run(3, 90.0), failed]).unwrap();
        assert_eq!(with_failure.representative, Some(1));
        assert_eq!(with_failure.spread.unwrap().median, 80.0);

        // A withheld judgment is excluded the same way but stays in the
        // withheld count, out of the reliability denominator.
        let mut withheld = run(4, 0.0);
        withheld.withheld = true;
        let with_withheld =
            aggregate(&[run(1, 70.0), run(2, 80.0), run(3, 90.0), withheld]).unwrap();
        assert_eq!(with_withheld.representative, Some(1));
        assert_eq!(
            with_withheld.reliability,
            Reliability {
                succeeded: 3,
                total: 3,
                withheld: 1
            }
        );
    }

    #[test]
    fn axis_noise_band_matches_upstream_widths() {
        // noise-band.test.ts: max(1, 2*sigma), with 1 as the flat floor.
        assert_eq!(
            compare_baseline(85.0, 85.0, None, None, None).unwrap().band,
            1.0
        );
        assert_eq!(
            compare_baseline(85.0, 85.0, Some(4.0), None, None)
                .unwrap()
                .band,
            8.0
        );
        assert_eq!(
            compare_baseline(85.0, 85.0, Some(0.1), None, None)
                .unwrap()
                .band,
            1.0
        );
        // noise-band.test.ts: a reliability improvement is not a regression.
        let improved = compare_baseline(85.0, 85.0, None, Some(2.0 / 3.0), Some(1.0)).unwrap();
        assert_eq!(improved.verdict, Movement::Unchanged);
        assert!((improved.reliability_delta.unwrap() - 1.0 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn axis_upstream_shaped_scenario_pipeline() {
        // One upstream-shaped scenario: two weighted judge criteria, one
        // service transcript, and three repeat runs with one agent failure.
        let criteria = [
            Criterion {
                grade: 8.0,
                weight: 0.6,
            },
            Criterion {
                grade: 5.0,
                weight: 0.4,
            },
        ];
        // goal-achievement.ts computeWeightedScore:
        // round(((8/10)*0.6 + (5/10)*0.4) / (0.6 + 0.4) * 100) = 68.
        assert_eq!(goal_score(&criteria).unwrap(), 68.0);

        let service_audits = [
            Audit {
                context_bytes: 100,
                success: 1.0,
                speed: 1.0,
                weight: 1.0,
                relevance: 1.0,
            },
            Audit {
                context_bytes: 300,
                success: 0.5,
                speed: 0.0,
                weight: 1.0,
                relevance: 1.0,
            },
        ];
        let service = category_score(Category::Service, &service_audits, 1.0).unwrap();
        // category-score.ts aggregateDimension over max(1, contextBytes):
        // success = (1*100 + 0.5*300)/400 = 0.625 -> 63 (JS rounds 62.5 up);
        // speed = severityWeightedAverage([1, 0]) = 1/3 -> 33; the rest are 1.
        assert_eq!(service.dimensions, [63.0, 33.0, 100.0, 100.0, 100.0]);
        // raw = 0.625*0.7 + (1/3)*0.3 = 0.5375; logNormalScore(0.5375, 0.5, 0.4) = 57.
        assert_eq!(service.score, 57.0);

        let environment = category_score(Category::Environment, &[], 1.0).unwrap();
        assert_eq!(environment.score, 100.0);
        let agent = category_score(Category::Agent, &[], 1.0).unwrap();
        assert_eq!(agent.score, 100.0);

        // composite.ts: 68*0.4 + 100*0.2 + 57*0.2 + 100*0.2 = 78.6 -> 79.
        let axis_score = composite(
            [68.0, environment.score, service.score, agent.score],
            DEFAULT_WEIGHTS,
        )
        .unwrap();
        assert_eq!(axis_score, 79.0);

        let mut runs = [run(1, axis_score), run(2, 90.0), run(3, 60.0)];
        runs[2].failed = true;
        let result = aggregate(&runs).unwrap();
        // Scored composites [79, 90] have median 84.5; both sit 5.5 away, so
        // aggregate.ts selectNearestMedian breaks the tie to run index 1.
        assert_eq!(result.representative, Some(0));
        let spread = result.spread.unwrap();
        assert_eq!((spread.median, spread.mean), (84.5, 84.5));
        assert_eq!((spread.min, spread.max), (79.0, 90.0));
        // sqrt((5.5^2 + 5.5^2) / 1) = 7.7781... -> 7.78.
        assert_eq!(spread.stdev, 7.78);
        assert_eq!(
            result.reliability,
            Reliability {
                succeeded: 2,
                total: 3,
                withheld: 0
            }
        );

        // compare.ts noiseBand: max(1, 2*4) = 8, so a 5-point move is unchanged.
        let comparison = compare_baseline(79.0, 84.0, Some(4.0), None, None).unwrap();
        assert_eq!(comparison.band, 8.0);
        assert_eq!(comparison.verdict, Movement::Unchanged);
    }
}
