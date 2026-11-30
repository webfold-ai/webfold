//! bench-fetch library: pinned third-party benchmark sources (bench/SOURCES.toml).
//!
//! Kinds: `http` (one URL, optional byte range), `git-files` (files of a git commit, checked
//! against a per-file sha256 manifest), `build` (a binary rebuilt from tracked source),
//! `external` (an existing fetch script that already owns its own checksums).
//! No network is touched except by `fetch` and `check --remote`.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

pub type Res<T> = Result<T, String>;

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Source {
    pub id: String,
    pub kind: String,
    pub summary: Option<String>,
    pub url: Option<String>,
    /// Inclusive byte range "a-b" of `url`; the pinned sha256/size describe exactly those bytes.
    pub range: Option<String>,
    pub repo: Option<String>,
    pub commit: Option<String>,
    pub archive_url: Option<String>,
    pub version: Option<String>,
    pub license: Option<String>,
    pub sha256: Option<String>,
    pub size: Option<u64>,
    /// Path relative to bench/. A file for `http`/`build`, a directory for `git-files`.
    pub local: Option<String>,
    /// `git-files`: per-file manifest, lines `sha256<TAB>size<TAB>path-relative-to-local`.
    pub manifest: Option<String>,
    /// `git-files`: path of a manifest entry inside the upstream repo is `upstream_prefix + path`.
    pub upstream_prefix: Option<String>,
    pub command: Option<Vec<String>>,
    pub workdir: Option<String>,
    pub fetch_command: Option<String>,
    pub stored: Option<String>,
    pub used_by: Option<Vec<String>>,
    pub verified: Option<String>,
    pub note: Option<String>,
}

#[derive(Deserialize)]
struct SourcesFile {
    #[serde(rename = "source")]
    sources: Vec<Source>,
}

pub fn find_bench_dir(explicit: Option<PathBuf>) -> Res<PathBuf> {
    if let Some(p) = explicit.or_else(|| std::env::var_os("BENCH_DIR").map(PathBuf::from)) {
        return if p.join("SOURCES.toml").is_file() {
            Ok(p)
        } else {
            Err(format!("no SOURCES.toml in {}", p.display()))
        };
    }
    let mut d = std::env::current_dir().map_err(|e| e.to_string())?;
    loop {
        for c in [d.clone(), d.join("bench")] {
            if c.join("SOURCES.toml").is_file() {
                return Ok(c);
            }
        }
        if !d.pop() {
            return Err(
                "SOURCES.toml not found above the current directory (use --bench-dir)".into(),
            );
        }
    }
}

pub fn load_sources(bench: &Path) -> Res<Vec<Source>> {
    let text = fs::read_to_string(bench.join("SOURCES.toml")).map_err(|e| e.to_string())?;
    let f: SourcesFile = toml::from_str(&text).map_err(|e| format!("SOURCES.toml: {e}"))?;
    let mut seen = BTreeSet::new();
    for s in &f.sources {
        if !seen.insert(s.id.clone()) {
            return Err(format!("SOURCES.toml: duplicate id {}", s.id));
        }
        validate(s)?;
    }
    Ok(f.sources)
}

fn need<'a, T>(s: &Source, v: &'a Option<T>, name: &str) -> Res<&'a T> {
    v.as_ref()
        .ok_or_else(|| format!("source {}: kind {} needs `{}`", s.id, s.kind, name))
}

fn validate(s: &Source) -> Res<()> {
    match s.kind.as_str() {
        "http" => {
            need(s, &s.url, "url")?;
            need(s, &s.sha256, "sha256")?;
            need(s, &s.size, "size")?;
            need(s, &s.local, "local")?;
            if s.range.is_some() {
                range_of(s)?;
            }
        }
        "git-files" => {
            need(s, &s.repo, "repo")?;
            need(s, &s.commit, "commit")?;
            need(s, &s.local, "local")?;
            need(s, &s.manifest, "manifest")?;
        }
        "build" => {
            need(s, &s.command, "command")?;
            need(s, &s.local, "local")?;
        }
        "external" => {
            need(s, &s.fetch_command, "fetch_command")?;
        }
        k => return Err(format!("source {}: unknown kind {k}", s.id)),
    }
    Ok(())
}

fn range_of(s: &Source) -> Res<Option<(u64, u64)>> {
    let Some(r) = &s.range else { return Ok(None) };
    let (a, b) = r
        .split_once('-')
        .ok_or_else(|| format!("source {}: range must be a-b", s.id))?;
    let a: u64 = a
        .parse()
        .map_err(|_| format!("source {}: bad range", s.id))?;
    let b: u64 = b
        .parse()
        .map_err(|_| format!("source {}: bad range", s.id))?;
    if b < a {
        return Err(format!("source {}: bad range", s.id));
    }
    Ok(Some((a, b)))
}

pub fn cache_dir(bench: &Path) -> PathBuf {
    std::env::var_os("BENCH_FETCH_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| bench.join(".cache").join("fetch"))
}

pub fn sha256_file(p: &Path) -> Res<String> {
    let mut f = File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

pub fn sha256_bytes(b: &[u8]) -> String {
    hex(&Sha256::digest(b))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// One manifest line: (path, sha256, size).
pub fn read_manifest(bench: &Path, s: &Source) -> Res<Vec<(String, String, u64)>> {
    let p = bench.join(need(s, &s.manifest, "manifest")?);
    let text = fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut out = vec![];
    for (i, l) in text.lines().enumerate() {
        if l.trim().is_empty() {
            continue;
        }
        let f: Vec<&str> = l.splitn(3, '\t').collect();
        if f.len() != 3 || f[0].len() != 64 {
            return Err(format!(
                "{}:{}: want sha256<TAB>size<TAB>path",
                p.display(),
                i + 1
            ));
        }
        let size = f[1]
            .parse()
            .map_err(|_| format!("{}:{}: bad size", p.display(), i + 1))?;
        out.push((f[2].to_string(), f[0].to_string(), size));
    }
    Ok(out)
}

// ---------------------------------------------------------------- download

fn moved(s: &Source, url: &str, why: &str) -> String {
    format!(
        "source moved or changed: {url} {why}. Entry `{}` in bench/SOURCES.toml was pinned ({}). \
         The stored copy is not deleted for entries still marked stored; report this, do not repin silently.",
        s.id,
        s.verified.as_deref().unwrap_or("no verification note")
    )
}

/// Download bytes `[start, end]` (end inclusive, None = to EOF) of `url` into `part`, resuming
/// from whatever is already in `part`. `expect_len` (when known) bounds the transfer.
pub fn download(
    s: &Source,
    url: &str,
    part: &Path,
    start: u64,
    end: Option<u64>,
    expect_len: Option<u64>,
) -> Res<()> {
    if let Some(d) = part.parent() {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let mut have = fs::metadata(part).map(|m| m.len()).unwrap_or(0);
    if let Some(n) = expect_len {
        if have > n {
            fs::remove_file(part).ok();
            have = 0;
        }
        if have == n {
            return Ok(());
        }
    }
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(30))
        .timeout_read(std::time::Duration::from_secs(120))
        .build();
    let mut req = agent.get(url);
    let first = start + have;
    let ranged = first > 0 || end.is_some();
    if ranged {
        let r = match end {
            Some(e) => format!("bytes={first}-{e}"),
            None => format!("bytes={first}-"),
        };
        req = req.set("Range", &r);
    }
    let resp = match req.call() {
        Ok(r) => r,
        Err(ureq::Error::Status(416, _)) if have > 0 && expect_len.is_none() => return Ok(()),
        Err(ureq::Error::Status(c, _)) => return Err(moved(s, url, &format!("answered HTTP {c}"))),
        Err(e) => {
            return Err(format!(
                "{url}: transport error: {e} (nothing was changed; rerun to resume)"
            ))
        }
    };
    let append = match resp.status() {
        206 => true,
        200 if ranged => {
            if end.is_some() || start > 0 {
                return Err(moved(
                    s,
                    url,
                    "ignores Range requests (answered 200 to a ranged GET)",
                ));
            }
            false // asked to resume, server sent the whole body: restart
        }
        200 => false,
        c => return Err(moved(s, url, &format!("answered HTTP {c}"))),
    };
    let mut f = if append {
        OpenOptions::new().append(true).create(true).open(part)
    } else {
        File::create(part)
    }
    .map_err(|e| e.to_string())?;
    let limit = expect_len.map(|n| n - if append { have } else { 0 });
    let mut r = resp.into_reader();
    let mut buf = vec![0u8; 1 << 20];
    let mut got = 0u64;
    loop {
        let n = r
            .read(&mut buf)
            .map_err(|e| format!("{url}: read failed: {e} (partial file kept; rerun to resume)"))?;
        if n == 0 {
            break;
        }
        got += n as u64;
        if let Some(l) = limit {
            if got > l {
                fs::remove_file(part).ok();
                return Err(moved(s, url, "returned more bytes than pinned"));
            }
        }
        f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ---------------------------------------------------------------- per-kind state / fetch

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum State {
    Ok,
    Missing,
    Mismatch,
    Info,
}

pub struct Report {
    pub state: State,
    pub line: String,
}

pub fn local_state(bench: &Path, s: &Source) -> Res<Report> {
    match s.kind.as_str() {
        "http" | "build" => {
            let p = bench.join(s.local.as_ref().unwrap());
            if !p.is_file() {
                return Ok(Report {
                    state: State::Missing,
                    line: format!("missing {}", p.display()),
                });
            }
            match &s.sha256 {
                Some(want) => {
                    let got = sha256_file(&p)?;
                    if &got == want {
                        Ok(Report {
                            state: State::Ok,
                            line: "present, sha256 matches the pin".into(),
                        })
                    } else if s.kind == "build" {
                        Ok(Report { state: State::Info, line: format!("present, sha256 {} differs from the stored original (a rebuild is not byte-identical)", &got[..12]) })
                    } else {
                        Ok(Report {
                            state: State::Mismatch,
                            line: format!("present but sha256 {got} != pinned {want}"),
                        })
                    }
                }
                None => Ok(Report {
                    state: State::Info,
                    line: "present (no digest pinned)".into(),
                }),
            }
        }
        "git-files" => {
            let dir = bench.join(s.local.as_ref().unwrap());
            let (mut ok, mut miss, mut bad) = (0, 0, 0);
            for (p, h, _) in read_manifest(bench, s)? {
                let f = dir.join(&p);
                if !f.is_file() {
                    miss += 1;
                } else if sha256_file(&f)? == h {
                    ok += 1;
                } else {
                    bad += 1;
                }
            }
            let state = if bad > 0 {
                State::Mismatch
            } else if miss > 0 {
                State::Missing
            } else {
                State::Ok
            };
            Ok(Report {
                state,
                line: format!("{ok} files match, {miss} missing, {bad} differ from the manifest"),
            })
        }
        "external" if s.local.is_some() && s.sha256.is_some() => {
            // A stored copy that is kept on purpose: its digest is still pinned.
            let p = bench.join(s.local.as_ref().unwrap());
            if !p.is_file() {
                return Ok(Report {
                    state: State::Missing,
                    line: format!("missing {}", p.display()),
                });
            }
            let got = sha256_file(&p)?;
            if Some(&got) == s.sha256.as_ref() {
                Ok(Report {
                    state: State::Ok,
                    line: "stored copy kept; sha256 matches the pin".into(),
                })
            } else {
                Ok(Report {
                    state: State::Mismatch,
                    line: format!("stored copy sha256 {got} != pinned"),
                })
            }
        }
        "external" => {
            let present = s
                .manifest
                .as_ref()
                .map(|m| bench.join(m).is_file())
                .unwrap_or(true);
            Ok(Report {
                state: if present {
                    State::Info
                } else {
                    State::Mismatch
                },
                line: if present {
                    "not stored here; fetched by its own script".into()
                } else {
                    "its checksum manifest is missing".into()
                },
            })
        }
        _ => unreachable!(),
    }
}

fn expected_len(s: &Source) -> Res<Option<u64>> {
    if let Some((a, b)) = range_of(s)? {
        let n = b - a + 1;
        if let Some(sz) = s.size {
            if sz != n {
                return Err(format!(
                    "source {}: size {sz} does not match range length {n}",
                    s.id
                ));
            }
        }
        return Ok(Some(n));
    }
    Ok(s.size)
}

/// Download + verify (+ install). Returns a one-line summary.
pub fn fetch_source(bench: &Path, s: &Source, install: bool) -> Res<String> {
    let cache = cache_dir(bench);
    match s.kind.as_str() {
        "http" => {
            let url = s.url.as_ref().unwrap();
            let dest = bench.join(s.local.as_ref().unwrap());
            if install && dest.is_file() && sha256_file(&dest)? == *s.sha256.as_ref().unwrap() {
                return Ok("already present, sha256 matches".into());
            }
            let part = cache.join(format!("{}.part", s.id));
            let (start, end) = range_of(s)?.map(|(a, b)| (a, Some(b))).unwrap_or((0, None));
            download(s, url, &part, start, end, expected_len(s)?)?;
            let got = sha256_file(&part)?;
            if &got != s.sha256.as_ref().unwrap() {
                fs::remove_file(&part).ok();
                return Err(moved(
                    s,
                    url,
                    &format!("served sha256 {got}, pinned {}", s.sha256.as_ref().unwrap()),
                ));
            }
            if install {
                if let Some(d) = dest.parent() {
                    fs::create_dir_all(d).map_err(|e| e.to_string())?;
                }
                fs::copy(&part, &dest).map_err(|e| e.to_string())?;
                fs::remove_file(&part).ok();
                Ok(format!(
                    "installed {} ({} bytes, sha256 ok)",
                    dest.display(),
                    expected_len(s)?.unwrap_or(0)
                ))
            } else {
                fs::remove_file(&part).ok();
                Ok("original still serves identical bytes (sha256 ok)".into())
            }
        }
        "git-files" => fetch_git_files(bench, s, install, &cache),
        "build" => {
            let cmd = s.command.as_ref().unwrap();
            let wd = bench.join(s.workdir.as_deref().unwrap_or("."));
            if !install {
                return Ok(format!(
                    "build recipe only; to build: (cd {} && {})",
                    wd.display(),
                    cmd.join(" ")
                ));
            }
            let st = Command::new(&cmd[0])
                .args(&cmd[1..])
                .current_dir(&wd)
                .status()
                .map_err(|e| {
                    format!(
                        "cannot run `{}` ({e}). Build by hand: (cd {} && {})",
                        cmd[0],
                        wd.display(),
                        cmd.join(" ")
                    )
                })?;
            if !st.success() {
                return Err(format!(
                    "build failed: (cd {} && {})",
                    wd.display(),
                    cmd.join(" ")
                ));
            }
            let r = local_state(bench, s)?;
            Ok(format!("built; {}", r.line))
        }
        "external" => Ok(format!("run: {}", s.fetch_command.as_ref().unwrap())),
        _ => unreachable!(),
    }
}

fn fetch_git_files(bench: &Path, s: &Source, install: bool, cache: &Path) -> Res<String> {
    let repo = s.repo.as_ref().unwrap();
    let commit = s.commit.as_ref().unwrap();
    let url = s
        .archive_url
        .clone()
        .unwrap_or_else(|| format!("https://codeload.github.com/{repo}/tar.gz/{commit}"));
    let want: BTreeMap<String, (String, u64)> = read_manifest(bench, s)?
        .into_iter()
        .map(|(p, h, n)| (p, (h, n)))
        .collect();
    let prefix = s.upstream_prefix.clone().unwrap_or_default();
    let dir = bench.join(s.local.as_ref().unwrap());
    // Everything already installed and matching: no network.
    if install {
        let r = local_state(bench, s)?;
        if r.state == State::Ok {
            return Ok(format!("already present: {}", r.line));
        }
    }
    let part = cache.join(format!("{}.tar.gz.part", s.id));
    download(s, &url, &part, 0, None, None)?;
    let mut seen = BTreeSet::new();
    let (mut wrote, mut same, mut kept, mut bad) = (0u64, 0u64, 0u64, vec![]);
    let res = (|| -> Res<()> {
        let f = File::open(&part).map_err(|e| e.to_string())?;
        let mut ar = tar::Archive::new(flate2::read::GzDecoder::new(f));
        for e in ar.entries().map_err(|e| {
            format!("{url}: not a tar.gz ({e}); partial download kept, rerun to resume")
        })? {
            let mut e = e.map_err(|e| {
                format!("{url}: truncated archive ({e}); partial download kept, rerun to resume")
            })?;
            if !e.header().entry_type().is_file() {
                continue;
            }
            let full = e
                .path()
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .to_string();
            let Some((_, rel)) = full.split_once('/') else {
                continue;
            };
            let Some(rel) = rel.strip_prefix(prefix.as_str()) else {
                continue;
            };
            let Some((h, _)) = want.get(rel) else {
                continue;
            };
            let mut bytes = vec![];
            e.read_to_end(&mut bytes)
                .map_err(|e| format!("{url}: truncated archive ({e})"))?;
            seen.insert(rel.to_string());
            if &sha256_bytes(&bytes) != h {
                bad.push(rel.to_string());
                continue;
            }
            if install {
                let dest = dir.join(rel);
                if dest.is_file() {
                    if sha256_file(&dest)? == *h {
                        same += 1;
                    } else {
                        kept += 1; // a tracked local overlay: never overwritten
                    }
                    continue;
                }
                if let Some(d) = dest.parent() {
                    fs::create_dir_all(d).map_err(|e| e.to_string())?;
                }
                fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
                wrote += 1;
            }
        }
        Ok(())
    })();
    res?;
    fs::remove_file(&part).ok();
    let missing: Vec<&String> = want.keys().filter(|k| !seen.contains(*k)).collect();
    if !bad.is_empty() || !missing.is_empty() {
        return Err(moved(
            s,
            &url,
            &format!(
                "{} file(s) differ from the pinned sha256 (first: {:?}), {} pinned file(s) absent (first: {:?})",
                bad.len(),
                bad.first(),
                missing.len(),
                missing.first()
            ),
        ));
    }
    Ok(if install {
        format!("{} files verified; wrote {wrote}, already identical {same}, kept {kept} differing local file(s) untouched", want.len())
    } else {
        format!(
            "original still serves identical bytes for all {} pinned files",
            want.len()
        )
    })
}

// ---------------------------------------------------------------- commands

pub fn cmd_list(bench: &Path) -> Res<bool> {
    let src = load_sources(bench)?;
    println!(
        "{:<26} {:<10} {:>12}  {:<9} local / how",
        "id", "kind", "bytes", "state"
    );
    for s in &src {
        let bytes = if s.kind == "git-files" {
            read_manifest(bench, s)?.iter().map(|x| x.2).sum()
        } else {
            s.size.unwrap_or(0)
        };
        let r = local_state(bench, s)?;
        let st = match r.state {
            State::Ok => "present",
            State::Missing => "missing",
            State::Mismatch => "DIFFERS",
            State::Info => "-",
        };
        println!(
            "{:<26} {:<10} {:>12}  {:<9} {}",
            s.id,
            s.kind,
            bytes,
            st,
            s.local
                .clone()
                .or(s.fetch_command.clone())
                .unwrap_or_default()
        );
    }
    Ok(true)
}

fn pick<'a>(src: &'a [Source], ids: &[String]) -> Res<Vec<&'a Source>> {
    if ids.is_empty() {
        return Ok(src.iter().collect());
    }
    ids.iter()
        .map(|i| {
            src.iter()
                .find(|s| &s.id == i)
                .ok_or_else(|| format!("unknown id {i} (try `bench-fetch list`)"))
        })
        .collect()
}

pub fn cmd_check(bench: &Path, ids: &[String], remote: bool) -> Res<bool> {
    let src = load_sources(bench)?;
    let mut all = true;
    for s in pick(&src, ids)? {
        let r = local_state(bench, s)?;
        let bad = matches!(r.state, State::Mismatch | State::Missing);
        println!(
            "{:<26} local : {}{}",
            s.id,
            r.line,
            if bad {
                "   <-- run: bench-fetch fetch"
            } else {
                ""
            }
        );
        if r.state == State::Mismatch {
            all = false;
        }
        if remote && s.kind != "external" && s.kind != "build" {
            match fetch_source(bench, s, false) {
                Ok(m) => println!("{:<26} remote: {m}", s.id),
                Err(e) => {
                    println!("{:<26} remote: RED {e}", s.id);
                    all = false;
                }
            }
        }
    }
    Ok(all)
}

pub fn cmd_fetch(bench: &Path, ids: &[String]) -> Res<bool> {
    let src = load_sources(bench)?;
    let mut all = true;
    for s in pick(&src, ids)? {
        // With no ids, only entries that carry stored-then-removed data are fetched.
        if ids.is_empty() && matches!(s.kind.as_str(), "external" | "build") {
            continue;
        }
        match fetch_source(bench, s, true) {
            Ok(m) => println!("{:<26} {m}", s.id),
            Err(e) => {
                eprintln!("{:<26} FAILED: {e}", s.id);
                all = false;
            }
        }
    }
    Ok(all)
}

// ---------------------------------------------------------------- inventory

#[derive(Deserialize)]
struct Rule {
    class: String,
    reason: String,
    path: Option<String>,
    prefix: Option<String>,
    contains: Option<String>,
    ext: Option<Vec<String>>,
    source: Option<String>,
}

#[derive(Deserialize)]
struct Classes {
    #[serde(rename = "rule")]
    rules: Vec<Rule>,
}

pub fn cmd_inventory(bench: &Path, rev: &str, files: bool) -> Res<bool> {
    let src = load_sources(bench)?;
    let text =
        fs::read_to_string(bench.join("CLASSES.toml")).map_err(|e| format!("CLASSES.toml: {e}"))?;
    let classes: Classes = toml::from_str(&text).map_err(|e| format!("CLASSES.toml: {e}"))?;
    // manifest membership: path (relative to bench/) -> source id
    let mut member: BTreeMap<String, String> = BTreeMap::new();
    let mut manifest_rows: Vec<(String, String, u64)> = vec![]; // (source, path, bytes)
    for s in src.iter().filter(|s| s.kind == "git-files") {
        let dir = s.local.as_ref().unwrap().trim_end_matches('/').to_string();
        for (p, _, n) in read_manifest(bench, s)? {
            member.insert(format!("{dir}/{p}"), s.id.clone());
            manifest_rows.push((s.id.clone(), format!("{dir}/{p}"), n));
        }
    }
    for s in src.iter().filter(|s| s.kind == "http") {
        member.insert(s.local.clone().unwrap(), s.id.clone());
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(bench)
        .args(["ls-tree", "-r", "-l", rev, "--", "."])
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git ls-tree {rev}: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let mut tot: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let mut unmatched = vec![];
    let mut rows = vec![];
    let mut present: BTreeSet<String> = BTreeSet::new();
    for l in String::from_utf8_lossy(&out.stdout).lines() {
        let Some((meta, path)) = l.split_once('\t') else {
            continue;
        };
        let size: u64 = meta
            .split_whitespace()
            .nth(3)
            .and_then(|x| x.parse().ok())
            .unwrap_or(0);
        let src_id = member.get(path);
        present.insert(path.to_string());
        let hit = classes.rules.iter().find(|r| {
            r.path.as_ref().is_none_or(|p| p == path)
                && r.prefix
                    .as_ref()
                    .is_none_or(|p| path.starts_with(p.as_str()))
                && r.contains
                    .as_ref()
                    .is_none_or(|p| path.contains(p.as_str()))
                && r.ext
                    .as_ref()
                    .is_none_or(|e| e.iter().any(|x| path.ends_with(&format!(".{x}"))))
                && r.source.as_ref().is_none_or(|sid| src_id == Some(sid))
        });
        match hit {
            Some(r) => {
                let e = tot.entry(r.class.clone()).or_default();
                e.0 += 1;
                e.1 += size;
                if files {
                    rows.push(format!("{}\t{}\t{}\t{}", r.class, size, path, r.reason));
                }
            }
            None => unmatched.push(path.to_string()),
        }
    }
    if !unmatched.is_empty() {
        eprintln!(
            "{} file(s) match no rule in CLASSES.toml (first: {})",
            unmatched.len(),
            unmatched[0]
        );
        return Ok(false);
    }
    if files {
        for r in rows {
            println!("{r}");
        }
        return Ok(true);
    }
    println!("inventory of bench/ at {rev}");
    println!("{:<6} {:>7} {:>13}", "class", "files", "bytes");
    let (mut f, mut b) = (0, 0);
    for (c, (n, by)) in &tot {
        println!("{c:<6} {n:>7} {by:>13}");
        f += n;
        b += by;
    }
    println!("{:<6} {f:>7} {b:>13}", "total");
    let mut pinned: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    for (id, path, n) in &manifest_rows {
        if !present.contains(path) {
            let e = pinned.entry(id.as_str()).or_default();
            e.0 += 1;
            e.1 += n;
        }
    }
    for s in src.iter().filter(|s| s.kind == "http") {
        if !present.contains(s.local.as_ref().unwrap()) {
            pinned.insert(s.id.as_str(), (1, s.size.unwrap_or(0)));
        }
    }
    for (id, (n, by)) in &pinned {
        println!("pinned, not stored in tree: {id}: {n} files, {by} bytes (restore with `bench-fetch fetch {id}`)");
    }
    Ok(true)
}
