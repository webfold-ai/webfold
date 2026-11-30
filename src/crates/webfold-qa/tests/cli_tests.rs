//! The `webfold-qa` binary: exit codes and the visual workflow subcommands.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_webfold-qa"))
}

fn run(dir: &Path, args: &[&str]) -> Output {
    bin().current_dir(dir).args(args).output().unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn site() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("site")).unwrap();
    std::fs::write(
        dir.path().join("site/index.html"),
        r#"<html lang="en"><head><title>T</title></head><body style="margin:0"><div style="background:#2255aa;width:100px;height:50px"></div></body></html>"#,
    )
    .unwrap();
    let cfg = dir.path().join("qa.toml");
    std::fs::write(
        &cfg,
        r#"
[run]
branch = "main"

[[viewports]]
name = "small"
width = 240
height = 160

[[targets]]
kind = "file"
name = "home"
path = "site/index.html"
"#,
    )
    .unwrap();
    (dir, cfg)
}

#[test]
fn visual_run_exit_codes_follow_the_review_workflow() {
    let (dir, _cfg) = site();
    let d = dir.path();

    // New screenshot, no baseline: regression exit code 1, candidate pending.
    let o = run(d, &["visual", "run"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("1 new"), "{}", text(&o));
    assert!(d.join("qa/output/report.html").exists());
    assert!(d.join("qa/output/junit.xml").exists());

    let o = run(d, &["visual", "pending"]);
    assert_eq!(o.status.code(), Some(0));
    assert!(text(&o).contains("home"), "{}", text(&o));

    // accept requires a selector.
    let o = run(d, &["visual", "accept"]);
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    let o = run(d, &["visual", "accept", "--name", "home"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));

    // Clean run: exit 0.
    let o = run(d, &["visual", "run"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("1 passed"));

    // Change the page: exit 1; reject keeps the old baseline; update accepts.
    std::fs::write(
        d.join("site/index.html"),
        std::fs::read_to_string(d.join("site/index.html"))
            .unwrap()
            .replace("#2255aa", "#bb2222"),
    )
    .unwrap();
    let o = run(d, &["visual", "run"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(text(&o).contains("Failed"), "{}", text(&o));
    let o = run(d, &["visual", "reject", "--all"]);
    assert_eq!(o.status.code(), Some(0));
    let o = run(d, &["visual", "reject", "--all"]);
    assert_eq!(
        o.status.code(),
        Some(2),
        "nothing left to reject: {}",
        text(&o)
    );
    let o = run(d, &["visual", "run", "--update-baselines"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let o = run(d, &["visual", "run"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
}

#[test]
fn bad_config_and_missing_files_exit_with_code_2() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let o = run(d, &["visual", "run", "--config", "nope.toml"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("nope.toml"), "{}", text(&o));

    std::fs::write(d.join("bad.toml"), "[compare]\nthreshhold = 1\n").unwrap();
    let o = run(d, &["visual", "run", "--config", "bad.toml"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("threshhold"), "{}", text(&o));
}

#[test]
fn visual_verify_detects_a_tampered_bundle() {
    let (dir, _cfg) = site();
    let d = dir.path();
    run(d, &["visual", "run", "--update-baselines"]);
    let o = run(d, &["visual", "verify", "--dir", "qa/output"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("evidence bundle OK"));

    std::fs::write(d.join("qa/output/report.json"), "{}").unwrap();
    let o = run(d, &["visual", "verify", "--dir", "qa/output"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("MODIFIED  report.json"), "{}", text(&o));
}

fn png(
    dir: &Path,
    name: &str,
    w: u32,
    h: u32,
    color: [u8; 4],
    block: Option<(u32, u32, u32, u32)>,
) -> PathBuf {
    let mut img = image::RgbaImage::from_pixel(w, h, image::Rgba(color));
    if let Some((x0, y0, bw, bh)) = block {
        for y in y0..y0 + bh {
            for x in x0..x0 + bw {
                img.put_pixel(x, y, image::Rgba([0, 0, 0, 255]));
            }
        }
    }
    let p = dir.join(name);
    img.save(&p).unwrap();
    p
}

#[test]
fn legacy_two_image_visual_diff_still_works_and_gains_new_options() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let base = png(d, "a.png", 40, 40, [255, 255, 255, 255], None);
    let same = png(d, "b.png", 40, 40, [255, 255, 255, 255], None);
    let changed = png(
        d,
        "c.png",
        40,
        40,
        [255, 255, 255, 255],
        Some((5, 5, 10, 10)),
    );
    let other_size = png(d, "d.png", 50, 40, [255, 255, 255, 255], None);
    let s = |p: &Path| p.to_str().unwrap().to_string();

    let o = bin()
        .args(["visual", "-b", &s(&base), "-c", &s(&same)])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));

    let o = bin()
        .args([
            "visual",
            "-b",
            &s(&base),
            "-c",
            &s(&changed),
            "--json",
            "--ssim",
            "--ciede2000",
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["diff_pixels"], 100);
    assert_eq!(v["regions"].as_array().unwrap().len(), 1);
    assert!(v["ssim"].as_f64().unwrap() < 1.0);
    assert!(v["ciede2000_max"].as_f64().unwrap() > 50.0);

    // Ignoring the changed rectangle makes it pass.
    let o = bin()
        .args([
            "visual",
            "-b",
            &s(&base),
            "-c",
            &s(&changed),
            "--ignore",
            "0,0,20,20",
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));

    // Size policies.
    let o = bin()
        .args([
            "visual",
            "-b",
            &s(&base),
            "-c",
            &s(&other_size),
            "--size-policy",
            "fail",
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2), "{}", text(&o));
    assert!(text(&o).contains("size mismatch"));
    let o = bin()
        .args([
            "visual",
            "-b",
            &s(&base),
            "-c",
            &s(&other_size),
            "--size-policy",
            "crop",
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));

    // Bad input.
    let o = bin()
        .args([
            "visual",
            "-b",
            &s(&base),
            "-c",
            &s(&changed),
            "--ignore",
            "1,2,3",
        ])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(2));
    let o = bin().args(["visual", "-b", &s(&base)]).output().unwrap();
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o).contains("--current"), "{}", text(&o));
}
