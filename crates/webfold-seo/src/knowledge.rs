//! Reduce trusted, independently adjudicated observations. No fetching or code execution.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, io::Read};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    protocol: Option<String>,
    url: String,
    revision: String,
    audit_id: String,
    receipts: Vec<Receipt>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    id: String,
    evidence_ref: String,
    observation: Observation,
}
#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Observation {
    Fact {
        correct: bool,
    },
    Release {
        released_s: u64,
        checked_s: u64,
        verified_s: Option<u64>,
    },
    Navigation {
        requests: u32,
        failed: u32,
        unnecessary: u32,
    },
    Answer {
        tokens: u32,
        correct: bool,
    },
    Instruction {
        required_step: u32,
        discovered_step: Option<u32>,
    },
    Example {
        executed_successfully: bool,
    },
    Task {
        outcome_verified: bool,
    },
    Support {
        accepted_by_expected_queue: bool,
    },
    Correction {
        fixed: bool,
        passed_later_recheck: bool,
    },
    Adoption {
        consent: bool,
        helpful: bool,
        adopted_within_window: bool,
    },
    Disclosure {
        restricted_marker_found: bool,
    },
}
const KEYS: [&str; 14] = [
    "knowledge_accuracy",
    "documentation_drift",
    "update_latency_seconds",
    "failed_requests",
    "unnecessary_requests",
    "tokens_per_correct",
    "instruction_discovery",
    "runnable_examples",
    "task_completion",
    "support_recovery",
    "knowledge_correction",
    "commercial_conversion",
    "information_disclosure",
    "navigation_requests_per_task",
];
fn reduce(b: Batch) -> Option<Value> {
    use Observation::*;
    let mut seen = HashSet::new();
    let mut totals = [(0u64, 0u64, 0u64); 14];
    let mut add = |i: usize, n: u64, d: u64| {
        let t = &mut totals[i];
        t.0 += n;
        t.1 += d;
        t.2 += 1;
    };
    if b.url.len() > 2048
        || !b.url.starts_with("https://")
        || b.revision.len() < 7
        || b.revision.len() > 64
        || !b.revision.bytes().all(|x| x.is_ascii_hexdigit())
        || b.audit_id.len() != 36
        || b.receipts.len() > 50000
    {
        return None;
    }
    // Bind a comparison to the grading protocol and exact cases, independently
    // of arrival order, revision, receipt addresses and measured outcomes.
    let mut cases = Vec::new();
    if let Some(protocol) = &b.protocol {
        if protocol.is_empty()
            || protocol.len() > 96
            || !protocol
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return None;
        }
    }
    for r in b.receipts {
        if b.protocol.is_some() {
            let tag = serde_json::to_value(&r.observation).ok()?["kind"]
                .as_str()?
                .to_owned();
            cases.push((tag, r.id.clone()));
        }
        if r.id.trim().is_empty() || !seen.insert(r.id) || r.evidence_ref.trim().is_empty() {
            return None;
        }
        match r.observation {
            Fact { correct } => add(0, correct as u64, 1),
            Release {
                released_s,
                checked_s,
                verified_s,
            } => {
                if released_s > checked_s || checked_s > 253402300799 {
                    return None;
                }
                add(1, verified_s.is_none() as u64, 1);
                if let Some(v) = verified_s {
                    if v > checked_s {
                        return None;
                    }
                    add(2, v.saturating_sub(released_s), 1)
                }
            }
            Navigation {
                requests,
                failed,
                unnecessary,
            } => {
                if requests == 0 || failed > requests || unnecessary > requests {
                    return None;
                }
                add(3, failed.into(), requests.into());
                add(4, unnecessary.into(), requests.into());
                add(13, requests.into(), 1);
            }
            Answer { tokens, correct } => add(5, tokens.into(), correct as u64),
            Instruction {
                required_step,
                discovered_step,
            } => add(
                6,
                discovered_step.is_some_and(|s| s <= required_step) as u64,
                1,
            ),
            Example {
                executed_successfully,
            } => add(7, executed_successfully as u64, 1),
            Task { outcome_verified } => add(8, outcome_verified as u64, 1),
            Support {
                accepted_by_expected_queue,
            } => add(9, accepted_by_expected_queue as u64, 1),
            Correction {
                fixed,
                passed_later_recheck,
            } => add(10, (fixed && passed_later_recheck) as u64, 1),
            Adoption {
                consent,
                helpful,
                adopted_within_window,
            } => {
                if consent && helpful {
                    add(11, adopted_within_window as u64, 1)
                }
            }
            Disclosure {
                restricted_marker_found,
            } => add(12, restricted_marker_found as u64, 1),
        }
    }
    let mut metrics = json!({});
    for (k, (n, d, count)) in KEYS.into_iter().zip(totals) {
        metrics[k] = json!({"numerator":n,"denominator":d,"observations":count,"value":(d>0).then(||n as f64/d as f64)});
    }
    let mut report = json!({"schema":"webfold.knowledge.v1","url":b.url,"revision":b.revision,"audit_id":b.audit_id,"metrics":metrics});
    if let Some(protocol) = b.protocol {
        cases.sort_unstable();
        let digest = Sha256::digest(serde_json::to_vec(&(&protocol, cases)).ok()?);
        report["cohort"] = json!({"protocol":protocol,"sha256":format!("{digest:x}")});
    }
    Some(report)
}
pub fn run() -> i32 {
    let mut buf = Vec::new();
    if std::io::stdin().take(8388609).read_to_end(&mut buf).is_ok() && buf.len() <= 8388608 {
        if let Some(out) = serde_json::from_slice(&buf).ok().and_then(reduce) {
            println!("{out}");
            return 0;
        }
    }
    eprintln!("Invalid knowledge receipts (8 MiB maximum)");
    2
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check(events: Vec<Value>) -> Option<Value> {
        let receipts: Vec<_> = events
            .into_iter()
            .enumerate()
            .map(|(i, o)| json!({"id":i.to_string(),"evidence_ref":"test","observation":o}))
            .collect();
        reduce(serde_json::from_value(json!({"url":"https://example.org/docs/","audit_id":"c52b8fd6-b986-454b-885a-7e8297874000","revision":"abc1234","receipts":receipts})).unwrap()).map(|v|v["metrics"].clone())
    }
    #[test]
    fn boundaries() {
        let m = check(vec![
            json!({"kind":"release","released_s":10,"verified_s":9,"checked_s":11}),
            json!({"kind":"release","released_s":10,"checked_s":11}),
            json!({"kind":"answer","tokens":30,"correct":false}),
            json!({"kind":"answer","tokens":20,"correct":true}),
            json!({"kind":"adoption","consent":false,"helpful":true,"adopted_within_window":true}),
            json!({"kind":"support","accepted_by_expected_queue":true}),
            json!({"kind":"correction","fixed":true,"passed_later_recheck":false}),
        ])
        .unwrap();
        for (k, v) in [
            ("documentation_drift", 0.5),
            ("tokens_per_correct", 50.),
            ("update_latency_seconds", 0.),
            ("support_recovery", 1.),
            ("knowledge_correction", 0.),
        ] {
            assert_eq!(m[k]["value"], v)
        }
        assert!(m["commercial_conversion"]["value"].is_null());
        assert!(m["task_completion"]["value"].is_null());
    }
    #[test]
    fn impossible_counts() {
        assert!(
            check(vec![
                json!({"kind":"navigation","requests":1,"failed":2,"unnecessary":0})
            ])
            .is_none()
        );
    }
}
