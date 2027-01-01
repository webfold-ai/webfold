use std::{fs, process::Command};
use webfold_a11y::{audit_catalogue, id};

#[test]
fn audit_and_monitor_preserve_missing_engine_on_both_devices() {
    let root = std::env::temp_dir().join(id().unwrap());
    for command in ["audit", "monitor"] {
        let out = Command::new(env!("CARGO_BIN_EXE_webfold-a11y"))
            .args([command, "--host", "webfold.ai", "--state-dir"])
            .arg(&root)
            .arg("--binary")
            .arg(root.join("absent"))
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let devices = v["audit"]["devices"].as_array().unwrap();
        assert_eq!(devices.len(), 2);
        for device in devices {
            assert_eq!(device["reason"], "runner_missing");
            assert_eq!(
                device["coverage"]["categories"],
                audit_catalogue::categories()
            );
            for group in device["coverage"]["groups"].as_array().unwrap() {
                assert!(group["rendered_bps"].is_null());
            }
        }
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn every_lighthouse_category_has_a_reporting_family() {
    let config = include_str!("../../../crates/webfold-seo/src/lighthouse/config.rs");
    let block = config
        .split_once("const CATEGORIES:")
        .unwrap()
        .1
        .split_once("];")
        .unwrap()
        .0;
    let mut names: Vec<_> = block
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix("id: \"")?
                .split_once('"')
                .map(|(name, _)| name)
        })
        .collect();
    let categories = audit_catalogue::categories();
    let mut inventory: Vec<_> = categories.split(',').collect();
    names.sort_unstable();
    inventory.sort_unstable();
    assert_eq!(
        names, inventory,
        "update the audit inventory for the new native categories"
    );
}
