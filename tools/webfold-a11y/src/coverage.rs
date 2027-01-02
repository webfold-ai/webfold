//! Project validated evidence without revisiting the target or changing rank eligibility.
use crate::*;

pub fn summary(row: &Value, dir: &Path) -> Result<Value> {
    project(row, |device, _| read(&dir.join(format!("{device}.json"))))
}

pub fn retained(row: &Value, store: &dyn monitor::Blob) -> Result<Value> {
    project(row, |_, digest| {
        if !is_hex(digest, 64) {
            return Err("invalid audit digest".into());
        }
        store
            .get(&format!("receipts/private/{PROFILE}/{digest}.json"))?
            .ok_or_else(|| "retained audit missing".into())
    })
}

fn project(row: &Value, read_report: impl Fn(&str, &str) -> Result<Vec<u8>>) -> Result<Value> {
    let host = row["host"].as_str().ok_or("missing host")?;
    monitor::validate(row, host, None)?;
    let mut devices = Vec::new();
    for step in row["steps"].as_array().ok_or("missing steps")? {
        let device = step["device"].as_str().ok_or("missing device")?;
        let mut report = Value::Null;
        if step["state"] == "complete" {
            let raw = read_report(
                device,
                step["report_sha256"].as_str().ok_or("missing digest")?,
            )?;
            if step["report_sha256"] != sha(&raw) || step["report_bytes"] != raw.len() {
                return Err("audit evidence mismatch".into());
            }
            report = serde_json::from_slice(&raw)?;
            let projection = monitor::projection(
                &report,
                host,
                device,
                step["started_at"].as_str().ok_or("missing start")?,
                step["finished_at"].as_str().ok_or("missing finish")?,
            )?;
            for (k, v) in projection.as_object().ok_or("invalid projection")? {
                if step[k] != *v {
                    return Err("receipt does not match report".into());
                }
            }
        }
        let coverage = audit_catalogue::coverage(&Value::Null, |category| {
            ranking::category(&report, category)
        });
        devices.push(
            json!({"device":device,"state":step["state"],"reason":step["reason"],
            "report_sha256":step["report_sha256"],"coverage":coverage}),
        );
    }
    Ok(
        json!({"schema":"webfold.audit.monitor.v1","host":host,"run_id":row["run_id"],
        "receipt_sha256":sha(&encode(row)?),"devices":devices}),
    )
}
