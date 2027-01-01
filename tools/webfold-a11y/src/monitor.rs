use crate::*;
fn version(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.-+".contains(&b))
}
fn instant(s: &str) -> Result<DateTime<Utc>> {
    let dt = date(s)?;
    if dt.to_rfc3339_opts(chrono::SecondsFormat::Millis, true) != s {
        return Err("noncanonical receipt time".into());
    }
    Ok(dt)
}
fn only_keys(v: &Value, allowed: &[&str]) -> bool {
    v.as_object()
        .is_some_and(|obj| obj.keys().all(|k| allowed.contains(&k.as_str())))
}
pub fn projection(v: &Value, host: &str, device: &str, begin: &str, end: &str) -> Result<Value> {
    let states = rules(v)?;
    ranking::require_native_render(v)?;
    let engine = v["lighthouseVersion"].as_str().ok_or("no engine version")?;
    let webfold = v["webfoldVersion"].as_str().unwrap_or("unknown");
    if !version(engine) || !version(webfold) {
        return Err("invalid engine identity".into());
    }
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
        json!({"state":"complete","score_bps":(score*10000.0).round() as u32,"rule_counts":counts,"failed_rule_ids":ids("failed"),"incomplete_rule_ids":ids("incomplete"),"engine":engine,"webfold_version":webfold,"observed_at":observed.to_rfc3339_opts(chrono::SecondsFormat::Millis,true),"manual_wcag":"not_assessed"}),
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
    validate(&row, host, None)?;
    write_new(&dir.join("receipt.json"), &encode(&row)?)?;
    Ok((row, dir))
}
pub fn validate(row: &Value, host: &str, slot: Option<&str>) -> Result<()> {
    let s = |key: &str| row[key].as_str().ok_or("missing receipt identity");
    let start = instant(s("started_at")?)?;
    let end = instant(s("finished_at")?)?;
    if !valid_host(host)
        || row["host"] != host
        || row["schema"] != PROFILE
        || row["profile"] != PROFILE
        || !valid_id(s("run_id")?)
        || s("slot")? != start.date_naive().to_string()
        || slot.is_some_and(|x| row["slot"] != x)
        || end < start
        || end > Utc::now() + chrono::Duration::seconds(5)
        || end - start > chrono::Duration::seconds(300)
        || !only_keys(
            row,
            &[
                "schema",
                "host",
                "slot",
                "run_id",
                "profile",
                "started_at",
                "finished_at",
                "state",
                "steps",
                "binary_sha256",
                "wcag_conformance",
            ],
        )
        || encode(row)?.len() > 65536
        || !(row["binary_sha256"].is_null()
            || is_hex(row["binary_sha256"].as_str().unwrap_or(""), 64))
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
        let a = instant(
            step["started_at"]
                .as_str()
                .ok_or("missing step timestamp")?,
        )?;
        let b = instant(
            step["finished_at"]
                .as_str()
                .ok_or("missing step timestamp")?,
        )?;
        if a < start || b < a || b > end || step["elapsed_ms"].as_u64().is_none_or(|n| n > 180000) {
            return Err("invalid step timing".into());
        }
        match step["state"].as_str() {
            Some("complete") => {
                let counts = &step["rule_counts"];
                let obs = instant(step["observed_at"].as_str().ok_or("no observed time")?)?;
                if !only_keys(
                    step,
                    &[
                        "device",
                        "state",
                        "started_at",
                        "finished_at",
                        "elapsed_ms",
                        "score_bps",
                        "rule_counts",
                        "failed_rule_ids",
                        "incomplete_rule_ids",
                        "engine",
                        "webfold_version",
                        "observed_at",
                        "report_sha256",
                        "report_bytes",
                        "manual_wcag",
                    ],
                ) || !only_keys(counts, &STATES)
                    || !step["engine"]
                        .as_str()
                        .is_some_and(|v| version(v) && v.ends_with("-webfold"))
                    || !step["webfold_version"].as_str().is_some_and(version)
                    || obs < a - chrono::Duration::seconds(5)
                    || obs > b + chrono::Duration::seconds(5)
                {
                    return Err("invalid public projection".into());
                }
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
            Some("not_measured" | "timeout" | "failed") => {
                if !only_keys(
                    step,
                    &[
                        "device",
                        "state",
                        "started_at",
                        "finished_at",
                        "elapsed_ms",
                        "reason",
                    ],
                ) || !matches!(
                    step["reason"].as_str(),
                    Some("runner_missing" | "timeout" | "invalid_or_failed_report")
                ) {
                    return Err("invalid unmeasured projection".into());
                }
            }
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
    // Reuse the same retained mobile/desktop reports. A candidate is private evidence,
    // not a ranked result. Missing categories do not invalidate accessibility history.
    if let Some(candidate) = ranking::candidate(row, dir)? {
        let bytes = encode(&candidate)?;
        let hash = sha(&bytes);
        iota.put_once(&format!("{hash}.json"), &bytes)?;
        r2.put_once(&format!("receipts/private/native-ranked-candidate-v1/{host}/{hash}.json"), &bytes)?;
    }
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
        v["webfoldExecution"]["rendered"] = json!(false);
        assert!(projection(&v, "webfold.ai", "mobile", &now, &now).is_err());
        v["webfoldExecution"]["rendered"] = json!(true);
        v["webfoldExecution"]["mainDocumentStatus"] = json!(404);
        assert!(projection(&v, "webfold.ai", "mobile", &now, &now).is_err());
        v["webfoldExecution"]["mainDocumentStatus"] = json!(200);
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

#[cfg(test)]
mod publication_tests {
    use super::*;
    use std::cell::RefCell;
    struct Fake<'a> {
        name: &'a str,
        trace: &'a RefCell<Vec<String>>,
        fail: bool,
        data: RefCell<BTreeMap<String, Vec<u8>>>,
    }
    impl Blob for Fake<'_> {
        fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
            Ok(self.data.borrow().get(key).cloned())
        }
        fn put_once(&self, key: &str, data: &[u8]) -> Result<()> {
            self.trace.borrow_mut().push(format!("{}:{key}", self.name));
            if self.fail {
                return Err("simulated failure".into());
            }
            let mut cache = self.data.borrow_mut();
            if cache.get(key).is_some_and(|b| b != data) {
                return Err("immutable conflict".into());
            }
            cache.insert(key.to_owned(), data.to_vec());
            Ok(())
        }
    }
    #[test]
    fn private_first_iota_then_public_and_retry() {
        let root = std::env::temp_dir().join(id().unwrap());
        private_dir(&root).unwrap();
        let run_id = id().unwrap();
        let dir = root.join(&run_id);
        private_dir(&dir).unwrap();
        let start = time();
        let mut steps = vec![];
        for device in ["mobile", "desktop"] {
            let v = synthetic_report("webfold.ai", device);
            let raw = encode(&v).unwrap();
            let end = time();
            let mut s = projection(&v, "webfold.ai", device, &start, &end).unwrap();
            s["device"] = json!(device);
            s["started_at"] = json!(start);
            s["finished_at"] = json!(end);
            s["elapsed_ms"] = json!(0);
            s["report_sha256"] = json!(sha(&raw));
            s["report_bytes"] = json!(raw.len());
            write_new(&dir.join(format!("{device}.json")), &raw).unwrap();
            steps.push(s);
        }
        let row = json!({"schema":PROFILE,"host":"webfold.ai","slot":date(&start).unwrap().date_naive().to_string(),"run_id":run_id,"profile":PROFILE,"started_at":start,"finished_at":time(),"state":"complete","steps":steps,"binary_sha256":"a".repeat(64),"wcag_conformance":"not_assessed"});
        write_new(&dir.join("receipt.json"), &encode(&row).unwrap()).unwrap();
        let trace = RefCell::new(Vec::new());
        let r2 = Fake {
            name: "r2",
            trace: &trace,
            fail: false,
            data: RefCell::new(BTreeMap::new()),
        };
        let mut iota = Fake {
            name: "iota",
            trace: &trace,
            fail: true,
            data: RefCell::new(BTreeMap::new()),
        };
        assert!(publish(&row, &dir, &r2, &iota).is_err());
        assert_eq!(trace.borrow().len(), 3);
        assert!(trace.borrow()[0].starts_with("r2:receipts/private/"));
        assert!(trace.borrow()[1].starts_with("r2:receipts/private/"));
        assert!(trace.borrow()[2].starts_with("iota:"));
        let public = key("webfold.ai", row["slot"].as_str().unwrap());
        assert!(r2.get(&public).unwrap().is_none());
        iota.fail = false;
        let (retry_row, retry_dir) = retry(&root, "webfold.ai", &run_id).unwrap();
        publish(&retry_row, &retry_dir, &r2, &iota).unwrap();
        assert_eq!(trace.borrow().last().unwrap(), &format!("r2:{public}"));
        assert_eq!(r2.get(&public).unwrap().unwrap(), encode(&row).unwrap());
        fs::write(dir.join("mobile.json"), b"tampered").unwrap();
        assert!(publish(&row, &dir, &r2, &iota).is_err());
        let mut modified = row.clone();
        modified["steps"][0]["private_contact"] = json!("not for publication");
        assert!(validate(&modified, "webfold.ai", None).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn retained_rank_export_uses_same_reports_and_fails_closed() {
        let root = std::env::temp_dir().join(id().unwrap());
        private_dir(&root).unwrap();
        let run_id = id().unwrap();
        let dir = root.join(&run_id);
        private_dir(&dir).unwrap();
        let start = time();
        let mut steps = vec![];
        for device in ["mobile", "desktop"] {
            let mut v = synthetic_report("webfold.ai", device);
            for (id, score) in [("accessibility", 0.75), ("seo", 0.83), ("agentic-browsing", 0.60), ("performance", 0.91), ("best-practices", 0.84)] {
                v["categories"][id] = json!({"score":score,"auditRefs":[{"id":id,"weight":1}]});
                v["audits"][id] = json!({"score":score,"scoreDisplayMode":"numeric"});
            }
            let raw = encode(&v).unwrap();
            let end = time();
            let mut s = projection(&v, "webfold.ai", device, &start, &end).unwrap();
            s["device"] = json!(device);
            s["started_at"] = json!(start);
            s["finished_at"] = json!(end);
            s["elapsed_ms"] = json!(0);
            s["report_sha256"] = json!(sha(&raw));
            s["report_bytes"] = json!(raw.len());
            write_new(&dir.join(format!("{device}.json")), &raw).unwrap();
            steps.push(s);
        }
        let row = json!({"schema":PROFILE,"host":"webfold.ai","slot":date(&start).unwrap().date_naive().to_string(),"run_id":run_id,"profile":PROFILE,"started_at":start,"finished_at":time(),"state":"complete","steps":steps,"binary_sha256":"a".repeat(64),"wcag_conformance":"not_assessed"});
        write_new(&dir.join("receipt.json"), &encode(&row).unwrap()).unwrap();
        let trace = RefCell::new(Vec::new());
        let r2 = Fake { name:"r2",trace:&trace,fail:false,data:RefCell::new(BTreeMap::new()) };
        let iota = Fake { name:"iota",trace:&trace,fail:false,data:RefCell::new(BTreeMap::new()) };
        publish(&row, &dir, &r2, &iota).unwrap();
        let summary = coverage::summary(&row, &dir).unwrap();
        assert_eq!(coverage::retained(&row, &r2).unwrap(), summary);
        for device in summary["devices"].as_array().unwrap() {
            let groups = device["coverage"]["groups"].as_array().unwrap();
            assert_eq!(groups.len(), 5);
            assert_eq!(groups.iter().find(|g| g["id"]=="performance").unwrap()["rendered_bps"], 9100);
        }
        let mut altered = row.clone();
        altered["steps"][0]["score_bps"] = json!(42);
        assert!(coverage::summary(&altered, &dir).is_err());
        let digest = ranking::retained_candidate_ref(&row,&r2,&iota).unwrap().unwrap();
        let delta = ranking::export("webfold.ai",&digest,&r2,&iota).unwrap();
        assert_eq!(delta["audit"]["retrievability"],60);
        assert_eq!(delta["audit"]["seo"],83);
        assert_eq!(delta["audit"]["accessibility"],75);
        assert_eq!(delta["audit"]["receipt_sha256"],digest);
        assert!(ranking::export("other.ai",&digest,&r2,&iota).is_err());
        let raw_key = format!("receipts/private/{PROFILE}/{}.json",row["steps"][0]["report_sha256"].as_str().unwrap());
        r2.data.borrow_mut().insert(raw_key,b"tampered".to_vec());
        assert!(coverage::retained(&row, &r2).is_err());
        assert!(ranking::export("webfold.ai",&digest,&r2,&iota).is_err());
        fs::remove_dir_all(root).unwrap();
    }

}
