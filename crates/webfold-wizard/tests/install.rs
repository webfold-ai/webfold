//! Install tests against a directory-backed release source. Each defect test is a negative control:
//! the install must be refused, and nothing may be left in the install directory.
//!
//! Unix only: the release fixtures are shell scripts made executable with a POSIX mode bit and
//! archived with `tar`.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use webfold_wizard::install::{self, asset_name, Options, ReleaseSource};
use webfold_wizard::{Error, Result};

struct DirSource {
    tags: Vec<String>,
    dir: PathBuf,
}

impl ReleaseSource for DirSource {
    fn tags(&self) -> Result<Vec<String>> {
        Ok(self.tags.clone())
    }
    fn fetch(&self, tag: &str, patterns: &[String], dest: &Path) -> Result<()> {
        for p in patterns {
            let src = self.dir.join(tag).join(p);
            if src.exists() {
                fs::copy(&src, dest.join(p)).map_err(|e| Error::io("copy fixture asset", &e))?;
            }
        }
        Ok(())
    }
}

fn root(name: &str) -> PathBuf {
    let r = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("install-tests")
        .join(name);
    let _ = fs::remove_dir_all(&r);
    fs::create_dir_all(&r).unwrap();
    r
}

fn script(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// Build a release for `tag` whose `webfold` reports `reported`. Checksums come from `sha256sum`,
/// not from the code under test.
fn release(root: &Path, tag: &str, reported: &str, sums: bool, mcp: bool) -> DirSource {
    let pkg = root.join("pkg").join(format!("webfold-{tag}"));
    fs::create_dir_all(&pkg).unwrap();
    script(&pkg.join("webfold"), &format!("echo 'webfold v{reported}'"));
    if mcp {
        script(&pkg.join("webfold-mcp"), "exit 0");
    }
    let rel = root.join("releases").join(tag);
    fs::create_dir_all(&rel).unwrap();
    let asset = asset_name(tag, "x86_64", "gnu");
    let archive = rel.join(&asset);
    assert!(Command::new("tar")
        .arg("-czf")
        .arg(&archive)
        .arg("-C")
        .arg(root.join("pkg"))
        .arg(format!("webfold-{tag}"))
        .status()
        .unwrap()
        .success());
    if sums {
        let out = Command::new("sha256sum")
            .arg(&asset)
            .current_dir(&rel)
            .output()
            .unwrap();
        fs::write(rel.join("SHA256SUMS"), out.stdout).unwrap();
    }
    DirSource {
        tags: vec!["v0.1.0".into(), tag.into()],
        dir: root.join("releases"),
    }
}

fn opts(bin: &Path, dry_run: bool) -> Options {
    Options {
        version: None,
        bin_dir: bin.to_path_buf(),
        arch: "x86_64".into(),
        libc: "gnu".into(),
        dry_run,
    }
}

fn no_leftovers(bin: &Path) {
    let names: Vec<String> = fs::read_dir(bin)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        !names.iter().any(|n| n.starts_with(".wizard-staging")),
        "staging dir left behind: {names:?}"
    );
}

#[test]
fn installs_the_latest_stable_release_and_keeps_the_previous_binary() {
    let r = root("latest");
    let bin = r.join("bin");
    let src = release(&r, "v0.2.0", "0.2.0", true, true);
    let done = install::install(&src, &opts(&bin, false)).unwrap();
    assert_eq!(done.tag, "v0.2.0");
    assert_eq!(
        install::reported_version(&bin.join("webfold")).unwrap(),
        "0.2.0"
    );
    assert!(bin.join("webfold-mcp").is_file());
    no_leftovers(&bin);
    // a second install keeps the first as *.prev
    install::install(&src, &opts(&bin, false)).unwrap();
    assert!(bin.join("webfold.prev").is_file());
}

#[test]
fn control_tampered_archive_is_refused_and_nothing_is_installed() {
    let r = root("tamper");
    let bin = r.join("bin");
    let src = release(&r, "v0.2.0", "0.2.0", true, true);
    let archive = r
        .join("releases/v0.2.0")
        .join(asset_name("v0.2.0", "x86_64", "gnu"));
    let mut bytes = fs::read(&archive).unwrap();
    bytes.push(0);
    fs::write(&archive, bytes).unwrap();
    let err = install::install(&src, &opts(&bin, false))
        .unwrap_err()
        .to_string();
    assert!(err.contains("refusing to install"), "{err}");
    assert!(!bin.join("webfold").exists());
    no_leftovers(&bin);
}

#[test]
fn control_release_without_sha256sums_is_refused() {
    let r = root("nosums");
    let bin = r.join("bin");
    let src = release(&r, "v0.2.0", "0.2.0", false, true);
    let err = install::install(&src, &opts(&bin, false))
        .unwrap_err()
        .to_string();
    assert!(err.contains("SHA256SUMS"), "{err}");
    assert!(!bin.join("webfold").exists());
}

#[test]
fn control_binary_that_reports_another_version_fails_loudly() {
    let r = root("skew");
    let bin = r.join("bin");
    let src = release(&r, "v0.2.0", "0.1.0", true, true);
    let err = install::install(&src, &opts(&bin, false))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("reports 0.1.0") && err.contains("v0.2.0"),
        "{err}"
    );
}

#[test]
fn control_archive_missing_a_required_binary_is_refused() {
    let r = root("nomcp");
    let bin = r.join("bin");
    let src = release(&r, "v0.2.0", "0.2.0", true, false);
    let err = install::install(&src, &opts(&bin, false))
        .unwrap_err()
        .to_string();
    assert!(err.contains("webfold-mcp"), "{err}");
    assert!(!bin.join("webfold").exists());
}

#[test]
fn dry_run_downloads_and_verifies_but_installs_nothing() {
    let r = root("dry");
    let bin = r.join("bin");
    let src = release(&r, "v0.2.0", "0.2.0", true, true);
    let done = install::install(&src, &opts(&bin, true)).unwrap();
    assert_eq!(done.files.len(), 2);
    assert!(!bin.join("webfold").exists());
    no_leftovers(&bin);
}
