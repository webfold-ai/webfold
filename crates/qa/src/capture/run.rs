//! `visual run`: capture every configured page, compare against baselines, and collect a
//! report.

use super::cdp::CdpBackend;
use super::config::{BackendKind, OnMissingBaseline, QaConfig, TargetConfig};
use super::inprocess::WebfoldBackend;
use super::serve::StaticServer;
use super::targets::{expand_all, local_url, Location, Page, TargetError};
use super::{CaptureBackend, CaptureRequest, ConsoleEntry, NetworkEntry, Viewport};
use crate::agent::invariant::AuditReport;
use crate::visual::baseline::{BaselineError, BaselineKey, BaselineStore};
use crate::visual::diff::{
    compare_images_with, load_mask, pixelmatch_threshold, DiffConfig, DiffOptions, DiffResult,
    MetricsConfig,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error(transparent)]
    Target(#[from] TargetError),
    #[error(transparent)]
    Baseline(#[from] BaselineError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("cannot start the local static server: {0}")]
    Serve(String),
    #[error("{0}")]
    Other(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemStatus {
    /// Matches the baseline within the configured tolerance.
    Passed,
    /// Differs from the baseline beyond tolerance (or the sizes mismatch under `Fail`).
    Failed,
    /// No baseline exists yet; a candidate is pending.
    New,
    /// The candidate was accepted as the new baseline during this run.
    Accepted,
    /// The page could not be captured or compared.
    Error,
}

/// Files written for one item, relative to the output directory.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ItemFiles {
    pub baseline: Option<String>,
    pub current: Option<String>,
    pub diff: Option<String>,
}

/// One screenshot step of an item. Plain visual items have exactly one step.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StepReport {
    pub name: String,
    pub screenshot: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemReport {
    /// Stable identifier (the baseline key id).
    pub id: String,
    pub name: String,
    pub viewport: Viewport,
    pub theme: String,
    pub locale: String,
    pub url: String,
    pub status: ItemStatus,
    pub error: Option<String>,
    pub diff: Option<DiffResult>,
    pub baseline_blake3: Option<String>,
    pub current_blake3: Option<String>,
    /// Branch the compared baseline came from (may be the fallback branch).
    pub baseline_branch: Option<String>,
    pub files: ItemFiles,
    pub steps: Vec<StepReport>,
    pub a11y: Option<AuditReport>,
    pub console: Vec<ConsoleEntry>,
    pub network: Vec<NetworkEntry>,
    pub warnings: Vec<String>,
    pub backend: String,
    pub capture_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Summary {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub new: usize,
    pub accepted: usize,
    pub errors: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunReport {
    pub version: u32,
    pub started_at: chrono::DateTime<chrono::Utc>,
    pub duration_ms: u64,
    pub branch: String,
    pub backend: String,
    pub on_missing_baseline: OnMissingBaseline,
    pub summary: Summary,
    pub items: Vec<ItemReport>,
}

impl RunReport {
    /// True when the run should exit non-zero: any failed or errored item, or a new baseline
    /// under `on_missing_baseline = "fail"`.
    pub fn has_regressions(&self) -> bool {
        self.summary.failed > 0
            || self.summary.errors > 0
            || (self.summary.new > 0 && self.on_missing_baseline == OnMissingBaseline::Fail)
    }
}

#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    /// Accept every failed/new candidate as the baseline after comparing.
    pub update_baselines: bool,
    /// Only run pages whose name contains this string.
    pub only: Option<String>,
    /// Overrides the configured/detected branch.
    pub branch: Option<String>,
}

/// Branch name from CI environment variables, then git, then `main`.
pub fn detect_branch() -> String {
    for var in [
        "GITHUB_HEAD_REF",
        "GITHUB_REF_NAME",
        "CI_COMMIT_REF_NAME",
        "BRANCH_NAME",
    ] {
        if let Ok(v) = std::env::var(var) {
            if !v.trim().is_empty() {
                return v.trim().to_string();
            }
        }
    }
    std::process::Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && s != "HEAD")
        .unwrap_or_else(|| "main".to_string())
}

struct Job {
    page: usize,
    viewport: Viewport,
    theme: String,
    locale: String,
    key: BaselineKey,
}

fn matrix(cfg: &QaConfig, pages: &[Page]) -> Vec<Job> {
    let mut jobs = Vec::new();
    for (pi, page) in pages.iter().enumerate() {
        let t = &cfg.targets[page.target];
        let themes = if t.themes.is_empty() {
            &cfg.matrix.themes
        } else {
            &t.themes
        };
        let locales = if t.locales.is_empty() {
            &cfg.matrix.locales
        } else {
            &t.locales
        };
        for vp in &cfg.viewports {
            if !t.viewports.is_empty() && !t.viewports.contains(&vp.name) {
                continue;
            }
            for theme in themes {
                for locale in locales {
                    jobs.push(Job {
                        page: pi,
                        viewport: vp.clone(),
                        theme: theme.clone(),
                        locale: locale.clone(),
                        key: BaselineKey::new(&page.name, vp.width, vp.height, theme, locale),
                    });
                }
            }
        }
    }
    jobs
}

fn encode_png(img: &image::RgbaImage) -> Result<Vec<u8>, RunError> {
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, image::ImageFormat::Png)
        .map_err(|e| RunError::Other(format!("png encode: {e}")))?;
    Ok(buf.into_inner())
}

fn diff_options(cfg: &QaConfig, t: &TargetConfig, mask: Option<&image::RgbaImage>) -> DiffOptions {
    DiffOptions {
        config: DiffConfig {
            threshold: pixelmatch_threshold(t.threshold.unwrap_or(cfg.compare.threshold)),
            max_diff_percentage: t
                .max_diff_percentage
                .unwrap_or(cfg.compare.max_diff_percentage),
            detect_antialiasing: cfg.compare.detect_antialiasing,
            ..DiffConfig::default()
        },
        size_policy: cfg.compare.size_policy,
        ignore_rects: t.ignore.clone(),
        ignore_mask: mask.cloned(),
        region_merge_distance: cfg.compare.region_merge_distance,
        metrics: MetricsConfig {
            ssim: cfg.compare.ssim,
            ciede2000: cfg.compare.ciede2000,
        },
    }
}

fn file_url(root: &Path, rel: &str) -> Result<String, RunError> {
    let path_part = rel.split('?').next().unwrap_or(rel);
    let abs = std::fs::canonicalize(root.join(path_part))?;
    url::Url::from_file_path(&abs)
        .map(|u| u.to_string())
        .map_err(|()| RunError::Other(format!("cannot build a file URL for {}", abs.display())))
}

struct Ctx {
    backend: Arc<dyn CaptureBackend>,
    backend_kind: BackendKind,
    cfg: QaConfig,
    store: BaselineStore,
    branch: String,
    out: PathBuf,
    pages: Vec<Page>,
    servers: HashMap<PathBuf, String>, // root -> base url
    masks: HashMap<usize, image::RgbaImage>,
}

async fn run_job(ctx: Arc<Ctx>, job: Job) -> ItemReport {
    let page = &ctx.pages[job.page];
    let target = &ctx.cfg.targets[page.target];
    let id = job.key.id();
    let mut item = ItemReport {
        id: id.clone(),
        name: page.name.clone(),
        viewport: job.viewport.clone(),
        theme: job.theme.clone(),
        locale: job.locale.clone(),
        url: String::new(),
        status: ItemStatus::Error,
        error: None,
        diff: None,
        baseline_blake3: None,
        current_blake3: None,
        baseline_branch: None,
        files: ItemFiles::default(),
        steps: Vec::new(),
        a11y: None,
        console: Vec::new(),
        network: Vec::new(),
        warnings: Vec::new(),
        backend: ctx.backend.name().to_string(),
        capture_ms: 0,
    };

    if page.needs_javascript && ctx.backend_kind == BackendKind::Webfold {
        item.error = Some(
            "Storybook stories are rendered by JavaScript, which the in-process webfold backend \
             does not run; set capture.backend = \"cdp\" and point capture.cdp_endpoint at a \
             JavaScript-capable browser"
                .into(),
        );
        return item;
    }

    // Resolve the URL for this backend.
    let url = match (&page.location, ctx.backend_kind) {
        (Location::Url(u), _) => u.clone(),
        (Location::Local { root, rel }, BackendKind::Webfold) => match file_url(root, rel) {
            Ok(u) => u,
            Err(e) => {
                item.error = Some(e.to_string());
                return item;
            }
        },
        (Location::Local { root, rel }, BackendKind::Cdp) => match ctx.servers.get(root) {
            Some(base) => local_url(base, rel),
            None => {
                item.error = Some(format!("no static server for {}", root.display()));
                return item;
            }
        },
    };
    item.url = url.clone();

    let mut req = CaptureRequest::new(url, job.viewport.clone());
    req.scale = ctx.cfg.capture.scale;
    req.full_page = target.full_page.unwrap_or(ctx.cfg.capture.full_page);
    req.max_full_page_height = ctx.cfg.capture.max_full_page_height;
    req.theme = job.theme.clone();
    req.locale = job.locale.clone();
    req.wait_ms = ctx.cfg.capture.wait_ms;
    req.timeout_ms = ctx.cfg.capture.timeout_ms;
    req.collect_html = ctx.cfg.capture.a11y;

    let started = std::time::Instant::now();
    let out = match ctx.backend.capture(&req).await {
        Ok(o) => o,
        Err(e) => {
            item.error = Some(e.to_string());
            item.capture_ms = started.elapsed().as_millis() as u64;
            return item;
        }
    };
    item.capture_ms = started.elapsed().as_millis() as u64;
    item.console = out.console;
    item.network = out.network;
    item.warnings = out.warnings;
    item.backend = out.backend;

    // Accessibility audit of the captured HTML.
    if let Some(html) = out.html.filter(|_| ctx.cfg.capture.a11y) {
        let (w, h) = (
            i64::from(job.viewport.width),
            i64::from(job.viewport.height),
        );
        item.a11y = tokio::task::spawn_blocking(move || {
            crate::agent::rendered::audit_rendered(&html, w, h, None)
        })
        .await
        .ok();
    }

    let current = out.image;
    let rel_current = format!("current/{id}.png");
    let write = |rel: &str, bytes: &[u8]| crate::fsutil::write_atomic(&ctx.out.join(rel), bytes);
    match encode_png(&current).and_then(|b| {
        item.current_blake3 = Some(blake3::hash(&b).to_hex().to_string());
        write(&rel_current, &b).map_err(RunError::from)
    }) {
        Ok(()) => item.files.current = Some(rel_current.clone()),
        Err(e) => {
            item.error = Some(format!("cannot write screenshot: {e}"));
            return item;
        }
    }
    item.steps.push(StepReport {
        name: "load".into(),
        screenshot: item.files.current.clone(),
    });

    // Compare with the baseline.
    let resolved = match ctx
        .store
        .resolve(&ctx.branch, &ctx.cfg.run.fallback_branch, &job.key)
    {
        Ok(r) => r,
        Err(e) => {
            item.error = Some(e.to_string());
            return item;
        }
    };
    let Some((entry, from_branch)) = resolved else {
        match ctx.store.propose(&ctx.branch, &job.key, &current, None) {
            Ok(_) => item.status = ItemStatus::New,
            Err(e) => item.error = Some(e.to_string()),
        }
        return item;
    };
    item.baseline_branch = Some(from_branch);
    item.baseline_blake3 = Some(entry.blake3.clone());
    let base_img = match ctx.store.load_image(&entry.blake3) {
        Ok(i) => i,
        Err(e) => {
            item.error = Some(e.to_string());
            return item;
        }
    };
    if let Ok(bytes) = encode_png(&base_img) {
        let rel = format!("baseline/{id}.png");
        if write(&rel, &bytes).is_ok() {
            item.files.baseline = Some(rel);
        }
    }

    let mask = ctx.masks.get(&page.target);
    let opts = diff_options(&ctx.cfg, target, mask);
    let diff_rel = format!("diff/{id}.png");
    let diff_path = ctx.out.join(&diff_rel);
    let result = {
        let (b, c, p) = (base_img, current.clone(), diff_path.clone());
        tokio::task::spawn_blocking(move || compare_images_with(&b, &c, &opts, Some(&p)))
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r.map_err(|e| e.to_string()))
    };
    match result {
        Ok(diff) => {
            let passed = diff.passed;
            if diff.diff_pixels > 0 || !passed {
                item.files.diff = Some(diff_rel);
            } else {
                let _ = std::fs::remove_file(&diff_path);
            }
            item.diff = Some(diff);
            if passed {
                item.status = ItemStatus::Passed;
                // Within tolerance: any older pending candidate is stale.
                if let Err(e) = ctx.store.discard_pending(&ctx.branch, &job.key) {
                    item.warnings
                        .push(format!("could not clear stale pending candidate: {e}"));
                }
            } else {
                item.status = ItemStatus::Failed;
                if let Err(e) = ctx
                    .store
                    .propose(&ctx.branch, &job.key, &current, Some(&entry))
                {
                    item.error = Some(e.to_string());
                    item.status = ItemStatus::Error;
                }
            }
        }
        Err(msg) => {
            // A size mismatch under the `fail` policy is a regression, not a tooling error.
            let is_size = msg.contains("size mismatch");
            item.error = Some(msg);
            if is_size {
                item.status = ItemStatus::Failed;
                if let Err(e) = ctx
                    .store
                    .propose(&ctx.branch, &job.key, &current, Some(&entry))
                {
                    item.error = Some(e.to_string());
                    item.status = ItemStatus::Error;
                }
            }
        }
    }
    item
}

fn make_backend(cfg: &QaConfig) -> Arc<dyn CaptureBackend> {
    match cfg.capture.backend {
        BackendKind::Webfold => Arc::new(WebfoldBackend {
            allow_loopback: cfg.capture.allow_loopback,
            theme_attribute: cfg.capture.theme_attribute.clone(),
        }),
        BackendKind::Cdp => Arc::new(CdpBackend::new(
            cfg.capture.cdp_endpoint.clone().unwrap_or_default(),
        )),
    }
}

/// Runs a whole configuration with an explicit backend (tests and embedders can supply their
/// own [`CaptureBackend`]; `backend_kind` only selects how local files are exposed).
pub async fn run_with_backend(
    cfg: &QaConfig,
    opts: &RunOptions,
    backend: Arc<dyn CaptureBackend>,
) -> Result<RunReport, RunError> {
    let started_at = chrono::Utc::now();
    let t0 = std::time::Instant::now();
    let branch = opts
        .branch
        .clone()
        .or_else(|| cfg.run.branch.clone())
        .unwrap_or_else(detect_branch);

    let mut pages = expand_all(&cfg.targets)?;
    if let Some(only) = &opts.only {
        pages.retain(|p| p.name.contains(only.as_str()));
    }
    let jobs = matrix(cfg, &pages);

    // Static servers for local targets that a remote CDP browser must load over HTTP.
    let mut servers_keep: Vec<StaticServer> = Vec::new();
    let mut servers: HashMap<PathBuf, String> = HashMap::new();
    if cfg.capture.backend == BackendKind::Cdp {
        let bind: std::net::SocketAddr = cfg.capture.serve_bind.parse().map_err(|e| {
            RunError::Serve(format!(
                "capture.serve_bind '{}': {e}",
                cfg.capture.serve_bind
            ))
        })?;
        for p in &pages {
            if let Location::Local { root, .. } = &p.location {
                if !servers.contains_key(root) {
                    let srv = StaticServer::start(root, bind)
                        .await
                        .map_err(|e| RunError::Serve(e.to_string()))?;
                    servers.insert(root.clone(), srv.base_url(&cfg.capture.serve_host));
                    servers_keep.push(srv);
                }
            }
        }
    }

    // Ignore masks, loaded once per target.
    let mut masks = HashMap::new();
    for (i, t) in cfg.targets.iter().enumerate() {
        if let Some(mp) = &t.ignore_mask {
            let m = load_mask(mp).map_err(|e| {
                RunError::Other(format!(
                    "target '{}': ignore_mask {}: {e}",
                    t.name,
                    mp.display()
                ))
            })?;
            masks.insert(i, m);
        }
    }

    std::fs::create_dir_all(&cfg.run.output_dir)?;
    let ctx = Arc::new(Ctx {
        backend,
        backend_kind: cfg.capture.backend,
        cfg: cfg.clone(),
        store: BaselineStore::open(&cfg.run.baseline_dir),
        branch: branch.clone(),
        out: cfg.run.output_dir.clone(),
        pages,
        servers,
        masks,
    });

    let sem = Arc::new(tokio::sync::Semaphore::new(cfg.capture.concurrency.max(1)));
    let mut set = tokio::task::JoinSet::new();
    for job in jobs {
        let ctx = ctx.clone();
        let sem = sem.clone();
        set.spawn(async move {
            let _permit = sem.acquire_owned().await;
            let key = job.key.clone();
            (key, run_job(ctx, job).await)
        });
    }
    let mut items = Vec::new();
    while let Some(r) = set.join_next().await {
        match r {
            Ok((_, item)) => items.push(item),
            Err(e) => return Err(RunError::Other(format!("capture task failed: {e}"))),
        }
    }
    items.sort_by(|a, b| {
        (&a.name, &a.viewport.name, &a.theme, &a.locale).cmp(&(
            &b.name,
            &b.viewport.name,
            &b.theme,
            &b.locale,
        ))
    });

    // Accept candidates when asked to.
    let accept_new =
        opts.update_baselines || cfg.run.on_missing_baseline == OnMissingBaseline::Accept;
    for item in &mut items {
        let wants = match item.status {
            ItemStatus::Failed => opts.update_baselines,
            ItemStatus::New => accept_new,
            _ => false,
        };
        if !wants {
            continue;
        }
        let key = BaselineKey::new(
            &item.name,
            item.viewport.width,
            item.viewport.height,
            &item.theme,
            &item.locale,
        );
        match ctx.store.accept(&branch, &key) {
            Ok(_) => item.status = ItemStatus::Accepted,
            Err(e) => {
                item.status = ItemStatus::Error;
                item.error = Some(format!("accept failed: {e}"));
            }
        }
    }
    drop(servers_keep);

    let mut summary = Summary {
        total: items.len(),
        ..Summary::default()
    };
    for i in &items {
        match i.status {
            ItemStatus::Passed => summary.passed += 1,
            ItemStatus::Failed => summary.failed += 1,
            ItemStatus::New => summary.new += 1,
            ItemStatus::Accepted => summary.accepted += 1,
            ItemStatus::Error => summary.errors += 1,
        }
    }
    Ok(RunReport {
        version: 1,
        started_at,
        duration_ms: t0.elapsed().as_millis() as u64,
        branch,
        backend: ctx.backend.name().to_string(),
        on_missing_baseline: cfg.run.on_missing_baseline,
        summary,
        items,
    })
}

/// Runs a configuration with the backend it names.
pub async fn run(cfg: &QaConfig, opts: &RunOptions) -> Result<RunReport, RunError> {
    run_with_backend(cfg, opts, make_backend(cfg)).await
}
