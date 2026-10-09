//! GitHub access: tarball fetch (codeload via curl shell-out), repo metadata,
//! partitioned search. Unauthenticated only.

use anyhow::Context;
use flate2::read::GzDecoder;
use serde::Serialize;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

fn curl(url: &str, out: Option<&Path>) -> anyhow::Result<Vec<u8>> {
    let mut cmd = Command::new("curl");
    cmd.args(["-fsSL", "--retry", "2", "--max-time", "300", url]);
    match out {
        Some(p) => {
            cmd.arg("-o").arg(p);
            let st = cmd.status().context("curl not available")?;
            anyhow::ensure!(st.success(), "curl failed for {url}");
            Ok(Vec::new())
        }
        None => {
            let outp = cmd.output().context("curl not available")?;
            anyhow::ensure!(
                outp.status.success(),
                "curl failed for {url}: {}",
                String::from_utf8_lossy(&outp.stderr)
            );
            Ok(outp.stdout)
        }
    }
}

pub fn split_repo(repo: &str) -> anyhow::Result<(String, String)> {
    let (o, r) = repo.split_once('/').context("repo must be owner/name")?;
    anyhow::ensure!(!o.is_empty() && !r.is_empty() && !o.contains('/') && !r.contains('/'));
    Ok((o.to_string(), r.to_string()))
}

/// Fetch a repo tarball (HEAD) via codeload and unpack into `dir/owner__repo`.
pub fn fetch_tarball(repo: &str, dir: &Path) -> anyhow::Result<PathBuf> {
    let (o, r) = split_repo(repo)?;
    let dest = dir.join(format!("{o}__{r}"));
    if dest.join(".done").exists() {
        return Ok(dest);
    }
    fs::create_dir_all(&dest)?;
    let url = format!("https://codeload.github.com/{o}/{r}/tar.gz/HEAD");
    let tgz = dest.join("_src.tar.gz");
    curl(&url, Some(&tgz)).with_context(|| format!("fetch {url}"))?;
    let file = File::open(&tgz)?;
    let gz = GzDecoder::new(file);
    let mut archive = tar::Archive::new(gz);
    archive.set_preserve_permissions(false);
    for entry in archive.entries()? {
        let mut entry = entry?;
        let raw = entry.path()?.to_path_buf();
        let stripped: PathBuf = raw.components().skip(1).collect();
        if stripped.as_os_str().is_empty() {
            continue;
        }
        if stripped.components().any(|c| c.as_os_str() == "..") {
            continue;
        }
        let out = dest.join(&stripped);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        entry.unpack(&out)?;
    }
    let _ = fs::remove_file(&tgz);
    fs::write(dest.join(".done"), "ok")?;
    Ok(dest)
}

#[derive(Debug, Clone, Serialize)]
pub struct RepoMeta {
    pub full_name: String,
    pub stars: u64,
    pub forks: u64,
    pub days_since_push: Option<i64>,
    pub archived: bool,
    pub fork: bool,
    pub homepage: String,
    pub owner_type: String,
    pub license: String,
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn now_days() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64 / 86400)
        .unwrap_or(0)
}

fn days_since(date_iso: &str) -> Option<i64> {
    let date = date_iso.split('T').next()?;
    let mut it = date.split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    let d: i64 = it.next()?.parse().ok()?;
    Some((now_days() - days_from_civil(y, m, d)).max(0))
}

pub fn repo_meta(repo: &str) -> Option<RepoMeta> {
    let (o, r) = split_repo(repo).ok()?;
    let url = format!("https://api.github.com/repos/{o}/{r}");
    let body = curl(&url, None).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&body).ok()?;
    Some(RepoMeta {
        full_name: v["full_name"].as_str().unwrap_or(repo).to_string(),
        stars: v["stargazers_count"].as_u64().unwrap_or(0),
        forks: v["forks_count"].as_u64().unwrap_or(0),
        days_since_push: v["pushed_at"].as_str().and_then(days_since),
        archived: v["archived"].as_bool().unwrap_or(false),
        fork: v["fork"].as_bool().unwrap_or(false),
        homepage: v["homepage"].as_str().unwrap_or("").to_string(),
        owner_type: v["owner"]["type"].as_str().unwrap_or("Unknown").to_string(),
        license: v["license"]["spdx_id"]
            .as_str()
            .unwrap_or("None")
            .to_string(),
    })
}

fn urlencode(q: &str) -> String {
    let mut out = String::new();
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Partitioned repository search (unauthenticated: 10 req/min, 1000/query cap).
pub fn discover(query: &str, max: u32) -> anyhow::Result<()> {
    let q = urlencode(query);
    let per_page = 100u32;
    let mut got = 0u32;
    for page in 1..=10u32 {
        let url = format!(
            "https://api.github.com/search/repositories?q={q}&per_page={per_page}&page={page}"
        );
        let body = curl(&url, None)?;
        let v: serde_json::Value = serde_json::from_slice(&body)?;
        let items = v["items"].as_array().cloned().unwrap_or_default();
        if items.is_empty() {
            break;
        }
        for it in &items {
            println!(
                "{}\t{}\t{}",
                it["full_name"].as_str().unwrap_or("?"),
                it["stargazers_count"].as_u64().unwrap_or(0),
                it["pushed_at"].as_str().unwrap_or("?")
            );
            got += 1;
            if got >= max {
                break;
            }
        }
        if got >= max || items.len() < per_page as usize {
            break;
        }
        if page == 10 {
            eprintln!("note: partition saturated at 1000 results — split the query further");
        }
        sleep(Duration::from_millis(6_500));
    }
    Ok(())
}
