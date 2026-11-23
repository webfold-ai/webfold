//! Modelled Core Web Vitals and the performance score built from them. Every figure comes from
//! `probes.vitals`, which is webfold's own model (layout, its script runtime and measured request
//! timing), not field data. Every message says so.
//!
//! Thresholds are the published Core Web Vitals bands (LCP 2.5 s and 4 s, CLS 0.1 and 0.25, INP
//! 200 ms and 500 ms, FCP 1.8 s and 3 s, TTFB 800 ms and 1800 ms). The score uses Lighthouse's
//! scoring curves: each metric maps to a log-normal score that is 0.9 at its p10 value and 0.5 at
//! its median. Those constants are a built-in table, written on 2026-11-23 from Lighthouse v10 as
//! recalled, not re-checked against a later release.

use super::*;

/// Lighthouse v10 weights for the metrics webfold models. Speed Index and Time to Interactive are
/// not modelled, so the weights are renormalised over the four that are.
const WEIGHT_FCP: f64 = 0.10;
const WEIGHT_LCP: f64 = 0.25;
const WEIGHT_TBT: f64 = 0.30;
const WEIGHT_CLS: f64 = 0.25;

/// Total Blocking Time above this is the Lighthouse median (score 0.5).
const TBT_MEDIAN_MS: f64 = 600.0;

/// Modelled facts for one page, or None when the vitals were not collected.
fn vitals_of<'a>(
    inputs: &'a SiteInputs,
    page: &CrawledPage,
) -> Option<&'a crate::seo_probe::vitals::VitalsFacts> {
    let v = inputs.probes.vitals.get(page_index(inputs, page)?)?;
    v.error.is_none().then_some(v)
}

/// Whether webfold has a modelled TTFB for this page. The TTFB estimate from the fetch time
/// stands in only when it does not.
pub(super) fn has_modelled_ttfb(inputs: &SiteInputs, page: &CrawledPage) -> bool {
    vitals_of(inputs, page).is_some_and(|v| v.ttfb_ms.is_some())
}

/// Three bands for one metric: good up to `good`, needs improvement up to `poor`, poor above.
/// Emits a Warn when the value is above `good`; `penalized` only when it is poor.
#[allow(clippy::too_many_arguments)]
fn band(
    out: &mut Vec<Finding>,
    url: Option<&str>,
    code: &'static str,
    metric: &str,
    shown: String,
    value: f64,
    (good, good_label): (f64, &str),
    (poor, poor_label): (f64, &str),
    extra: &str,
) {
    if value <= good {
        return;
    }
    let poor_band = value > poor;
    let label = if poor_band {
        "poor"
    } else {
        "needs improvement"
    };
    warn(
        out,
        code,
        url,
        poor_band,
        format!(
            "webfold's modelled {metric} is {shown} ({label}; good up to {good_label}, poor above {poor_label}){extra}"
        ),
    );
}

/// The four CWV bands, modelled TTFB, and the TBT and score checks.
pub(super) fn checks(
    inputs: &SiteInputs,
    page: &CrawledPage,
    url: Option<&str>,
    out: &mut Vec<Finding>,
) {
    let Some(v) = vitals_of(inputs, page) else {
        return;
    };
    if let Some(lcp) = v.lcp_ms {
        let element = v
            .lcp_element
            .as_deref()
            .map(|e| format!("; element {e}"))
            .unwrap_or_default();
        band(
            out,
            url,
            "PERF_CWV_LCP",
            "LCP",
            format!("{lcp} ms"),
            lcp as f64,
            (2500.0, "2.5 s"),
            (4000.0, "4 s"),
            &element,
        );
    }
    if let Some(cls) = v.cls {
        let sources = if v.cls_sources.is_empty() {
            String::new()
        } else {
            format!("; sources: {}", list(&v.cls_sources, 3))
        };
        band(
            out,
            url,
            "PERF_CWV_CLS",
            "CLS",
            format!("{cls:.3}"),
            f64::from(cls),
            (0.1, "0.1"),
            (0.25, "0.25"),
            &sources,
        );
    }
    if let Some(inp) = v.inp_ms {
        band(
            out,
            url,
            "PERF_CWV_INP",
            "INP",
            format!("{inp} ms"),
            inp as f64,
            (200.0, "200 ms"),
            (500.0, "500 ms"),
            "; the synthetic click from webfold's engine, not a field interaction",
        );
    }
    if let Some(fcp) = v.fcp_ms {
        band(
            out,
            url,
            "PERF_CWV_FCP",
            "FCP",
            format!("{fcp} ms"),
            fcp as f64,
            (1800.0, "1.8 s"),
            (3000.0, "3 s"),
            "",
        );
    }
    if let Some(ttfb) = v.ttfb_ms {
        band(
            out,
            url,
            "PERF_CWV_TTFB",
            "TTFB",
            format!("{ttfb} ms"),
            ttfb as f64,
            (800.0, "800 ms"),
            (1800.0, "1800 ms"),
            "",
        );
    }
    if let Some(tbt) = v.tbt_ms {
        let tbt = tbt as f64;
        if tbt > TBT_MEDIAN_MS {
            warn(
                out,
                "PERF_TBT_HIGH",
                url,
                true,
                format!(
                    "webfold's modelled Total Blocking Time is {tbt} ms (over {TBT_MEDIAN_MS} ms, the Lighthouse median)"
                ),
            );
        } else if tbt > 0.0 {
            warn(
                out,
                "PERF_LONG_TASKS",
                url,
                false,
                format!(
                    "webfold's modelled Total Blocking Time is {tbt} ms, so at least one main-thread task ran over 50 ms"
                ),
            );
        }
    }
    performance_score(v, url, out);
}

/// The composite performance score from the four modelled metrics. Below 50 is flagged.
fn performance_score(
    v: &crate::seo_probe::vitals::VitalsFacts,
    url: Option<&str>,
    out: &mut Vec<Finding>,
) {
    let (Some(fcp), Some(lcp), Some(tbt), Some(cls)) = (v.fcp_ms, v.lcp_ms, v.tbt_ms, v.cls) else {
        return;
    };
    let parts = [
        (WEIGHT_FCP, lognormal_score(fcp as f64, 1800.0, 3000.0)),
        (WEIGHT_LCP, lognormal_score(lcp as f64, 2500.0, 4000.0)),
        (
            WEIGHT_TBT,
            lognormal_score(tbt as f64, 200.0, TBT_MEDIAN_MS),
        ),
        (WEIGHT_CLS, lognormal_score(f64::from(cls), 0.1, 0.25)),
    ];
    let total: f64 = parts.iter().map(|(w, _)| w).sum();
    let score = parts.iter().map(|(w, s)| w * s).sum::<f64>() / total * 100.0;
    let score = score.round();
    if score < 50.0 {
        warn(
            out,
            "PERF_SCORE_LOW",
            url,
            true,
            format!(
                "webfold's modelled performance score is {score:.0}/100 (below 50), from modelled FCP {fcp} ms, LCP {lcp} ms, TBT {tbt} ms and CLS {cls:.3}; Speed Index and Time to Interactive are not modelled, so their weight is shared out"
            ),
        );
    }
}

/// Lighthouse-style score in 0..=1: `1 - Φ((ln x - ln median) / σ)` with σ set so the p10 value
/// scores 0.9. A value of zero or less scores 1.
fn lognormal_score(x: f64, p10: f64, median: f64) -> f64 {
    if x <= 0.0 {
        return 1.0;
    }
    // Φ⁻¹(0.9)
    const Z90: f64 = 1.281_551_565_545_864_8;
    let sigma = (median.ln() - p10.ln()) / Z90;
    let z = (x.ln() - median.ln()) / sigma;
    1.0 - normal_cdf(z)
}

fn normal_cdf(z: f64) -> f64 {
    0.5 * (1.0 + erf(z / std::f64::consts::SQRT_2))
}

/// Abramowitz and Stegun 7.1.26, absolute error below 1.5e-7.
fn erf(x: f64) -> f64 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    let x = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let poly = ((((1.061_405_429 * t - 1.453_152_027) * t + 1.421_413_741) * t - 0.284_496_736)
        * t
        + 0.254_829_592)
        * t;
    sign * (1.0 - poly * (-x * x).exp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_curve_matches_its_anchor_points() {
        assert!((lognormal_score(1800.0, 1800.0, 3000.0) - 0.9).abs() < 0.001);
        assert!((lognormal_score(3000.0, 1800.0, 3000.0) - 0.5).abs() < 0.001);
        assert!(lognormal_score(0.0, 1800.0, 3000.0) > 0.99);
        assert!(lognormal_score(10_000.0, 1800.0, 3000.0) < 0.05);
    }
}
