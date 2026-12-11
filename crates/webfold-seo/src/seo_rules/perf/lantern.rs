//! Modelled Speed Index and Time to Interactive, from webfold's Lantern simulator
//! (`crate::lighthouse::lantern::simulate` over `crate::lighthouse::artifacts::gather`).
//!
//! The simulation runs once per rendered page and both rules read its result, so the cost is one
//! simulation per page that the engine ran. Every figure is modelled, and every message says so.
//! Thresholds are Lighthouse's own curve points (speed index warn above 3387 ms and fail above
//! 5800 ms; interactive warn above 3785 ms and fail above 7300 ms), as the incumbents use them.

use super::*;
use crate::lighthouse::lantern::Metrics;

/// Speed Index above this is a warning; above `SPEED_INDEX_FAIL_MS`, a failure.
const SPEED_INDEX_WARN_MS: f64 = 3387.0;
const SPEED_INDEX_FAIL_MS: f64 = 5800.0;
/// Time to Interactive above this is a warning; above `INTERACTIVE_FAIL_MS`, a failure.
const INTERACTIVE_WARN_MS: f64 = 3785.0;
const INTERACTIVE_FAIL_MS: f64 = 7300.0;

pub(super) const SPEED_INDEX_CODE: &str = "PERF_SPEED_INDEX_MODELLED";
pub(super) const INTERACTIVE_CODE: &str = "PERF_INTERACTIVE_MODELLED";

/// The severity of a modelled value against a warn and a fail point, or `None` when it passes.
fn band(value: f64, warn_over: f64, fail_over: f64) -> Option<SignalSeverity> {
    if value > fail_over {
        Some(SignalSeverity::Fail)
    } else if value > warn_over {
        Some(SignalSeverity::Warn)
    } else {
        None
    }
}

/// The findings for one simulation result. Pure, so the thresholds can be tested without a page.
pub(super) fn findings_for(metrics: &Metrics, url: Option<&str>) -> Vec<Finding> {
    let mut out = Vec::new();
    if let Some(si) = metrics.speed_index.as_ref() {
        if let Some(sev) = band(si.value, SPEED_INDEX_WARN_MS, SPEED_INDEX_FAIL_MS) {
            out.push(finding(
                CATEGORY,
                SPEED_INDEX_CODE,
                sev,
                format!(
                    "Modelled Speed Index is {:.0} ms (webfold's Lantern simulation, not a measurement; warn above {SPEED_INDEX_WARN_MS:.0} ms, fail above {SPEED_INDEX_FAIL_MS:.0} ms)",
                    si.value
                ),
                url,
                true,
            ));
        }
    }
    if let Some(tti) = metrics.interactive.as_ref() {
        if let Some(sev) = band(tti.value, INTERACTIVE_WARN_MS, INTERACTIVE_FAIL_MS) {
            out.push(finding(
                CATEGORY,
                INTERACTIVE_CODE,
                sev,
                format!(
                    "Modelled Time to Interactive is {:.0} ms (webfold's Lantern simulation, not a measurement; warn above {INTERACTIVE_WARN_MS:.0} ms, fail above {INTERACTIVE_FAIL_MS:.0} ms)",
                    tti.value
                ),
                url,
                true,
            ));
        }
    }
    out
}

/// Runs the simulation for a rendered page once and emits both rules' findings. Pages the engine
/// did not run are skipped, so an unrendered page costs nothing.
pub(super) fn lantern_checks(
    inputs: &SiteInputs,
    page: &CrawledPage,
    url: Option<&str>,
    out: &mut Vec<Finding>,
) {
    let Some(index) = page_index(inputs, page) else {
        return;
    };
    let Some(render) = inputs.probes.render.get(index) else {
        return;
    };
    if !render.ran || render.error.is_some() {
        return;
    }
    let settings = crate::lighthouse::Settings::default();
    let artifacts = crate::lighthouse::artifacts::gather(inputs, index, &settings);
    let metrics = crate::lighthouse::lantern::simulate(&artifacts, &settings);
    if metrics.error.is_some() {
        return;
    }
    out.extend(findings_for(&metrics, url));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lighthouse::lantern::MetricValue;

    fn metric(value: f64) -> Option<MetricValue> {
        Some(MetricValue {
            value,
            optimistic: None,
            pessimistic: None,
            simulated: true,
        })
    }

    #[test]
    fn speed_index_bands_use_lighthouse_points() {
        let at = |v| {
            findings_for(
                &Metrics {
                    speed_index: metric(v),
                    ..Default::default()
                },
                None,
            )
        };
        assert!(at(3000.0).is_empty());
        assert!(at(3387.0).is_empty());
        let warn = at(4000.0);
        assert_eq!(warn.len(), 1);
        assert_eq!(warn[0].code, SPEED_INDEX_CODE);
        assert_eq!(warn[0].severity, SignalSeverity::Warn);
        let fail = at(6000.0);
        assert_eq!(fail[0].severity, SignalSeverity::Fail);
        assert!(fail[0].message.contains("Modelled"));
    }

    #[test]
    fn interactive_bands_use_lighthouse_points() {
        let at = |v| {
            findings_for(
                &Metrics {
                    interactive: metric(v),
                    ..Default::default()
                },
                None,
            )
        };
        assert!(at(3785.0).is_empty());
        assert_eq!(at(3786.0)[0].severity, SignalSeverity::Warn);
        assert_eq!(at(7301.0)[0].severity, SignalSeverity::Fail);
        assert_eq!(at(7301.0)[0].code, INTERACTIVE_CODE);
    }

    #[test]
    fn missing_metrics_are_silent() {
        assert!(findings_for(&Metrics::default(), None).is_empty());
    }

    #[test]
    fn unrendered_page_is_not_simulated() {
        use crate::seo_probe::render::RenderFacts;
        use crate::seo_rules::Probes;
        let page = CrawledPage {
            url: "https://ex.test/".into(),
            status: 200,
            ..Default::default()
        };
        let inputs = SiteInputs {
            start_url: page.url.clone(),
            pages: vec![page.clone()],
            probes: Probes {
                render: vec![RenderFacts::default()],
                ..Default::default()
            },
            ..Default::default()
        };
        let mut out = Vec::new();
        lantern_checks(&inputs, &page, Some(&page.url), &mut out);
        assert!(out.is_empty());
    }
}
