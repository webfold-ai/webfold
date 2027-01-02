//! Exercise Cargo's package boundary, not the surrounding repository checkout.
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn extraction_algebra_compiles_from_the_cargo_package_payload() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let package = Command::new(env!("CARGO"))
        .args([
            "package",
            "--list",
            "--allow-dirty",
            "--locked",
            "--offline",
            "--manifest-path",
        ])
        .arg(manifest.join("Cargo.toml"))
        .output()
        .expect("run Cargo's package listing");
    assert!(
        package.status.success(),
        "cargo package --list failed: {}",
        String::from_utf8_lossy(&package.stderr)
    );
    let listing = String::from_utf8(package.stdout).expect("UTF-8 package paths");
    let members: HashSet<_> = listing.lines().collect();
    assert!(
        members.contains("tests/fixtures/wasm_cf_cases.json"),
        "package omits the fixture required to compile its unit tests"
    );
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "webfold-core-package-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos()
    )));
    fs::create_dir(&scratch.0).expect("create isolated package fixture");

    // This is the complete transitive include closure of the extraction entry.
    // Copy only files Cargo will ship; no repository-root proof directory exists.
    for relative in [
        "proof/extract_algebra.rs",
        "proof/extract_algebra_parts/core.rs",
        "proof/extract_algebra_parts/cdp.rs",
        "proof/extract_algebra_parts/grid.rs",
        "proof/extract_algebra_parts/font.rs",
        "proof/extract_algebra_parts/float.rs",
    ] {
        assert!(members.contains(relative), "package omits {relative}");
        let target = scratch.0.join(relative);
        fs::create_dir_all(target.parent().expect("fixture parent"))
            .expect("create package directories");
        fs::copy(manifest.join(relative), target).expect("copy packaged kernel source");
    }

    // Match the proof extraction's library compilation: use the actual kernel,
    // including its five fragments, without replacing or disabling any function.
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let compilation = Command::new(rustc)
        .args([
            "--crate-type=lib",
            "--crate-name=webfold_core_packaged_algebra",
            "--edition=2021",
            "--emit=metadata",
            "--out-dir",
        ])
        .arg(&scratch.0)
        .arg(scratch.0.join("proof/extract_algebra.rs"))
        .output()
        .expect("compile the packaged extraction kernel");
    assert!(
        compilation.status.success(),
        "packaged extraction kernel failed: {}",
        String::from_utf8_lossy(&compilation.stderr)
    );
}
