use image::{Rgba, RgbaImage};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::{Command, Output};

fn capture(dir: &Path, id: &str, value: u8) {
    std::fs::create_dir(dir).unwrap();
    let img = RgbaImage::from_pixel(4, 3, Rgba([value, 0, 0, 255]));
    img.save(dir.join("evidence.png")).unwrap();
    let raw = std::fs::read(dir.join("evidence.png")).unwrap();
    let receipt = json!({
        "schema":"cubicle.qa.capture.v1",
        "capture_id":id,"sha256":format!("{:x}", Sha256::digest(&raw)),
        "bytes":raw.len(),"media_type":"image/png","source":"cubicle",
        "surface":"native_region","backend":"x11_frame_source",
        "observed_at":"2026-12-29T00:00:00Z",
        "session_id":null,"page":"https://example.invalid/private-context-sentinel","build":"not-verified",
        "region":{"x":0,"y":0,"width":4,"height":3},"frames":1,"duration_ms":0,
        "user_initiated":true,"upload":false
    });
    std::fs::write(
        dir.join("receipt.json"),
        serde_json::to_vec(&receipt).unwrap(),
    )
    .unwrap();
}

fn run(action: &str, args: &[&Path]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_webfold-qa"));
    cmd.args(["review", action]);
    let flags: &[&str] = match action {
        "verify" => &["--capture"],
        "import" => &["--capture", "--out"],
        "compare" => &["--before", "--after", "--out"],
        _ => unreachable!(),
    };
    for (flag, path) in flags.iter().zip(args) {
        cmd.arg(flag).arg(path);
    }
    cmd.output().unwrap()
}

fn success(output: Output) -> Value {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!String::from_utf8_lossy(&output.stdout).contains("private-context-sentinel"));
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn native_review_cli_verifies_imports_compares_and_refuses_tampering() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a");
    let b = tmp.path().join("b");
    capture(&a, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", 0);
    capture(&b, "bbbbbbbb-bbbb-4bbb-9bbb-bbbbbbbbbbbb", 255);
    let v = success(run("verify", &[&a]));
    assert_eq!(v["context_status"], "user_supplied_unverified");
    let imported = tmp.path().join("imported");
    let i = success(run("import", &[&a, &imported]));
    assert_eq!(
        i["manifest_root_blake3"],
        success(run("verify", &[&imported]))["manifest_root_blake3"]
    );
    let dest = tmp.path().join("diff");
    let c = success(run("compare", &[&imported, &b, &dest]));
    assert_eq!(c["comparison"]["diff_pixels"], 12);
    assert_eq!(c["baseline_promoted"], false);
    assert!(dest.join("diff.png").exists());
    assert!(dest.join("manifest.json").exists());
    std::fs::write(b.join("evidence.png"), b"tampered").unwrap();
    assert_eq!(run("verify", &[&b]).status.code(), Some(2));
    assert!(!tmp.path().join("rejected").exists());
    assert_eq!(
        run("compare", &[&a, &b, &tmp.path().join("rejected")])
            .status
            .code(),
        Some(2)
    );
    assert!(!tmp.path().join("rejected").exists());
}
