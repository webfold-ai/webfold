use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io::{Read, Write},
    os::unix::{
        fs::{OpenOptionsExt, PermissionsExt},
        process::CommandExt,
    },
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
pub mod audit_catalogue;
pub mod bench;
pub mod coverage;
pub mod monitor;
pub mod ranking;
#[cfg(feature = "storage")]
pub mod storage;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub const MAX: usize = 32 * 1024 * 1024;
pub const PROFILE: &str = "native-accessibility-v1";
pub const STATES: [&str; 4] = ["passed", "failed", "incomplete", "inapplicable"];
pub fn sha(b: &[u8]) -> String {
    hex::encode(Sha256::digest(b))
}
pub fn is_hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
pub fn time() -> String {
    Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}
pub fn date(s: &str) -> Result<DateTime<Utc>> {
    Ok(DateTime::parse_from_rfc3339(s)?.with_timezone(&Utc))
}
pub fn id() -> Result<String> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|_| "entropy unavailable")?;
    b[6] = (b[6] & 15) | 64;
    b[8] = (b[8] & 63) | 128;
    let h = hex::encode(b);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    ))
}
pub fn valid_id(s: &str) -> bool {
    s.len() == 36
        && s.split('-').map(str::len).eq([8, 4, 4, 4, 12])
        && is_hex(&s.replace('-', "").to_string(), 32)
}
pub fn valid_host(s: &str) -> bool {
    s.len() <= 253
        && s.contains('.')
        && s.rsplit('.')
            .next()
            .is_some_and(|v| v.len() >= 2 && v.bytes().all(|b| b.is_ascii_lowercase()))
        && s.split('.').all(|v| {
            !v.is_empty()
                && v.len() <= 63
                && !v.starts_with('-')
                && !v.ends_with('-')
                && v.bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        })
        && ![
            ".local",
            ".localhost",
            ".internal",
            ".invalid",
            ".test",
            ".example",
            ".onion",
        ]
        .iter()
        .any(|x| s.ends_with(x))
}
pub fn catalogue() -> Result<BTreeSet<String>> {
    let doc: Value = serde_json::from_str(include_str!(
        "../../../crates/webfold-seo/src/lighthouse/axe/rule_ids.json"
    ))?;
    let ids: BTreeSet<_> = doc["rules"]
        .as_array()
        .ok_or("catalogue missing")?
        .iter()
        .filter_map(|r| r["id"].as_str().map(str::to_owned))
        .collect();
    if doc["count"] != 105 || ids.len() != 105 {
        return Err("wrong catalogue".into());
    }
    Ok(ids)
}
pub fn rules(v: &Value) -> Result<BTreeMap<String, String>> {
    let a = &v["webfoldAccessibility"];
    let expected = catalogue()?;
    if !v["runtimeError"].is_null()
        || !v["lighthouseVersion"]
            .as_str()
            .is_some_and(|x| x.ends_with("-webfold"))
        || a["schema"] != "webfold-accessibility-v1"
        || a["state"] != "complete"
        || a["catalogue"] != "axe-core-4.14.0"
        || a["expectedRules"] != expected.len()
    {
        return Err("missing native evidence".into());
    }
    let mut out = BTreeMap::new();
    for r in a["rules"].as_array().ok_or("no rules")? {
        let id = r["id"].as_str().ok_or("invalid id")?;
        let state = r["state"].as_str().ok_or("invalid state")?;
        if !expected.contains(id)
            || !STATES.contains(&state)
            || out.insert(id.to_owned(), state.to_owned()).is_some()
        {
            return Err("wrong or duplicate rule".into());
        }
    }
    if out.len() != expected.len() {
        return Err("incomplete rule denominator".into());
    }
    Ok(out)
}
pub fn read(p: &Path) -> Result<Vec<u8>> {
    let mut b = Vec::new();
    fs::File::open(p)?
        .take((MAX + 1) as u64)
        .read_to_end(&mut b)?;
    if b.len() > MAX {
        return Err("oversized artifact".into());
    }
    Ok(b)
}
pub fn encode(v: &Value) -> Result<Vec<u8>> {
    let mut x = serde_json::to_vec(v)?;
    x.push(b'\n');
    Ok(x)
}
pub fn write_new(p: &Path, b: &[u8]) -> Result<()> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(p)?;
    f.write_all(b)?;
    f.sync_all()?;
    Ok(())
}
pub fn private_dir(p: &Path) -> Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    if !p.exists() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(p)?;
    }
    let m = fs::symlink_metadata(p)?;
    if !m.is_dir() || m.permissions().mode() & 0o077 != 0 {
        return Err("not private directory".into());
    }
    Ok(())
}
pub fn binary(name: &str) -> Result<PathBuf> {
    let p = Path::new(name);
    let candidates = if p.components().count() > 1 {
        vec![p.to_owned()]
    } else {
        std::env::var_os("PATH")
            .map(|v| std::env::split_paths(&v).map(|d| d.join(p)).collect())
            .unwrap_or_default()
    };
    for p in candidates {
        if p.is_file() {
            return Ok(fs::canonicalize(p)?);
        }
    }
    Err("native runner missing".into())
}
pub fn binary_hash(p: &Path) -> Result<String> {
    let mut f = fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut b = [0u8; 65536];
    loop {
        let n = f.read(&mut b)?;
        if n == 0 {
            break;
        }
        h.update(&b[..n]);
    }
    Ok(hex::encode(h.finalize()))
}
/// Bound wall time and output, kill the whole native runner process group. Never pass storage secrets.
pub fn run(p: &Path, args: &[&str], timeout: Duration) -> Result<Vec<u8>> {
    let mut cmd = Command::new(p);
    cmd.args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);
    for k in [
        "PATH",
        "HOME",
        "LANG",
        "LC_ALL",
        "TZ",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
        "XDG_CACHE_HOME",
        "FONTCONFIG_PATH",
    ] {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
    let mut child = cmd.spawn()?;
    let pid = child.id() as i32;
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let result = stdout
            .by_ref()
            .take((MAX + 1) as u64)
            .read_to_end(&mut b)
            .map(|_| b);
        let _ = tx.send(result);
    });
    let began = Instant::now();
    let mut result = None;
    let mut status = None;
    loop {
        if result.is_none() {
            if let Ok(r) = rx.try_recv() {
                result = Some(r);
            }
        }
        if status.is_none() {
            status = child.try_wait()?;
        }
        if result
            .as_ref()
            .is_some_and(|r| r.as_ref().map_or(true, |b| b.len() > MAX))
            || began.elapsed() >= timeout
        {
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
            }
            let _ = child.wait();
            return Err(if began.elapsed() >= timeout {
                "timeout"
            } else {
                "output limit"
            }
            .into());
        }
        if let (Some(s), Some(_)) = (&status, &result) {
            if !s.success() {
                return Err("native execution failed".into());
            }
            return Ok(result.take().unwrap()?);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}
pub fn synthetic_report(host: &str, device: &str) -> Value {
    json!({"lighthouseVersion":"13.6.0-webfold","requestedUrl":format!("https://{host}/"),"finalDisplayedUrl":format!("https://{host}/"),"configSettings":{"formFactor":device},"fetchTime":time(),"webfoldExecution":{"engine":"native","rendered":true,"mainDocumentStatus":200,"liveNetwork":true},"categories":{"accessibility":{"score":0.75}},"webfoldAccessibility":{"schema":"webfold-accessibility-v1","state":"complete","catalogue":"axe-core-4.14.0","expectedRules":105,"rules":catalogue().unwrap().iter().map(|id|json!({"id":id,"state":"passed"})).collect::<Vec<_>>()}})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_denominator() {
        let mut v = synthetic_report("webfold.ai", "desktop");
        assert_eq!(rules(&v).unwrap().len(), 105);
        v["webfoldAccessibility"]["rules"][0]["id"] = json!("fake");
        assert!(rules(&v).is_err());
    }
    #[test]
    fn hosts() {
        for s in [
            "localhost",
            "127.0.0.1",
            "x.local",
            "https://webfold.ai",
            "webfold.ai/path",
            "x..au",
        ] {
            assert!(!valid_host(s));
        }
        assert!(valid_host("webfold.ai"));
    }
    #[test]
    fn timeout() {
        assert!(run(Path::new("/bin/sleep"), &["30"], Duration::from_millis(30)).is_err());
    }
}
