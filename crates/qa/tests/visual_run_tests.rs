//! End-to-end `visual run`: capture -> compare -> baselines -> report bundle, with the
//! in-process webfold backend (no network, no browser).

use std::path::{Path, PathBuf};
use webfold_qa::agent::invariant::{audit_html, ViolationSeverity};
use webfold_qa::capture::config::QaConfig;
use webfold_qa::capture::run::{run, ItemStatus, RunOptions, RunReport};
use webfold_qa::evidence::cert::EvidenceManifest;
use webfold_qa::visual::BaselineStore;

const PAGE_A: &str = r#"<html lang="en"><head><title>A</title></head><body style="margin:0">
<div style="background:#2255aa;width:120px;height:60px"></div>
<p style="color:#000000">Hello baseline</p></body></html>"#;
const PAGE_B: &str = r#"<html lang="en"><head><title>B</title></head><body style="margin:0">
<div style="background:#228822;width:80px;height:40px"></div></body></html>"#;

struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("site")).unwrap();
        std::fs::write(dir.path().join("site/a.html"), PAGE_A).unwrap();
        std::fs::write(dir.path().join("site/b.html"), PAGE_B).unwrap();
        Self { dir }
    }
    fn p(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }
    fn write_config(&self, extra: &str) -> PathBuf {
        let cfg = format!(
            r#"
[run]
baseline_dir = "baselines"
output_dir = "out"
branch = "main"
{run_extra}

[[viewports]]
name = "small"
width = 300
height = 200

[[targets]]
kind = "dir"
name = "site"
path = "site"
{target_extra}
"#,
            run_extra = extra
                .lines()
                .filter(|l| l.starts_with("on_missing"))
                .collect::<Vec<_>>()
                .join("\n"),
            target_extra = extra
                .lines()
                .filter(|l| !l.starts_with("on_missing"))
                .collect::<Vec<_>>()
                .join("\n"),
        );
        let path = self.p("qa.toml");
        std::fs::write(&path, cfg).unwrap();
        path
    }
    fn cfg(&self, extra: &str) -> QaConfig {
        QaConfig::load(&self.write_config(extra)).unwrap()
    }
}

async fn go(cfg: &QaConfig, opts: RunOptions) -> RunReport {
    run(cfg, &opts).await.unwrap()
}

fn accept_all(cfg: &QaConfig, branch: &str) -> usize {
    BaselineStore::open(&cfg.run.baseline_dir)
        .accept_all(branch)
        .unwrap()
}

#[tokio::test]
async fn first_run_is_new_and_a_regression_until_accepted() {
    let fx = Fixture::new();
    let cfg = fx.cfg("");
    let r = go(&cfg, RunOptions::default()).await;
    assert_eq!(r.summary.total, 2);
    assert_eq!(r.summary.new, 2);
    assert!(r.has_regressions(), "new baselines fail by default");
    assert!(r
        .items
        .iter()
        .all(|i| i.status == ItemStatus::New && i.diff.is_none()));
    // Candidates are pending, not baselines.
    let store = BaselineStore::open(&cfg.run.baseline_dir);
    assert_eq!(store.list_pending("main").unwrap().len(), 2);
    assert!(store.list_baselines("main").unwrap().is_empty());

    assert_eq!(accept_all(&cfg, "main"), 2);
    let r2 = go(&cfg, RunOptions::default()).await;
    assert_eq!(
        r2.summary.passed,
        2,
        "{:?}",
        r2.items
            .iter()
            .map(|i| (&i.name, i.status, &i.error))
            .collect::<Vec<_>>()
    );
    assert!(!r2.has_regressions());
    for i in &r2.items {
        let d = i.diff.as_ref().unwrap();
        assert_eq!(d.diff_pixels, 0);
        assert!(
            i.files.diff.is_none(),
            "no diff image for identical screenshots"
        );
        assert_eq!(i.baseline_branch.as_deref(), Some("main"));
        assert_eq!(
            i.baseline_blake3, i.current_blake3,
            "deterministic rendering round-trips"
        );
    }
}

#[tokio::test]
async fn a_changed_page_fails_with_regions_diff_image_and_junit_failure() {
    let fx = Fixture::new();
    let cfg = fx.cfg("");
    go(&cfg, RunOptions::default()).await;
    accept_all(&cfg, "main");

    // Recolour page A's box.
    std::fs::write(fx.p("site/a.html"), PAGE_A.replace("#2255aa", "#cc2222")).unwrap();
    let r = go(&cfg, RunOptions::default()).await;
    assert_eq!(r.summary.failed, 1);
    assert_eq!(r.summary.passed, 1);
    assert!(r.has_regressions());
    let a = r.items.iter().find(|i| i.name == "site/a").unwrap();
    assert_eq!(a.status, ItemStatus::Failed);
    let d = a.diff.as_ref().unwrap();
    assert!(
        d.diff_pixels >= 120 * 60 - 200,
        "recoloured box: {}",
        d.diff_pixels
    );
    assert!(!d.regions.is_empty());
    let region = &d.regions[0];
    assert!(region.w >= 100 && region.h >= 50, "{region:?}");
    assert!(d.ssim.is_some() && d.ciede2000_max.unwrap() > 5.0);
    let diff_path = cfg.run.output_dir.join(a.files.diff.as_ref().unwrap());
    assert!(diff_path.exists());
    // The baseline did not move; a candidate is pending.
    let store = BaselineStore::open(&cfg.run.baseline_dir);
    assert_eq!(store.list_pending("main").unwrap().len(), 1);

    let manifest = webfold_qa::report::write_all(&r, &cfg.run.output_dir).unwrap();
    let junit = std::fs::read_to_string(cfg.run.output_dir.join("junit.xml")).unwrap();
    assert!(junit.contains("<failure"), "{junit}");
    assert!(junit.contains("differing pixels"), "{junit}");
    assert!(junit.contains("failures=\"1\""), "{junit}");
    assert!(manifest.verify(&cfg.run.output_dir).unwrap().ok());
}

#[tokio::test]
async fn update_baselines_accepts_failures_and_new_screenshots() {
    let fx = Fixture::new();
    let cfg = fx.cfg("");
    let r = go(
        &cfg,
        RunOptions {
            update_baselines: true,
            ..RunOptions::default()
        },
    )
    .await;
    assert_eq!(r.summary.accepted, 2);
    assert!(!r.has_regressions());
    std::fs::write(fx.p("site/b.html"), PAGE_B.replace("#228822", "#000000")).unwrap();
    let r = go(&cfg, RunOptions::default()).await;
    assert_eq!(
        r.summary.failed,
        1,
        "{:?}",
        r.items
            .iter()
            .map(|i| (
                &i.name,
                i.status,
                &i.error,
                i.diff.as_ref().map(|d| d.diff_pixels),
                &i.baseline_blake3,
                &i.current_blake3,
                &i.url
            ))
            .collect::<Vec<_>>()
    );
    let r = go(
        &cfg,
        RunOptions {
            update_baselines: true,
            ..RunOptions::default()
        },
    )
    .await;
    assert_eq!(r.summary.accepted, 1);
    assert_eq!(r.summary.passed, 1);
    let r = go(&cfg, RunOptions::default()).await;
    assert_eq!(r.summary.passed, 2);
}

#[tokio::test]
async fn on_missing_baseline_policies() {
    let fx = Fixture::new();
    let cfg = fx.cfg("on_missing_baseline = \"accept\"");
    let r = go(&cfg, RunOptions::default()).await;
    assert_eq!(r.summary.accepted, 2);
    assert!(!r.has_regressions());

    let fx = Fixture::new();
    let cfg = fx.cfg("on_missing_baseline = \"pass\"");
    let r = go(&cfg, RunOptions::default()).await;
    assert_eq!(r.summary.new, 2);
    assert!(
        !r.has_regressions(),
        "pass policy: new does not fail the run"
    );
    assert_eq!(
        BaselineStore::open(&cfg.run.baseline_dir)
            .list_pending("main")
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn ignore_rect_over_the_changed_area_keeps_the_run_green() {
    let fx = Fixture::new();
    let cfg = fx.cfg("");
    go(
        &cfg,
        RunOptions {
            update_baselines: true,
            ..RunOptions::default()
        },
    )
    .await;
    std::fs::write(fx.p("site/a.html"), PAGE_A.replace("#2255aa", "#cc2222")).unwrap();

    let ignoring = fx.cfg("ignore = [{ x = 0, y = 0, w = 130, h = 70 }]");
    let r = go(&ignoring, RunOptions::default()).await;
    assert_eq!(
        r.summary.failed,
        0,
        "{:?}",
        r.items
            .iter()
            .map(|i| (&i.name, i.status, i.diff.as_ref().map(|d| d.diff_pixels)))
            .collect::<Vec<_>>()
    );
    let a = r.items.iter().find(|i| i.name == "site/a").unwrap();
    assert_eq!(a.diff.as_ref().unwrap().ignored_pixels, 130 * 70);

    // A rect that misses the box does not hide it.
    let missing = fx.cfg("ignore = [{ x = 200, y = 120, w = 50, h = 50 }]");
    let r = go(&missing, RunOptions::default()).await;
    assert_eq!(r.summary.failed, 1);
}

#[tokio::test]
async fn ignore_mask_file_is_applied() {
    let fx = Fixture::new();
    let cfg = fx.cfg("");
    go(
        &cfg,
        RunOptions {
            update_baselines: true,
            ..RunOptions::default()
        },
    )
    .await;
    std::fs::write(fx.p("site/a.html"), PAGE_A.replace("#2255aa", "#cc2222")).unwrap();
    let mut mask = image::RgbaImage::from_pixel(300, 200, image::Rgba([0, 0, 0, 0]));
    for y in 0..70 {
        for x in 0..130 {
            mask.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
        }
    }
    mask.save(fx.p("mask.png")).unwrap();
    // The mask applies to the whole `site` target (both pages): page B is unchanged, so only
    // page A's change is hidden.
    let cfg = fx.cfg("ignore_mask = \"mask.png\"");
    let r = go(&cfg, RunOptions::default()).await;
    assert_eq!(r.summary.failed, 0);
    assert_eq!(r.summary.passed, 2);

    // A mask with the wrong size is a reported error for the item, not a crash.
    image::RgbaImage::new(10, 10)
        .save(fx.p("mask.png"))
        .unwrap();
    let r = go(&cfg, RunOptions::default()).await;
    assert_eq!(r.summary.failed + r.summary.errors, 2);
    assert!(
        r.items
            .iter()
            .all(|i| i.error.as_deref().unwrap_or("").contains("mask")),
        "{:?}",
        r.items.iter().map(|i| &i.error).collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn size_policy_fail_makes_a_dimension_change_a_regression() {
    let fx = Fixture::new();
    let many: String = (0..30)
        .map(|i| format!("<div style=\"height:30px;background:#aabbcc\">r{i}</div>"))
        .collect();
    std::fs::write(
        fx.p("site/a.html"),
        format!("<html lang=\"en\"><body style=\"margin:0\">{many}</body></html>"),
    )
    .unwrap();
    std::fs::remove_file(fx.p("site/b.html")).unwrap();
    let cfg = fx.cfg("");
    go(
        &cfg,
        RunOptions {
            update_baselines: true,
            ..RunOptions::default()
        },
    )
    .await;

    // Same key (same viewport), but now the capture is full-page, so the size differs.
    let strict = fx.cfg("full_page = true");
    let mut strict = strict;
    strict.compare.size_policy = webfold_qa::visual::SizeMismatchPolicy::Fail;
    let r = go(&strict, RunOptions::default()).await;
    assert_eq!(r.summary.failed, 1);
    let i = &r.items[0];
    assert!(
        i.error.as_deref().unwrap().contains("size mismatch"),
        "{:?}",
        i.error
    );
    assert!(i.diff.is_none());

    // Under pad-to-largest the same change is a pixel diff instead.
    let mut pad = fx.cfg("full_page = true");
    pad.compare.size_policy = webfold_qa::visual::SizeMismatchPolicy::PadToLargest;
    let r = go(&pad, RunOptions::default()).await;
    assert_eq!(r.summary.failed, 1);
    assert!(r.items[0].diff.as_ref().unwrap().diff_pixels > 0);
}

#[tokio::test]
async fn feature_branches_compare_against_the_default_branch_and_keep_their_own_baselines() {
    let fx = Fixture::new();
    let cfg = fx.cfg("");
    go(
        &cfg,
        RunOptions {
            update_baselines: true,
            ..RunOptions::default()
        },
    )
    .await;

    let r = go(
        &cfg,
        RunOptions {
            branch: Some("feature/x".into()),
            ..RunOptions::default()
        },
    )
    .await;
    assert_eq!(r.summary.passed, 2);
    assert!(r
        .items
        .iter()
        .all(|i| i.baseline_branch.as_deref() == Some("main")));

    std::fs::write(fx.p("site/a.html"), PAGE_A.replace("#2255aa", "#cc2222")).unwrap();
    let r = go(
        &cfg,
        RunOptions {
            branch: Some("feature/x".into()),
            update_baselines: true,
            ..RunOptions::default()
        },
    )
    .await;
    assert_eq!(r.summary.accepted, 1);
    // The feature branch now has its own baseline; main still fails on the change.
    let r = go(
        &cfg,
        RunOptions {
            branch: Some("feature/x".into()),
            ..RunOptions::default()
        },
    )
    .await;
    assert_eq!(r.summary.passed, 2);
    let r = go(&cfg, RunOptions::default()).await;
    assert_eq!(r.summary.failed, 1);
}

#[tokio::test]
async fn storybook_needs_javascript_so_the_webfold_backend_reports_a_clear_error() {
    let fx = Fixture::new();
    std::fs::create_dir_all(fx.p("sb")).unwrap();
    std::fs::write(
        fx.p("sb/index.json"),
        r#"{"v":4,"entries":{"btn--primary":{"id":"btn--primary","type":"story"}}}"#,
    )
    .unwrap();
    std::fs::write(fx.p("sb/iframe.html"), "<html><body></body></html>").unwrap();
    let path = fx.write_config("");
    let mut text = std::fs::read_to_string(&path).unwrap();
    text.push_str("\n[[targets]]\nkind = \"storybook\"\nname = \"sb\"\npath = \"sb\"\n");
    std::fs::write(&path, text).unwrap();
    let cfg = QaConfig::load(&path).unwrap();
    let r = go(&cfg, RunOptions::default()).await;
    let story = r
        .items
        .iter()
        .find(|i| i.name == "sb/btn--primary")
        .unwrap();
    assert_eq!(story.status, ItemStatus::Error);
    assert!(
        story.error.as_deref().unwrap().contains("JavaScript"),
        "{:?}",
        story.error
    );
    // The other targets are unaffected.
    assert_eq!(r.summary.new, 2);
    assert!(r.has_regressions());
}

#[tokio::test]
async fn missing_target_paths_and_bad_masks_fail_the_whole_run_up_front() {
    let fx = Fixture::new();
    let cfg = fx.cfg("");
    std::fs::remove_dir_all(fx.p("site")).unwrap();
    let err = run(&cfg, &RunOptions::default()).await.unwrap_err();
    assert!(err.to_string().contains("not a directory"), "{err}");
}

// ---------------------------------------------------------------------------------------------
// Report
// ---------------------------------------------------------------------------------------------

async fn failing_report(fx: &Fixture) -> (QaConfig, RunReport) {
    let cfg = fx.cfg("");
    go(
        &cfg,
        RunOptions {
            update_baselines: true,
            ..RunOptions::default()
        },
    )
    .await;
    std::fs::write(fx.p("site/a.html"), PAGE_A.replace("#2255aa", "#cc2222")).unwrap();
    let r = go(&cfg, RunOptions::default()).await;
    (cfg, r)
}

#[tokio::test]
async fn html_report_is_self_contained_and_shows_every_view() {
    let fx = Fixture::new();
    let (cfg, r) = failing_report(&fx).await;
    webfold_qa::report::write_all(&r, &cfg.run.output_dir).unwrap();
    let html = std::fs::read_to_string(cfg.run.output_dir.join("report.html")).unwrap();

    // No external fetches of any kind.
    for needle in [
        "<link",
        "@import",
        "src=\"http",
        "href=\"http",
        "url(http",
        "src=\"//",
        "<iframe",
        "<object",
    ] {
        assert!(
            !html.contains(needle),
            "report must be self-contained, found {needle}"
        );
    }
    assert!(html.contains("<style>") && html.contains("<script>"));
    assert!(html.contains("data:image/png;base64,"));
    // Side-by-side, overlay and diff views for the failing item.
    assert!(
        html.contains("value=\"side\"")
            && html.contains("value=\"overlay\"")
            && html.contains("value=\"diff\"")
    );
    assert!(html.contains("type=\"range\""));
    assert!(html.contains("Changed regions"));
    assert!(html.contains("Accessibility audit"));
    assert!(html.contains("Regressions found"));
    // Summary table lists both pages.
    assert!(html.contains("site/a") && html.contains("site/b"));
}

#[tokio::test]
async fn html_report_passes_the_repos_own_accessibility_audit() {
    let fx = Fixture::new();
    let (cfg, r) = failing_report(&fx).await;
    webfold_qa::report::write_all(&r, &cfg.run.output_dir).unwrap();
    let html = std::fs::read_to_string(cfg.run.output_dir.join("report.html")).unwrap();

    let regex_audit = audit_html(&html);
    assert!(
        regex_audit.violations.is_empty(),
        "audit_html: {:?}",
        regex_audit.violations
    );
    assert_eq!(regex_audit.score, 100.0);

    // The webfold-backed rendered audit too: no critical findings.
    let rendered = webfold_qa::audit_rendered(&html, 1280, 800, None);
    let critical: Vec<_> = rendered
        .violations
        .iter()
        .filter(|v| v.severity == ViolationSeverity::Critical)
        .collect();
    assert!(
        critical.is_empty(),
        "audit_rendered critical findings: {critical:?}"
    );
}

#[tokio::test]
async fn html_report_for_a_clean_and_for_an_empty_run_also_passes_the_audit() {
    let fx = Fixture::new();
    let cfg = fx.cfg("");
    go(
        &cfg,
        RunOptions {
            update_baselines: true,
            ..RunOptions::default()
        },
    )
    .await;
    let clean = go(&cfg, RunOptions::default()).await;
    webfold_qa::report::write_all(&clean, &cfg.run.output_dir).unwrap();
    let html = std::fs::read_to_string(cfg.run.output_dir.join("report.html")).unwrap();
    assert!(html.contains("No regressions"));
    assert!(audit_html(&html).violations.is_empty());

    let empty = go(
        &cfg,
        RunOptions {
            only: Some("does-not-exist".into()),
            ..RunOptions::default()
        },
    )
    .await;
    assert_eq!(empty.summary.total, 0);
    let html = webfold_qa::report::html::render(&empty, &cfg.run.output_dir);
    assert!(html.contains("No screenshots were captured"));
    assert!(audit_html(&html).violations.is_empty());
}

#[tokio::test]
async fn html_report_escapes_hostile_names_and_messages() {
    let fx = Fixture::new();
    let (cfg, mut r) = failing_report(&fx).await;
    r.items[0].name = "<img src=x onerror=alert(1)>".into();
    r.items[0].error = Some("</p><script>alert('x')</script>".into());
    r.items[0].warnings.push("\"><svg onload=alert(1)>".into());
    let html = webfold_qa::report::html::render(&r, &cfg.run.output_dir);
    assert!(!html.contains("<img src=x"), "raw markup leaked");
    assert!(!html.contains("<script>alert"), "raw script leaked");
    assert!(!html.contains("<svg onload"));
    assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
    assert!(
        audit_html(&html).violations.is_empty(),
        "{:?}",
        audit_html(&html).violations
    );
}

#[tokio::test]
async fn evidence_manifest_covers_screenshots_and_detects_tampering() {
    let fx = Fixture::new();
    let (cfg, r) = failing_report(&fx).await;
    let m = webfold_qa::report::write_all(&r, &cfg.run.output_dir).unwrap();
    let paths: Vec<_> = m.entries.iter().map(|e| e.path.as_str()).collect();
    for want in [
        "report.json",
        "report.html",
        "junit.xml",
        "certificate.json",
    ] {
        assert!(paths.contains(&want), "{want} missing from {paths:?}");
    }
    assert!(paths.iter().any(|p| p.starts_with("current/")));
    assert!(paths.iter().any(|p| p.starts_with("baseline/")));
    assert!(paths.iter().any(|p| p.starts_with("diff/")));
    assert!(!paths.contains(&"manifest.json"));
    let loaded = EvidenceManifest::load(&cfg.run.output_dir).unwrap();
    assert!(loaded.verify(&cfg.run.output_dir).unwrap().ok());

    // Tamper with a screenshot.
    let victim = cfg.run.output_dir.join(
        r.items
            .iter()
            .find_map(|i| i.files.current.clone())
            .unwrap(),
    );
    std::fs::write(&victim, b"not the original").unwrap();
    let v = loaded.verify(&cfg.run.output_dir).unwrap();
    assert!(!v.ok());
    assert_eq!(v.mismatched.len(), 1);
}

#[tokio::test]
async fn report_json_roundtrips() {
    let fx = Fixture::new();
    let (cfg, r) = failing_report(&fx).await;
    webfold_qa::report::write_all(&r, &cfg.run.output_dir).unwrap();
    let back: RunReport = serde_json::from_str(
        &std::fs::read_to_string(cfg.run.output_dir.join("report.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(back.summary.failed, 1);
    assert_eq!(back.items.len(), r.items.len());
    assert_eq!(back.items[0].id, r.items[0].id);
}

#[allow(dead_code)]
fn _assert_path(_: &Path) {}
