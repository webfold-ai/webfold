//! Lighthouse-compatible page audits on webfold's own engine: no Chrome and no Node.
//!
//! The audit ids, categories, weights, score modes and scoring functions follow Google Lighthouse
//! 13.6.0 as catalogued in `docs/seo/incumbents/lighthouse.tsv` and `lighthouse-engine.md` (the latter in webfold-marketing, `docs/competitors/seo-incumbents/`). What
//! differs is where the inputs come from: Lighthouse gathers artifacts from Chrome over the
//! DevTools protocol; here [`artifacts::gather`] builds them from webfold's fetch backend, script
//! runtime, layout engine and WCAG rule engine. Simulated metrics come from [`lantern`], a port of
//! the Lantern simulator Lighthouse itself uses for its throttled figures.
//!
//! Layout of the module, one owner per file:
//! - [`artifacts`]: everything gathered for one page.
//! - [`lantern`]: dependency graph, network and CPU simulation, simulated metrics.
//! - [`scoring`]: the log-normal score, score normalisation, category scores.
//! - [`config`]: categories, audit references with weights and groups, throttling constants.
//! - [`audits`]: one function per Lighthouse audit id.
//! - [`axe`]: the accessibility rules behind the accessibility category, with axe-core's rule ids.
//! - [`lhr`]: the result in Lighthouse's JSON shape.
//! - [`site`]: many pages: discovery, sampling, a job queue, score history, budgets, reports.

pub mod artifacts;
pub mod audits;
pub mod axe;
pub mod config;
pub mod lantern;
pub mod lhr;
pub mod scoring;
pub mod site;

/// The device class an audit emulates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FormFactor {
    #[default]
    Mobile,
    Desktop,
}

/// Options for one Lighthouse run.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    pub form_factor: FormFactor,
    /// Category ids to run (`performance`, `accessibility`, `best-practices`, `seo`,
    /// `agentic-browsing`). Empty means all.
    pub only_categories: Vec<String>,
    /// False in unit tests with an in-memory backend: nothing opens its own socket.
    pub live_network: bool,
}

/// How an audit's score is to be read. Mirrors Lighthouse's `scoreDisplayMode`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScoreDisplayMode {
    Numeric,
    Binary,
    MetricSavings,
    Informative,
    Manual,
    NotApplicable,
    Error,
}

impl ScoreDisplayMode {
    /// The string Lighthouse writes in its result JSON.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Numeric => "numeric",
            Self::Binary => "binary",
            Self::MetricSavings => "metricSavings",
            Self::Informative => "informative",
            Self::Manual => "manual",
            Self::NotApplicable => "notApplicable",
            Self::Error => "error",
        }
    }
}

/// The result of one audit, before it is written as Lighthouse JSON.
#[derive(Debug, Clone)]
pub struct AuditResult {
    /// The Lighthouse audit id, exactly as Lighthouse spells it.
    pub id: &'static str,
    pub title: String,
    pub description: String,
    /// 0.0 to 1.0, or `None` for manual, not-applicable and errored audits.
    pub score: Option<f64>,
    pub score_display_mode: ScoreDisplayMode,
    pub numeric_value: Option<f64>,
    /// `millisecond`, `byte`, `unitless` or `element`.
    pub numeric_unit: Option<&'static str>,
    pub display_value: Option<String>,
    /// Lighthouse's `details` object (table, opportunity, list, debugdata and so on).
    pub details: Option<serde_json::Value>,
    /// Estimated savings per metric acronym (`FCP`, `LCP`, `TBT`, `CLS`, `INP`).
    pub metric_savings: Vec<(&'static str, f64)>,
    pub warnings: Vec<String>,
    pub error_message: Option<String>,
    /// True when the figure comes from webfold's model and not from a measurement, so reports
    /// can say so.
    pub modelled: bool,
}

impl AuditResult {
    /// A result with the given id and mode and nothing else set.
    pub fn new(id: &'static str, mode: ScoreDisplayMode) -> Self {
        Self {
            id,
            title: String::new(),
            description: String::new(),
            score: None,
            score_display_mode: mode,
            numeric_value: None,
            numeric_unit: None,
            display_value: None,
            details: None,
            metric_savings: Vec::new(),
            warnings: Vec::new(),
            error_message: None,
            modelled: false,
        }
    }
}

/// What an audit function may read.
pub struct AuditCx<'a> {
    pub artifacts: &'a artifacts::Artifacts,
    pub settings: &'a Settings,
    /// Simulated and observed metrics for this page.
    pub metrics: &'a lantern::Metrics,
    /// The site-audit inputs for this page (one crawled page, with every collector's facts), so an
    /// audit can reuse facts and rule findings that already exist.
    pub inputs: &'a crate::seo_audit::SiteInputs,
    /// The rule families' findings for this page.
    pub findings: &'a [crate::seo_audit::Finding],
}

/// One audit: its Lighthouse id and the function that computes it.
pub struct AuditDef {
    pub id: &'static str,
    pub run: fn(&AuditCx<'_>) -> AuditResult,
}

/// Audit page `page` of a finished site audit: gather its artifacts, simulate its metrics, run
/// every audit and score the categories. `findings` are the rule families' findings for the site.
pub fn run(
    inputs: &crate::seo_audit::SiteInputs,
    page: usize,
    findings: &[crate::seo_audit::Finding],
    settings: &Settings,
) -> lhr::Lhr {
    let started = std::time::Instant::now();
    let artifacts = artifacts::gather(inputs, page, settings);
    let metrics = lantern::simulate(&artifacts, settings);
    let cx = AuditCx {
        artifacts: &artifacts,
        settings,
        metrics: &metrics,
        inputs,
        findings,
    };
    let audits: Vec<AuditResult> = audits::all().iter().map(|def| (def.run)(&cx)).collect();
    let categories = config::categories()
        .iter()
        .filter(|c| {
            settings.only_categories.is_empty()
                || settings.only_categories.iter().any(|id| id == c.id)
        })
        .map(|c| {
            // A ref whose audit did not run counts as an errored audit, as in Lighthouse.
            let items: Vec<scoring::CategoryItem> = c
                .audit_refs
                .iter()
                .map(|r| {
                    let audit = audits.iter().find(|a| a.id == r.id);
                    scoring::CategoryItem {
                        score: audit.and_then(|a| a.score),
                        weight: r.weight,
                        mode: audit.map_or(ScoreDisplayMode::Error, |a| a.score_display_mode),
                    }
                })
                .collect();
            lhr::CategoryResult {
                id: c.id,
                title: c.title,
                score: scoring::category_score_items(&items),
            }
        })
        .collect();
    lhr::Lhr {
        rendered: artifacts.rendered && !artifacts.rendered_html.is_empty(),
        main_document_status: artifacts.main_document_status,
        requested_url: artifacts.url.requested_url.clone(),
        final_url: artifacts.url.final_displayed_url.clone(),
        fetch_time: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        settings: settings.clone(),
        audits,
        categories,
        accessibility: artifacts.accessibility.clone(),
        run_warnings: artifacts.gaps.iter().map(artifacts::Gap::render).collect(),
        runtime_error: artifacts.error.clone().or_else(|| metrics.error.clone()),
        total_ms: started.elapsed().as_millis() as u64,
    }
}
