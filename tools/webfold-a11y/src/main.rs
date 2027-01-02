use serde_json::json;
use std::{collections::BTreeMap, path::Path};
use webfold_a11y::*;
fn entry() -> Result<i32> {
    let mut args = std::env::args().skip(1);
    let command = args.next().ok_or("use audit, monitor, rank-export, act or htmlcs")?;
    let mut fields = BTreeMap::new();
    let mut flags = std::collections::BTreeSet::new();
    while let Some(k) = args.next() {
        if ["--publish", "--inventory-only"].contains(&k.as_str()) {
            if !flags.insert(k) {
                return Err("duplicate flag".into());
            }
            continue;
        }
        if ![
            "--host",
            "--state-dir",
            "--binary",
            "--retry-run",
            "--manifest",
            "--sha256",
            "--limit",
            "--output",
            "--reference",
        ]
        .contains(&k.as_str())
        {
            return Err("unknown flag".into());
        }
        let v = args.next().ok_or("missing flag value")?;
        if v.starts_with("--") || fields.insert(k, v).is_some() {
            return Err("missing or duplicate value".into());
        }
    }
    let get = |k: &str| {
        fields
            .get(k)
            .map(String::as_str)
            .ok_or("required flag missing")
    };
    let binary_name = fields
        .get("--binary")
        .map(String::as_str)
        .unwrap_or("webfold-seo");
    match command.as_str() {
        "audit" | "monitor" => {
            if fields.keys().any(|k| {
                !["--host", "--state-dir", "--binary", "--retry-run"].contains(&k.as_str())
            }) || flags.contains("--inventory-only")
            {
                return Err("invalid monitor arguments".into());
            }
            let host = get("--host")?;
            if !valid_host(host) {
                return Err("invalid host".into());
            }
            let root = Path::new(get("--state-dir")?);
            if flags.contains("--publish") {
                #[cfg(feature = "storage")]
                {
                    use monitor::Blob;
                    let r2 = storage::R2::from_env()?;
                    let iota = storage::Iota::from_env()?;
                    let (row, dir) = if let Some(r) = fields.get("--retry-run") {
                        monitor::retry(root, host, r)?
                    } else {
                        let slot = chrono::Utc::now().date_naive().to_string();
                        if let Some(old) = r2.get(&monitor::key(host, &slot))? {
                            let row = serde_json::from_slice(&old)?;
                            monitor::validate(&row, host, Some(&slot))?;
                            if iota.get(&format!("{}.json", sha(&old)))?.as_deref()
                                != Some(old.as_slice())
                            {
                                return Err("existing receipt lacks Iota readback".into());
                            }
                            let candidate_sha256 = ranking::retained_candidate_ref(&row, &r2, &iota)?;
                            println!(
                                "{}",
                                json!({"state":"already_published","run_id":row["run_id"],"audit_state":row["state"],"audit":coverage::retained(&row,&r2)?,"rank_candidate_sha256":candidate_sha256})
                            );
                            return Ok(if row["state"] == "complete" { 0 } else { 1 });
                        }
                        monitor::collect(host, binary_name, root)?
                    };
                    monitor::publish(&row, &dir, &r2, &iota)?;
                    let candidate_sha256 = ranking::candidate(&row, &dir)?
                        .map(|c| encode(&c).map(|b| sha(&b))).transpose()?;
                    println!(
                        "{}",
                        json!({"run_id":row["run_id"],"host":host,"state":row["state"],"published":true,"audit":coverage::summary(&row,&dir)?,"rank_candidate_sha256":candidate_sha256})
                    );
                    return Ok(if row["state"] == "complete" { 0 } else { 1 });
                }
                #[cfg(not(feature = "storage"))]
                return Err("storage feature disabled".into());
            }
            if fields.contains_key("--retry-run") {
                return Err("retry requires publish".into());
            }
            let (row, dir) = monitor::collect(host, binary_name, root)?;
            println!(
                "{}",
                json!({"run_id":row["run_id"],"host":host,"state":row["state"],"published":false,"audit":coverage::summary(&row,&dir)?})
            );
            Ok(if row["state"] == "complete" { 0 } else { 1 })
        }
        "rank-export" => {
            if fields.keys().any(|k| !["--host", "--sha256"].contains(&k.as_str()))
                || !flags.is_empty() { return Err("invalid rank-export arguments".into()); }
            #[cfg(feature = "storage")]
            {
                let row = ranking::export(get("--host")?, get("--sha256")?,
                    &storage::R2::from_env()?, &storage::Iota::from_env()?)?;
                println!("{row}");
                Ok(0)
            }
            #[cfg(not(feature = "storage"))]
            return Err("storage feature disabled".into());
        }
        "act" | "htmlcs" => {
            let permitted = if command == "act" {
                &["--manifest", "--sha256", "--limit", "--binary", "--output"][..]
            } else {
                &["--reference", "--binary", "--output"][..]
            };
            if fields.keys().any(|k| !permitted.contains(&k.as_str()))
                || flags.contains("--publish")
                || command == "htmlcs" && flags.contains("--inventory-only")
            {
                return Err("invalid benchmark arguments".into());
            }
            let bin = if command == "act" && !flags.contains("--inventory-only") {
                Some(binary(binary_name)?)
            } else if command == "htmlcs" {
                fields.get("--binary").map(|x| binary(x)).transpose()?
            } else {
                None
            };
            let result = if command == "act" {
                bench::act(
                    Path::new(get("--manifest")?),
                    get("--sha256")?,
                    fields
                        .get("--limit")
                        .map(|x| x.parse())
                        .transpose()?
                        .unwrap_or(24),
                    bin.as_deref(),
                )?
            } else {
                bench::htmlcs(Path::new(get("--reference")?), bin.as_deref())?
            };
            write_new(Path::new(get("--output")?), &encode(&result)?)?;
            let mut summary = result;
            summary.as_object_mut().unwrap().remove("results");
            println!("{summary}");
            Ok(0)
        }
        _ => Err("use audit, monitor, rank-export, act or htmlcs".into()),
    }
}
fn main() {
    match entry() {
        Ok(code) => std::process::exit(code),
        Err(_) => {
            eprintln!("webfold-a11y: operation failed; check arguments, permissions, native evidence or scoped bindings");
            std::process::exit(2)
        }
    }
}
