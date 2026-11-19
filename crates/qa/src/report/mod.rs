//! Run outputs: JSON report, JUnit XML, self-contained HTML report and a hashed evidence
//! bundle.

pub mod html;

use crate::capture::run::{ItemStatus, RunReport};
use crate::evidence::cert::{EvidenceManifest, ReleaseCertificate, TestCase, TestSuite};
use crate::fsutil::write_atomic;
use anyhow::Result;
use std::path::Path;

/// File names written into the output directory.
pub const REPORT_JSON: &str = "report.json";
pub const REPORT_HTML: &str = "report.html";
pub const JUNIT_XML: &str = "junit.xml";
pub const CERTIFICATE_JSON: &str = "certificate.json";

/// One JUnit test case per item; `Failed`, `Error` and (when the run treats it as a failure)
/// `New` items are failures.
pub fn to_certificate(report: &RunReport, git_commit: &str) -> ReleaseCertificate {
    let new_fails = report.on_missing_baseline == crate::capture::config::OnMissingBaseline::Fail;
    let test_cases: Vec<TestCase> = report
        .items
        .iter()
        .map(|i| {
            let failed = matches!(i.status, ItemStatus::Failed | ItemStatus::Error)
                || (i.status == ItemStatus::New && new_fails);
            let message = if !failed {
                None
            } else {
                Some(match (&i.status, &i.error, &i.diff) {
                    (_, Some(e), _) => e.clone(),
                    (ItemStatus::New, _, _) => "no baseline exists for this screenshot".to_string(),
                    (_, _, Some(d)) => format!(
                        "{} differing pixels ({:.4}%) in {} region(s)",
                        d.diff_pixels,
                        d.diff_percentage,
                        d.regions.len()
                    ),
                    _ => "visual regression".to_string(),
                })
            };
            TestCase {
                name: format!(
                    "{} [{}x{} {} {}]",
                    i.name, i.viewport.width, i.viewport.height, i.theme, i.locale
                ),
                classname: format!("visual.{}", i.viewport.name),
                duration_seconds: i.capture_ms as f64 / 1000.0,
                passed: !failed,
                failure_message: message,
            }
        })
        .collect();
    let suite = TestSuite {
        name: "webfold_qa_visual".into(),
        tests: test_cases.len(),
        failures: test_cases.iter().filter(|t| !t.passed).count(),
        duration_seconds: report.duration_ms as f64 / 1000.0,
        test_cases,
    };
    ReleaseCertificate::build(git_commit, vec![suite])
}

fn git_commit() -> String {
    std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

/// Writes `report.json`, `junit.xml`, `certificate.json`, `report.html` and finally
/// `manifest.json` (BLAKE3 hashes of every file in `out_dir`, screenshots included) into
/// `out_dir`. Returns the manifest.
pub fn write_all(report: &RunReport, out_dir: &Path) -> Result<EvidenceManifest> {
    std::fs::create_dir_all(out_dir)?;
    write_atomic(
        &out_dir.join(REPORT_JSON),
        serde_json::to_string_pretty(report)?.as_bytes(),
    )?;
    let cert = to_certificate(report, &git_commit());
    cert.save_junit(&out_dir.join(JUNIT_XML))?;
    cert.save_cert(&out_dir.join(CERTIFICATE_JSON))?;
    write_atomic(
        &out_dir.join(REPORT_HTML),
        html::render(report, out_dir).as_bytes(),
    )?;
    EvidenceManifest::write(out_dir)
}
