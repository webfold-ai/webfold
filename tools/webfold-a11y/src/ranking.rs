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

pub(crate) fn category(v: &Value, name: &str) -> Option<u32> {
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
    candidate_with(row, |device, _digest| read(&dir.join(format!("{device}.json"))))
}
fn candidate_with(row: &Value, raw_report: impl Fn(&str, &str) -> Result<Vec<u8>>) -> Result<Option<Value>> {
    let host = row["host"].as_str().ok_or("missing host")?;
    monitor::validate(row, host, None)?;
    if row["state"] != "complete" { return Ok(None); }
    let mut profiles = Vec::new();
    for step in row["steps"].as_array().ok_or("missing steps")? {
        let device = step["device"].as_str().ok_or("missing device")?;
        let raw = raw_report(device, step["report_sha256"].as_str().ok_or("missing raw digest")?)?;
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

/// Recover the candidate reference after a successful publication, including
/// a crash after the durable write but before stdout reached the fleet receipt.
pub fn retained_candidate_ref(row: &Value, r2: &dyn monitor::Blob, iota: &dyn monitor::Blob) -> Result<Option<String>> {
    let Some(c) = candidate_with(row, |_device, hash| {
        if !is_hex(hash,64) { return Err("invalid raw digest".into()); }
        r2.get(&format!("receipts/private/{PROFILE}/{hash}.json"))?.ok_or_else(|| "raw report missing".into())
    })? else { return Ok(None); };
    let bytes = encode(&c)?;
    let digest = sha(&bytes);
    let host = row["host"].as_str().ok_or("missing host")?;
    if r2.get(&format!("receipts/private/native-ranked-candidate-v1/{host}/{digest}.json"))?.as_deref() != Some(bytes.as_slice())
        || iota.get(&format!("{digest}.json"))?.as_deref() != Some(bytes.as_slice()) {
        return Err("retained candidate missing or inconsistent".into());
    }
    Ok(Some(digest))
}

/// Export exactly one reviewed, retained candidate as the existing Corpusforge
/// InputRow. No inventory scan; never accept a caller's score or infer membership.
pub const RANK_PROFILE_PREFIX: &str = "webfold-native-agentic-seo-a11y-v1:";
pub fn export(host: &str, digest: &str, r2: &dyn monitor::Blob, iota: &dyn monitor::Blob) -> Result<Value> {
    if !valid_host(host) || !is_hex(digest, 64) { return Err("invalid candidate reference".into()); }
    let raw = r2.get(&format!("receipts/private/native-ranked-candidate-v1/{host}/{digest}.json"))?
        .ok_or("candidate missing")?;
    if sha(&raw) != digest || iota.get(&format!("{digest}.json"))?.as_deref() != Some(raw.as_slice()) {
        return Err("candidate readback mismatch".into());
    }
    let c: Value = serde_json::from_slice(&raw)?;
    let receipt = c["accessibility_receipt_sha256"].as_str()
        .filter(|x| is_hex(x, 64)).ok_or("bad receipt reference")?;
    let receipt_bytes = iota.get(&format!("{receipt}.json"))?.ok_or("receipt missing")?;
    if sha(&receipt_bytes) != receipt { return Err("receipt digest mismatch".into()); }
    let row: Value = serde_json::from_slice(&receipt_bytes)?;
    monitor::validate(&row, host, None)?;
    let slot = row["slot"].as_str().ok_or("missing slot")?;
    if r2.get(&monitor::key(host, slot))?.as_deref() != Some(receipt_bytes.as_slice()) {
        return Err("public accessibility receipt missing or inconsistent".into());
    }
    let rebuilt = candidate_with(&row, |_device, hash| {
        if !is_hex(hash, 64) { return Err("invalid raw digest".into()); }
        r2.get(&format!("receipts/private/{PROFILE}/{hash}.json"))?.ok_or_else(|| "raw report missing".into())
    })?.ok_or("no qualifying candidate")?;
    if encode(&rebuilt)? != raw { return Err("candidate projection mismatch".into()); }
    let profiles = rebuilt["profiles"].as_array().ok_or("missing profiles")?;
    if profiles.len() != 2 { return Err("bad profile count".into()); }
    let mean = |field: &str| -> Result<u64> {
        let a = profiles[0][field].as_u64().filter(|v| *v <= 10000).ok_or("invalid field")?;
        let b = profiles[1][field].as_u64().filter(|v| *v <= 10000).ok_or("invalid field")?;
        Ok((a + b + 100) / 200) // nearest integer percent, two equal device weights
    };
    let at = date(row["finished_at"].as_str().ok_or("missing finish")?)?
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let binary = row["binary_sha256"].as_str().filter(|x| is_hex(x, 64)).ok_or("missing binary digest")?;
    Ok(json!({"host":host,"audit":{"profile":format!("{RANK_PROFILE_PREFIX}{binary}"),"observed_at":at,
        "receipt_sha256":digest,"retrievability":mean("agentic_browsing_bps")?,
        "seo":mean("seo_bps")?,"accessibility":mean("accessibility_bps")?}}))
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
