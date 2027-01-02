//! Independent three-attempt gate for one pinned Webfold run. Never pool retries.
use super::*;
use std::collections::BTreeMap;

const REGRESSIONS: [(&str, &str); 3] = [
    ("WF-001", "sc_app_cart_persists_reload__rod"),
    ("WF-002", "sc_app_locked_without_login__rod"),
    ("WF-003", "r3_fv_computedstylemap"),
];

pub fn lexbench(manifest: &str, results: &str) -> Result<Vec<Value>, String> {
    let m: Value = serde_json::from_str(manifest).map_err(|e| e.to_string())?;
    if m["selected_engines"] != json!(["webfold"])
        || m["k_runs"] != 3
        || m["run_id"].as_str().is_none()
    {
        return Err("expected one Webfold run with k=3".into());
    }
    let mut cases = BTreeMap::new();
    for task in m["resolved_tasks"].as_array().ok_or("missing tasks")? {
        let key = (
            task["subset_id"]
                .as_str()
                .ok_or("missing subset")?
                .to_owned(),
            task["task_id"].as_str().ok_or("missing ID")?.to_owned(),
        );
        if cases.insert(key, (task, [None, None, None])).is_some() {
            return Err("repeated manifest task".into());
        }
    }
    if !matches!(cases.len(), 3 | 1928)
        || !REGRESSIONS
            .iter()
            .all(|(_, id)| cases.keys().filter(|(_, task)| task == id).count() == 1)
    {
        return Err("expected the three historical tasks or the full 1928-task suite".into());
    }
    let mut binary = None;
    let mut attempts = BTreeMap::<String, usize>::new();
    for line in results.lines() {
        let row: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let key = (
            row["subset_id"]
                .as_str()
                .ok_or("missing subset")?
                .to_owned(),
            row["task_id"].as_str().ok_or("missing ID")?.to_owned(),
        );
        let (task, slots) = cases.get_mut(&key).ok_or("unknown task")?;
        if row["run_id"] != m["run_id"]
            || row["engine"] != "webfold"
            || row["task_version"] != task["task_version"]
            || row["fallback_used"] != false
        {
            return Err("run, engine, version or fallback mismatch".into());
        }
        let sha = row["engine_provenance"]["binary_sha256"]
            .as_str()
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("missing binary hash")?;
        if binary.get_or_insert_with(|| sha.to_owned()) != sha {
            return Err("mixed binary provenance".into());
        }
        let i = row["attempt"]
            .as_u64()
            .filter(|n| (1..=3).contains(n))
            .ok_or("invalid attempt")? as usize;
        let status = row["status"].as_str().ok_or("missing status")?.to_owned();
        *attempts.entry(status.clone()).or_default() += 1;
        if slots[i - 1].replace(status).is_some() {
            return Err("duplicate attempt".into());
        }
    }
    let mut by_subset = BTreeMap::<&str, [usize; 3]>::new();
    let mut failures = Vec::new();
    let mut regressions = BTreeMap::new();
    let mut passed = 0;
    let mut incomplete = 0;
    for ((subset, id), (_, slots)) in &cases {
        let counts = by_subset.entry(subset.as_str()).or_default();
        counts[0] += 1;
        if slots.iter().all(|v| v.as_deref() == Some("pass")) {
            passed += 1;
            counts[1] += 1;
        } else {
            if slots.iter().any(Option::is_none) {
                incomplete += 1;
                counts[2] += 1;
            }
            failures.push(json!({"subset":subset,"task":id,"attempts":slots}));
        }
        if let Some((case, _)) = REGRESSIONS.iter().find(|(_, t)| t == id) {
            regressions.insert(case, slots);
        }
    }
    let summary = json!({"schema":"webfold.lexbench.v1","run":m["run_id"],"manifest":m["bench_manifest"]["sha256"],"seed":m["seed"],"binary":binary,"results_sha256":digest(results.as_bytes()),
        "tasks":cases.len(),"passed_all_three":passed,"incomplete":incomplete,"attempts":attempts,"regressions":regressions,
        "subset_columns":["tasks","passed_all_three","incomplete"],"subsets":by_subset,"gate":passed==cases.len()});
    failures.insert(0, summary);
    Ok(failures)
}
