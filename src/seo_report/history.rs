//! Audit history: each report is stored as `DIR/<host>/<UTC timestamp>.json`, and only the newest
//! `KEEP` reports per host are kept.
//!
//! File names are `YYYYMMDDTHHMMSSZ.json`. A second report in the same second gets `-2`, `-3`, and
//! so on, so no report is ever overwritten. Pruning removes only files whose names match that
//! pattern, so a file a user put in the directory is left alone.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Reports kept per host.
pub const KEEP: usize = 50;

/// The directory name for a host: lowercase, with anything outside `[a-z0-9.-]` replaced by `_`.
/// `None` for an empty host or one that starts with a dot.
pub fn host_dir_name(host: &str) -> Option<String> {
    let name: String = host
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    (!name.is_empty() && !name.starts_with('.')).then_some(name)
}

/// `YYYYMMDDTHHMMSSZ` for a Unix time in seconds (UTC).
pub fn timestamp_stem(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let rem = unix_secs % 86_400;
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Year, month and day of a day count since 1970-01-01 (proleptic Gregorian calendar).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// The current Unix time in seconds.
pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Store one report for `host` under `dir`, then prune that host to `KEEP` reports. Returns the
/// path written.
pub fn store(dir: &Path, host: &str, json: &str, unix_secs: u64) -> Result<PathBuf, String> {
    let name =
        host_dir_name(host).ok_or_else(|| format!("cannot store history for host {host:?}"))?;
    let host_dir = dir.join(name);
    std::fs::create_dir_all(&host_dir)
        .map_err(|e| format!("cannot create {}: {e}", host_dir.display()))?;
    let stem = timestamp_stem(unix_secs);
    for n in 1..=1000u32 {
        let file = if n == 1 {
            format!("{stem}.json")
        } else {
            format!("{stem}-{n}.json")
        };
        let path = host_dir.join(file);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut f) => {
                f.write_all(json.as_bytes())
                    .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
                prune(&host_dir, KEEP)?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("cannot write {}: {e}", path.display())),
        }
    }
    Err("too many reports in the same second".to_string())
}

/// The sort key of a report file name: its timestamp and its same-second number. `None` for a
/// name that is not a report file.
fn report_key(name: &str) -> Option<(String, u32)> {
    let stem = name.strip_suffix(".json")?;
    let (ts, suffix) = match stem.split_once('-') {
        Some((ts, n)) => (ts, Some(n)),
        None => (stem, None),
    };
    let b = ts.as_bytes();
    let shape_ok = b.len() == 16
        && b[..8].iter().all(u8::is_ascii_digit)
        && b[8] == b'T'
        && b[9..15].iter().all(u8::is_ascii_digit)
        && b[15] == b'Z';
    if !shape_ok {
        return None;
    }
    let n = match suffix {
        None => 1,
        Some(s) if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()) => s.parse().ok()?,
        Some(_) => return None,
    };
    Some((ts.to_string(), n))
}

/// The report files of one host directory, oldest first.
pub fn list(host_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(host_dir)
        .map_err(|e| format!("cannot read {}: {e}", host_dir.display()))?;
    let mut keyed: Vec<((String, u32), PathBuf)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_name()?.to_str()?.to_string();
            Some((report_key(&name)?, path))
        })
        .collect();
    keyed.sort();
    Ok(keyed.into_iter().map(|(_, p)| p).collect())
}

/// Delete the oldest report files of one host directory so that `keep` remain. Returns how many
/// were removed.
pub fn prune(host_dir: &Path, keep: usize) -> Result<usize, String> {
    let files = list(host_dir)?;
    let excess = files.len().saturating_sub(keep);
    for path in &files[..excess] {
        std::fs::remove_file(path).map_err(|e| format!("cannot remove {}: {e}", path.display()))?;
    }
    Ok(excess)
}

/// The two newest reports for `host`, older first.
pub fn last_two(dir: &Path, host: &str) -> Result<(PathBuf, PathBuf), String> {
    let name = host_dir_name(host).ok_or_else(|| format!("invalid host {host:?}"))?;
    let files = list(&dir.join(name))?;
    match files.as_slice() {
        [.., older, newer] => Ok((older.clone(), newer.clone())),
        _ => Err(format!(
            "history for {host} has {} report(s); two are needed",
            files.len()
        )),
    }
}
