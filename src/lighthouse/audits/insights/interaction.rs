//! The interaction and layout-shift insights: the phases of the slowest interaction, and the
//! elements behind the worst layout shift. Models: `INPBreakdown.js` and `CLSCulprits.js`.

use crate::lighthouse::artifacts::facts;
use serde_json::{json, Value};

use super::common::{fact_gap, run_insight, Category, Insight, Spec, State, Verdict};
use crate::lighthouse::audits::best_practices::common::{node, table};
use crate::lighthouse::{AuditCx, AuditResult};

/// The Web Vitals bounds for a layout shift: below 0.1 is good.
const CLS_GOOD: f64 = 0.1;

// --- INP breakdown ---------------------------------------------------------------------------------

const INP_BREAKDOWN: Spec = Spec {
    id: "inp-breakdown-insight",
    title: "Slowest interaction phases",
    description: "How the slowest interaction splits into input delay, work on the main thread and the presentation of the next frame.",
    category: Category::Inp,
    key: None,
};

pub(super) fn inp_breakdown_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&INP_BREAKDOWN, cx, judge_inp_breakdown)
}

fn judge_inp_breakdown(cx: &AuditCx<'_>) -> Verdict {
    if cx.artifacts.observed.inp_ms.is_none() {
        return Verdict::NotApplicable;
    }
    let Some(phases) = cx.artifacts.observed.inp_phases.as_ref() else {
        return Verdict::Error(
            "the slowest interaction has no dispatch time or handler time, so its phases are not known"
                .to_string(),
        );
    };
    let total = phases.input_delay_ms + phases.processing_ms + phases.presentation_delay_ms;
    let rows = vec![
        json!({"phase": "Input delay", "duration": format!("{:.0} ms", phases.input_delay_ms)}),
        json!({"phase": "Processing", "duration": format!("{:.0} ms", phases.processing_ms)}),
        json!({"phase": "Presentation delay", "duration": format!("{:.0} ms", phases.presentation_delay_ms)}),
        json!({"phase": "Total", "duration": format!("{total:.0} ms")}),
    ];
    Verdict::Judged(Insight {
        state: State::Informative,
        savings: None,
        wasted_bytes: None,
        numeric: None,
        details: table(
            &[("phase", "text", "Phase"), ("duration", "text", "Duration")],
            rows,
        ),
        warnings: vec![format!(
            "Modelled for the interaction on {}: input delay from the task list, processing from the handler's time, presentation as one frame plus forced layout.",
            phases.selector
        )],
        modelled: true,
    })
}

// --- CLS culprits ----------------------------------------------------------------------------------

const CLS_CULPRITS: Spec = Spec {
    id: "cls-culprits-insight",
    title: "Causes of layout shifts",
    description: "What moved on the page: the elements and resources behind the layout shifts.",
    category: Category::Cls,
    key: None,
};

pub(super) fn cls_culprits_insight(cx: &AuditCx<'_>) -> AuditResult {
    run_insight(&CLS_CULPRITS, cx, judge_cls_culprits)
}

fn judge_cls_culprits(cx: &AuditCx<'_>) -> Verdict {
    let Some(cls) = cx.metrics.cumulative_layout_shift.as_ref() else {
        return Verdict::Error(
            cx.metrics
                .error
                .clone()
                .unwrap_or_else(|| "the layout shift measure was not computed".to_string()),
        );
    };
    let shifts = &cx.artifacts.trace_elements.layout_shifts;
    if cls.value > 0.0 {
        if let Some(v) = fact_gap(cx, &[facts::LAYOUT_SHIFTS]) {
            return v;
        }
    }
    let state = if cls.value == 0.0 {
        State::Pass
    } else if cls.value < CLS_GOOD {
        State::Informative
    } else {
        State::Fail
    };
    let rows: Vec<Value> = shifts
        .iter()
        .map(|shift| {
            let causes: Vec<Value> = match shift.cause {
                "unsized-image" => {
                    vec![json!({"cause": "Image without a set size", "url": shift.cause_url})]
                }
                "web-font" => vec![json!({"cause": "Web font loading", "url": shift.cause_url})],
                "injected-content" => {
                    vec![json!({"cause": "Content injected into the page", "url": shift.cause_url})]
                }
                "late-stylesheet" => {
                    vec![json!({"cause": "Stylesheet applied late", "url": shift.cause_url})]
                }
                _ => Vec::new(),
            };
            json!({
                "node": node(&shift.selector, &shift.snippet),
                "score": shift.score,
                "subItems": {"type": "subitems", "items": causes},
            })
        })
        .collect();
    Verdict::Judged(Insight {
        state,
        savings: None,
        wasted_bytes: None,
        numeric: None,
        details: table(
            &[
                ("node", "node", "Element"),
                ("score", "numeric", "Shift score"),
            ],
            rows,
        ),
        warnings: vec![
            "The causes are the ones webfold attributes; animations that move layout are not attributed."
                .to_string(),
        ],
        modelled: true,
    })
}
