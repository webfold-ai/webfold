//! Qualified private ranking inputs derived from the same native reports as the
//! accessibility history. Never publishes a leaderboard rank or replaces its pointer.
use crate::*;

pub fn require_native_render(v: &Value) -> Result<()> {
    let proof = &v["webfoldExecution"];
    if proof["engine"] != "native" || proof["rendered"] != true
        || proof["liveNetwork"] != true
        || !proof["mainDocumentStatus"].as_u64().is_some_and(|s| (200..300).contains(&s))
        || !v["runtimeError"].is_null()
    {
        return Err("no qualified rendered navigation".into());
    }
    Ok(())
}

fn category(v: &Value, name: &str) -> Option<u32> {
    let c = &v["categories"][name];
    let score = c["score"].as_f64().filter(|s| (0.0..=1.0).contains(s))?;
    let mut positive = 0usize;
    let mut seen = BTreeSet::new();
    for r in c["auditRefs"].as_array()? {
        let id = r["id"].as_str()?;
        if !seen.insert(id) { return None; }
        let weight = r["weight"].as_f64().filter(|w| *w >= 0.0)?;
        if weight > 0.0 {
            positive += 1;
            let a = &v["audits"][id];
            if a["scoreDisplayMode"] == "error" || !a["errorMessage"].is_null()
                || !a["score"].as_f64().is_some_and(|s| (0.0..=1.0).contains(&s))
            { return None; }
        }
    }
    (positive > 0).then_some((score * 10000.0).round() as u32)
}

pub fn candidate(row: &Value, dir: &Path) -> Result<Option<Value>> {
    let host = row["host"].as_str().ok_or("missing host")?;
    monitor::validate(row, host, None)?;
    if row["state"] != "complete" { return Ok(None); }
    let mut profiles = Vec::new();
    for step in row["steps"].as_array().ok_or("missing steps")? {
        let device = step["device"].as_str().ok_or("missing device")?;
        let raw = read(&dir.join(format!("{device}.json")))?;
        let digest = sha(&raw);
        if step["report_sha256"] != digest || step["report_bytes"] != raw.len() {
            return Err("candidate digest mismatch".into());
        }
        let v: Value = serde_json::from_slice(&raw)?;
        monitor::projection(&v, host, device, step["started_at"].as_str().ok_or("missing start")?,
            step["finished_at"].as_str().ok_or("missing finish")?)?;
        let Some(accessibility) = category(&v, "accessibility") else { return Ok(None); };
        let Some(seo) = category(&v, "seo") else { return Ok(None); };
        let Some(agentic) = category(&v, "agentic-browsing") else { return Ok(None); };
        profiles.push(json!({"device":device,"accessibility_bps":accessibility,"seo_bps":seo,
            "agentic_browsing_bps":agentic,"report_sha256":digest,"observed_at":step["observed_at"],
            "engine":step["engine"],"webfold_version":step["webfold_version"],
            "config":v["configSettings"]}));
    }
    Ok(Some(json!({"schema":"native-ranked-candidate-v1","state":"candidate_not_ranked",
        "profile":"native-homepage-mobile-desktop-v1","host":host,"run_id":row["run_id"],
        "slot":row["slot"],"binary_sha256":row["binary_sha256"],
        "accessibility_receipt_sha256":sha(&encode(row)?),"profiles":profiles,
        "wcag_conformance":"not_assessed"})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rendering_gate_refuses_shell_offline_and_http_error() {
        let mut v = synthetic_report("webfold.ai", "mobile");
        assert!(require_native_render(&v).is_ok());
        for (key, value) in [("rendered", json!(false)), ("liveNetwork", json!(false)),
            ("mainDocumentStatus", json!(404)), ("engine", json!("other"))] {
            let mut bad = v.clone(); bad["webfoldExecution"][key] = value;
            assert!(require_native_render(&bad).is_err());
        }
        v["webfoldExecution"] = Value::Null;
        assert!(require_native_render(&v).is_err());
    }
    #[test]
    fn no_partial_category_ranking() {
        let mut v = json!({"categories":{"seo":{"score":0.8,"auditRefs":[{"id":"a","weight":1}]}},
            "audits":{"a":{"score":0.8,"scoreDisplayMode":"numeric"}}});
        assert_eq!(category(&v,"seo"),Some(8000));
        v["audits"]["a"]["scoreDisplayMode"] = json!("error");
        assert_eq!(category(&v,"seo"),None);
        v["audits"]["a"]["scoreDisplayMode"] = json!("numeric");
        v["categories"]["seo"]["auditRefs"][0]["weight"] = json!(0);
        assert_eq!(category(&v,"seo"),None);
        assert_eq!(category(&v,"agentic-browsing"),None);
    }
}
