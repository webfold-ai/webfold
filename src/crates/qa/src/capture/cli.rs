//! Implementations of the `webfold-qa visual ...` workflow subcommands. They return the
//! process exit code: 0 clean, 1 regressions or a failed verification, and `Err` for usage,
//! configuration or infrastructure problems (the binary maps those to exit code 2).

use super::config::QaConfig;
use super::run::{run, ItemStatus, RunOptions};
use crate::evidence::cert::EvidenceManifest;
use crate::visual::baseline::{BaselineKey, BaselineStore};
use anyhow::{bail, Context, Result};
use std::path::Path;

fn branch_of(cfg: &QaConfig, over: Option<&str>) -> String {
    over.map(str::to_string)
        .or_else(|| cfg.run.branch.clone())
        .unwrap_or_else(super::run::detect_branch)
}

/// `visual run`: capture, compare, write the report bundle.
pub async fn cmd_run(config: &Path, opts: RunOptions) -> Result<i32> {
    let cfg = QaConfig::load(config).with_context(|| format!("loading {}", config.display()))?;
    let report = run(&cfg, &opts).await.context("visual run failed")?;
    let manifest = crate::report::write_all(&report, &cfg.run.output_dir)
        .context("writing the report bundle")?;

    println!(
        "branch {} | backend {} | {} screenshots: {} passed, {} failed, {} new, {} accepted, {} errors",
        report.branch,
        report.backend,
        report.summary.total,
        report.summary.passed,
        report.summary.failed,
        report.summary.new,
        report.summary.accepted,
        report.summary.errors
    );
    for i in &report.items {
        let detail = match (&i.error, &i.diff) {
            (Some(e), _) => e.clone(),
            (None, Some(d)) => format!(
                "{} px differ ({:.4}%), {} region(s)",
                d.diff_pixels,
                d.diff_percentage,
                d.regions.len()
            ),
            _ => String::new(),
        };
        println!(
            "  [{:?}] {} ({} {}x{} {} {}) {}",
            i.status,
            i.name,
            i.viewport.name,
            i.viewport.width,
            i.viewport.height,
            i.theme,
            i.locale,
            detail
        );
        for w in &i.warnings {
            println!("      warning: {w}");
        }
    }
    println!(
        "report:   {}",
        cfg.run
            .output_dir
            .join(crate::report::REPORT_HTML)
            .display()
    );
    println!(
        "junit:    {}",
        cfg.run.output_dir.join(crate::report::JUNIT_XML).display()
    );
    println!(
        "evidence: {} (root blake3 {})",
        cfg.run.output_dir.join("manifest.json").display(),
        manifest.root_blake3
    );

    let pending = report
        .items
        .iter()
        .filter(|i| matches!(i.status, ItemStatus::New | ItemStatus::Failed))
        .count();
    if pending > 0 {
        println!("{pending} candidate(s) pending review: `webfold-qa visual pending`, then `visual accept` / `visual reject`.");
    }
    Ok(i32::from(report.has_regressions()))
}

/// `visual pending`: list candidates awaiting review.
pub fn cmd_pending(config: &Path, branch: Option<&str>) -> Result<i32> {
    let cfg = QaConfig::load(config)?;
    let branch = branch_of(&cfg, branch);
    let store = BaselineStore::open(&cfg.run.baseline_dir);
    let pending = store.list_pending(&branch)?;
    if pending.is_empty() {
        println!("no pending baselines on branch {branch}");
    }
    for p in pending {
        println!(
            "{}  {}  ({})",
            p.key.label(),
            if p.replaces.is_some() {
                "changed"
            } else {
                "new"
            },
            &p.blake3[..12]
        );
    }
    Ok(0)
}

fn select(
    store: &BaselineStore,
    branch: &str,
    name: Option<&str>,
    all: bool,
) -> Result<Vec<BaselineKey>> {
    if !all && name.is_none() {
        bail!("pass --name <page name> or --all");
    }
    let keys: Vec<BaselineKey> = store
        .list_pending(branch)?
        .into_iter()
        .map(|p| p.key)
        .filter(|k| all || name == Some(k.name.as_str()))
        .collect();
    if keys.is_empty() {
        bail!("no matching pending baselines on branch {branch}");
    }
    Ok(keys)
}

/// `visual accept`: promote pending candidates to baselines.
pub fn cmd_accept(
    config: &Path,
    branch: Option<&str>,
    name: Option<&str>,
    all: bool,
) -> Result<i32> {
    let cfg = QaConfig::load(config)?;
    let branch = branch_of(&cfg, branch);
    let store = BaselineStore::open(&cfg.run.baseline_dir);
    let keys = select(&store, &branch, name, all)?;
    for k in &keys {
        let b = store.accept(&branch, k)?;
        println!("accepted {} -> {}", k.label(), &b.blake3[..12]);
    }
    Ok(0)
}

/// `visual reject`: discard pending candidates.
pub fn cmd_reject(
    config: &Path,
    branch: Option<&str>,
    name: Option<&str>,
    all: bool,
) -> Result<i32> {
    let cfg = QaConfig::load(config)?;
    let branch = branch_of(&cfg, branch);
    let store = BaselineStore::open(&cfg.run.baseline_dir);
    let keys = select(&store, &branch, name, all)?;
    for k in &keys {
        store.reject(&branch, k)?;
        println!("rejected {}", k.label());
    }
    Ok(0)
}

/// `visual verify`: re-hash an evidence bundle against its manifest.
pub fn cmd_verify(dir: &Path) -> Result<i32> {
    let manifest = EvidenceManifest::load(dir)
        .with_context(|| format!("reading {}/manifest.json", dir.display()))?;
    let r = manifest.verify(dir)?;
    if r.ok() {
        println!(
            "evidence bundle OK: {} files, root blake3 {}",
            manifest.entries.len(),
            manifest.root_blake3
        );
        return Ok(0);
    }
    for p in &r.mismatched {
        println!("MODIFIED  {p}");
    }
    for p in &r.missing {
        println!("MISSING   {p}");
    }
    for p in &r.unlisted {
        println!("UNLISTED  {p}");
    }
    if r.root_mismatch {
        println!("ROOT HASH does not match the manifest entries");
    }
    Ok(1)
}
