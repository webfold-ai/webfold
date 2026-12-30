use crate::*;
pub fn projection(v: &Value, host: &str, device: &str, begin: &str, end: &str) -> Result<Value> {
    let states = rules(v)?;
    let url = format!("https://{host}/");
    if v["requestedUrl"] != url || v["configSettings"]["formFactor"] != device {
        return Err("target/profile mismatch".into());
    }
    let final_url = url::Url::parse(v["finalDisplayedUrl"].as_str().ok_or("missing final URL")?)?;
    if final_url.scheme() != "https"
        || final_url.host_str() != Some(host)
        || final_url.port().is_some()
        || !final_url.username().is_empty()
        || final_url.password().is_some()
    {
        return Err("cross-origin result".into());
    }
    let observed = date(v["fetchTime"].as_str().ok_or("missing fetch timestamp")?)?;
    if observed < date(begin)? - chrono::Duration::seconds(5)
        || observed > date(end)? + chrono::Duration::seconds(5)
    {
        return Err("stale report".into());
    }
    let score = v["categories"]["accessibility"]["score"]
        .as_f64()
        .filter(|s| (0.0..=1.0).contains(s))
        .ok_or("unscored")?;
    let counts: BTreeMap<_, _> = STATES
        .iter()
        .map(|s| (*s, states.values().filter(|v| v.as_str() == *s).count()))
        .collect();
    let ids = |state: &str| {
        states
            .iter()
            .filter(|(_, v)| v.as_str() == state)
            .map(|(k, _)| k.to_owned())
            .collect::<Vec<_>>()
    };
    Ok(
        json!({"state":"complete","score_bps":(score*10000.0).round() as u32,"rule_counts":counts,"failed_rule_ids":ids("failed"),"incomplete_rule_ids":ids("incomplete"),"engine":v["lighthouseVersion"],"webfold_version":v["webfoldVersion"].as_str().unwrap_or("unknown").chars().take(80).collect::<String>(),"observed_at":observed.to_rfc3339_opts(chrono::SecondsFormat::Millis,true),"manual_wcag":"not_assessed"}),
    )
}
fn state(steps: &[Value]) -> &str {
    match steps.iter().filter(|s| s["state"] == "complete").count() {
        2 => "complete",
        1 => "partial",
        _ => "unmeasured",
    }
}
pub fn collect(host: &str, bin: &str, root: &Path) -> Result<(Value, PathBuf)> {
    if !valid_host(host) {
        return Err("invalid public host".into());
    }
    private_dir(root)?;
    let run_id = id()?;
    let dir = root.join(&run_id);
    private_dir(&dir)?;
    let began = time();
    let slot = date(&began)?.date_naive().to_string();
    let exe = binary(bin).ok();
    let fingerprint = exe.as_deref().map(binary_hash).transpose()?;
    let mut steps = Vec::new();
    for device in ["mobile", "desktop"] {
        let start = time();
        let tick = Instant::now();
        let url = format!("https://{host}/");
        let mut step = json!({"device":device,"state":"not_measured","started_at":start});
        if let Some(exe) = &exe {
            match run(
                exe,
                &[
                    "lighthouse",
                    &url,
                    "--form-factor",
                    device,
                    "--only-categories",
                    "accessibility",
                    "--output",
                    "json",
                    "--quiet",
                ],
                Duration::from_secs(90),
            ) {
                Ok(raw) => {
                    let end = time();
                    match serde_json::from_slice(&raw)
                        .ok()
                        .and_then(|v| projection(&v, host, device, &start, &end).ok())
                    {
                        Some(p) => {
                            write_new(&dir.join(format!("{device}.json")), &raw)?;
                            step.as_object_mut()
                                .unwrap()
                                .extend(p.as_object().unwrap().clone());
                            step["report_sha256"] = json!(sha(&raw));
                            step["report_bytes"] = json!(raw.len());
                        }
                        None => {
                            step["state"] = json!("failed");
                            step["reason"] = json!("invalid_or_failed_report");
                        }
                    }
                }
                Err(e) => {
                    if e.to_string() == "timeout" {
                        step["state"] = json!("timeout");
                        step["reason"] = json!("timeout");
                    } else {
                        step["state"] = json!("failed");
                        step["reason"] = json!("invalid_or_failed_report");
                    }
                }
            }
        } else {
            step["reason"] = json!("runner_missing");
        }
        step["elapsed_ms"] = json!(tick.elapsed().as_millis() as u64);
        step["finished_at"] = json!(time());
        steps.push(step);
    }
    if let (Some(exe), Some(hash)) = (&exe, &fingerprint) {
        if binary_hash(exe)? != *hash {
            return Err("binary changed during audit".into());
        }
    }
    let row = json!({"schema":PROFILE,"host":host,"slot":slot,"run_id":run_id,"profile":PROFILE,"started_at":began,"finished_at":time(),"state":state(&steps),"steps":steps,"binary_sha256":fingerprint,"wcag_conformance":"not_assessed"});
    write_new(&dir.join("receipt.json"), &encode(&row)?)?;
    Ok((row, dir))
}
pub fn validate(row: &Value, host: &str, slot: Option<&str>) -> Result<()> {
    let s = |key: &str| row[key].as_str().ok_or("missing receipt identity");
    let start = date(s("started_at")?)?;
    let end = date(s("finished_at")?)?;
    if !valid_host(host)
        || row["host"] != host
        || row["schema"] != PROFILE
        || row["profile"] != PROFILE
        || !valid_id(s("run_id")?)
        || s("slot")? != start.date_naive().to_string()
        || slot.is_some_and(|x| row["slot"] != x)
        || end < start
        || row["wcag_conformance"] != "not_assessed"
    {
        return Err("receipt identity mismatch".into());
    }
    let steps = row["steps"].as_array().ok_or("missing steps")?;
    if steps.len() != 2
        || steps[0]["device"] != "mobile"
        || steps[1]["device"] != "desktop"
        || row["state"] != state(steps)
    {
        return Err("invalid steps".into());
    }
    let catalogue = catalogue()?;
    for step in steps {
        let a = date(
            step["started_at"]
                .as_str()
                .ok_or("missing step timestamp")?,
        )?;
        let b = date(
            step["finished_at"]
                .as_str()
                .ok_or("missing step timestamp")?,
        )?;
        if a < start || b < a || b > end || step["elapsed_ms"].as_u64().is_none() {
            return Err("invalid step timing".into());
        }
        match step["state"].as_str() {
            Some("complete") => {
                let counts = &step["rule_counts"];
                let mut total = 0u64;
                for k in STATES {
                    total += counts[k]
                        .as_u64()
                        .filter(|n| *n <= 105)
                        .ok_or("invalid count")?;
                }
                if total != 105
                    || step["score_bps"].as_u64().is_none_or(|n| n > 10000)
                    || !is_hex(step["report_sha256"].as_str().unwrap_or(""), 64)
                    || step["report_bytes"]
                        .as_u64()
                        .is_none_or(|n| n == 0 || n > MAX as u64)
                    || !is_hex(row["binary_sha256"].as_str().unwrap_or(""), 64)
                    || step["manual_wcag"] != "not_assessed"
                {
                    return Err("invalid measured evidence".into());
                }
                let mut seen = BTreeSet::new();
                for (key, k) in [
                    ("failed_rule_ids", "failed"),
                    ("incomplete_rule_ids", "incomplete"),
                ] {
                    let ids = step[key].as_array().ok_or("missing ids")?;
                    if ids.len() as u64 != counts[k].as_u64().unwrap() {
                        return Err("count mismatch".into());
                    }
                    for id in ids {
                        let id = id.as_str().ok_or("bad id")?;
                        if !catalogue.contains(id) || !seen.insert(id) {
                            return Err("bad rule evidence".into());
                        }
                    }
                }
            }
            Some("not_measured" | "timeout" | "failed") => {}
            _ => return Err("unknown step state".into()),
        }
    }
    Ok(())
}
pub fn retry(root: &Path, host: &str, run_id: &str) -> Result<(Value, PathBuf)> {
    if !valid_id(run_id) {
        return Err("invalid run id".into());
    }
    let dir = root.join(run_id);
    private_dir(&dir)?;
    let row = serde_json::from_slice(&read(&dir.join("receipt.json"))?)?;
    validate(&row, host, None)?;
    if row["run_id"] != run_id {
        return Err("run identity mismatch".into());
    }
    Ok((row, dir))
}
pub trait Blob {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>>;
    fn put_once(&self, key: &str, data: &[u8]) -> Result<()>;
}
pub fn key(host: &str, slot: &str) -> String {
    format!("receipts/{PROFILE}/{host}/{slot}.json")
}
pub fn publish(row: &Value, dir: &Path, r2: &dyn Blob, iota: &dyn Blob) -> Result<()> {
    let host = row["host"].as_str().ok_or("missing host")?;
    validate(row, host, None)?;
    let data = encode(row)?;
    if read(&dir.join("receipt.json"))? != data {
        return Err("receipt modified".into());
    }
    for s in row["steps"].as_array().unwrap() {
        if s["state"] == "complete" {
            let device = s["device"].as_str().unwrap();
            let raw = read(&dir.join(format!("{device}.json")))?;
            let hash = sha(&raw);
            if s["report_sha256"] != hash || s["report_bytes"] != raw.len() {
                return Err("raw digest mismatch".into());
            }
            let p = projection(
                &serde_json::from_slice(&raw)?,
                host,
                device,
                s["started_at"].as_str().unwrap(),
                s["finished_at"].as_str().unwrap(),
            )?;
            if p.as_object().unwrap().iter().any(|(k, v)| s[k] != *v) {
                return Err("projection modified".into());
            }
            r2.put_once(&format!("receipts/private/{PROFILE}/{hash}.json"), &raw)?;
        }
    }
    iota.put_once(&format!("{}.json", sha(&data)), &data)?;
    r2.put_once(&key(host, row["slot"].as_str().unwrap()), &data)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn projection_guard() {
        let mut v = synthetic_report("webfold.ai", "mobile");
        let now = time();
        assert_eq!(
            projection(&v, "webfold.ai", "mobile", &now, &now).unwrap()["score_bps"],
            7500
        );
        assert!(projection(&v, "webfold.ai", "desktop", &now, &now).is_err());
        v["finalDisplayedUrl"] = json!("https://other.ai/");
        assert!(projection(&v, "webfold.ai", "mobile", &now, &now).is_err());
    }
    #[test]
    fn no_runner_is_not_zero() {
        let p = std::env::temp_dir().join(id().unwrap());
        let (row, d) = collect("webfold.ai", "/no/such/binary", &p).unwrap();
        assert_eq!(row["state"], "unmeasured");
        assert!(row["steps"][0]["score_bps"].is_null());
        validate(&row, "webfold.ai", None).unwrap();
        assert!(retry(&p, "other.ai", row["run_id"].as_str().unwrap()).is_err());
        assert!(d.exists());
        fs::remove_dir_all(p).unwrap();
    }
}
