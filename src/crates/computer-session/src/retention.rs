//! Retention of closed-session artifacts: two classes, oldest-first pruning, low-disk warnings.
//!
//! Adapted from the pure retention logic of `drumsd-linux/src/forget.rs` (Drums Labs, Apache-2.0;
//! see `NOTICE`). Nothing here shells out or uses `unsafe`; the archive step of the original
//! (`tar --zstd`) is replaced by keeping the artifact directory as it is.
//!
//! A closed Computer leaves a directory of artifacts (logs, audit exports, captures). Each has a
//! class, decided by the caller from what it knows ([`Mode`], [`disposition_for`]):
//!
//! * [`Class::Full`]: the whole directory, kept under `<retained>/full/<name>/`. For Computers
//!   that ended failed, invalid or quarantined, and anything not known to be clean.
//! * [`Class::Summary`]: for Computers that ended valid. One small JSON manifest
//!   `<retained>/summary/<name>.summary.json` holds the caller's record and the name, size and
//!   sha256 of every dropped file. If the manifest cannot be written, the full directory is kept
//!   instead: fail toward keeping evidence.
//!
//! Nothing is pruned unless a [`Caps`] cap says so; the record just written is never pruned by
//! its own call.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Which closed sessions keep everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Failed, invalid and quarantined sessions keep everything; valid ones keep a summary.
    #[default]
    FailuresFull,
    /// Every session keeps everything.
    KeepAll,
}

/// The class of a kept record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    /// The whole artifact directory.
    Full,
    /// The JSON manifest only.
    Summary,
}

impl Class {
    /// Stable name (also the sub-directory).
    pub fn name(self) -> &'static str {
        match self {
            Class::Full => "full",
            Class::Summary => "summary",
        }
    }
}

/// What the caller knows about the directory being retained.
#[derive(Debug, Clone)]
pub enum Disposition {
    /// Keep everything.
    Full,
    /// The session ended valid: keep a manifest. `record` (gates, timings, ...) is merged into it;
    /// `reason` says why it is only a summary.
    Summary {
        /// The caller's record.
        record: Value,
        /// Why only a summary.
        reason: String,
    },
}

/// The class `mode` gives a session that ended valid (`ended_valid`) or not.
pub fn disposition_for(mode: Mode, ended_valid: bool, record: Value) -> Disposition {
    match (mode, ended_valid) {
        (Mode::FailuresFull, true) => Disposition::Summary {
            record,
            reason: "ended valid".into(),
        },
        _ => Disposition::Full,
    }
}

/// What [`retain`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retained {
    /// Where the record is now.
    pub at: PathBuf,
    /// Its class.
    pub class: Class,
    /// Bytes the source directory held.
    pub source_bytes: u64,
    /// Bytes the kept record holds.
    pub kept_bytes: u64,
    /// Why a summary was upgraded to a full record, if it was.
    pub note: Option<String>,
}

/// Bytes of a file, or of everything under a directory (symlinks count as themselves).
pub fn dir_bytes(p: &Path) -> u64 {
    let Ok(m) = p.symlink_metadata() else {
        return 0;
    };
    if !m.is_dir() {
        return m.len();
    }
    fs::read_dir(p)
        .map(|d| d.flatten().map(|e| dir_bytes(&e.path())).sum())
        .unwrap_or(0)
}

fn check_name(name: &str) -> io::Result<()> {
    let ok = !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.');
    if ok {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("bad retained name {name:?}"),
        ))
    }
}

fn now_epoch() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha256_file(p: &Path) -> io::Result<String> {
    let mut f = fs::File::open(p)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(&h.finalize()))
}

/// Most files listed in a manifest; the totals still count the rest.
const MANIFEST_MAX: usize = 400;

fn walk(base: &Path, p: &Path, out: &mut Vec<Value>, total: &mut (u64, u64)) {
    let Ok(rd) = fs::read_dir(p) else {
        return;
    };
    let mut es: Vec<_> = rd.flatten().collect();
    es.sort_by_key(|e| e.file_name());
    for e in es {
        let path = e.path();
        let Ok(m) = path.symlink_metadata() else {
            continue;
        };
        if m.is_dir() {
            walk(base, &path, out, total);
            continue;
        }
        total.0 += 1;
        total.1 += m.len();
        if out.len() >= MANIFEST_MAX {
            continue;
        }
        let rel = path
            .strip_prefix(base)
            .unwrap_or(&path)
            .display()
            .to_string();
        let sha = if m.file_type().is_file() {
            sha256_file(&path).ok()
        } else {
            None
        };
        out.push(json!({"path": rel, "bytes": m.len(), "sha256": sha}));
    }
}

/// Writes `<dest>/summary/<name>.summary.json` (as `.partial`, then renamed).
fn summarize(
    src: &Path,
    dest: &Path,
    name: &str,
    record: &Value,
    reason: &str,
) -> io::Result<(PathBuf, u64)> {
    let dir = dest.join(Class::Summary.name());
    fs::create_dir_all(&dir)?;
    let mut files = vec![];
    let mut total = (0u64, 0u64);
    walk(src, src, &mut files, &mut total);
    let doc = json!({
        "summary_version": 1,
        "name": name,
        "class": "summary",
        "reason": reason,
        "written_epoch": now_epoch(),
        "record": record,
        "dropped": {
            "files": total.0,
            "bytes": total.1,
            "listed": files.len(),
            "truncated": (files.len() as u64) < total.0,
            "manifest": files,
        },
    });
    let out = dir.join(format!("{name}.summary.json"));
    let part = dir.join(format!("{name}.summary.json.partial"));
    if let Err(e) = fs::write(&part, serde_json::to_vec_pretty(&doc)?) {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    if let Err(e) = fs::rename(&part, &out) {
        let _ = fs::remove_file(&part);
        return Err(e);
    }
    let n = fs::metadata(&out)?.len();
    Ok((out, n))
}

/// Copies files and directories (symlinks are skipped) for a move across filesystems.
pub fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let ft = e.file_type()?;
        let dst = to.join(e.file_name());
        if ft.is_dir() {
            copy_tree(&e.path(), &dst)?;
        } else if ft.is_file() {
            fs::copy(e.path(), &dst)?;
        }
    }
    Ok(())
}

/// Moves `src` to `dst`: a rename, or a copy and a removal when they are on different filesystems.
/// If the copy fails the partial copy is removed and `src` is untouched.
fn move_dir(src: &Path, dst: &Path) -> io::Result<()> {
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    if let Err(e) = copy_tree(src, dst) {
        let _ = fs::remove_dir_all(dst);
        return Err(e);
    }
    fs::remove_dir_all(src)
}

/// Keeps what `disp` says of `artifacts` (a closed session's directory) under `retained_dir`
/// as `name`, then removes `artifacts`. Nothing is deleted unretained: if the record cannot be
/// written, `artifacts` stays where it is and the error is returned.
pub fn retain(
    artifacts: &Path,
    retained_dir: &Path,
    name: &str,
    disp: Disposition,
) -> io::Result<Retained> {
    check_name(name)?;
    let source_bytes = dir_bytes(artifacts);
    let mut note = None;
    if let Disposition::Summary { record, reason } = &disp {
        match summarize(artifacts, retained_dir, name, record, reason) {
            Ok((at, kept_bytes)) => {
                fs::remove_dir_all(artifacts)?;
                return Ok(Retained {
                    at,
                    class: Class::Summary,
                    source_bytes,
                    kept_bytes,
                    note: None,
                });
            }
            // fail toward keeping evidence: a manifest that cannot be written becomes a full record
            Err(e) => note = Some(format!("summary failed, kept in full: {e}")),
        }
    }
    let full = retained_dir.join(Class::Full.name());
    fs::create_dir_all(&full)?;
    let at = full.join(name);
    if at.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} already retained", at.display()),
        ));
    }
    move_dir(artifacts, &at)?;
    Ok(Retained {
        kept_bytes: dir_bytes(&at),
        at,
        class: Class::Full,
        source_bytes,
        note,
    })
}

/// One kept record on disk.
#[derive(Debug, Clone)]
pub struct Entry {
    /// The directory (full) or manifest file (summary).
    pub path: PathBuf,
    /// Its size.
    pub bytes: u64,
    /// Last modification.
    pub modified: SystemTime,
    /// Its class.
    pub class: Class,
}

fn list_into(dir: &Path, class: Class, v: &mut Vec<Entry>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let wanted = match class {
            Class::Full => e.file_type().is_ok_and(|t| t.is_dir()),
            Class::Summary => name.ends_with(".summary.json"),
        };
        if !wanted {
            continue;
        }
        let path = e.path();
        let Ok(m) = e.metadata() else {
            continue;
        };
        v.push(Entry {
            bytes: dir_bytes(&path),
            modified: m.modified().unwrap_or(UNIX_EPOCH),
            class,
            path,
        });
    }
}

/// Every kept record in `dir` with its class, oldest first.
pub fn entries(dir: &Path) -> Vec<Entry> {
    let mut v = vec![];
    list_into(&dir.join(Class::Full.name()), Class::Full, &mut v);
    list_into(&dir.join(Class::Summary.name()), Class::Summary, &mut v);
    v.sort_by_key(|x| x.modified);
    v
}

/// Count and bytes of a class.
pub fn class_totals(dir: &Path, class: Class) -> (u64, u64) {
    entries(dir)
        .iter()
        .filter(|e| e.class == class)
        .fold((0, 0), |a, e| (a.0 + 1, a.1 + e.bytes))
}

/// Caps in bytes; `None` is no cap of that kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caps {
    /// Oldest summaries are deleted beyond this.
    pub summary: Option<u64>,
    /// Oldest full records are deleted beyond this (`None`: never pruned).
    pub full: Option<u64>,
    /// Oldest records of either class are deleted beyond this.
    pub total: Option<u64>,
}

/// A record that was deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pruned {
    /// Where it was.
    pub path: PathBuf,
    /// Its class.
    pub class: Class,
    /// Its size.
    pub bytes: u64,
}

fn remove_entry(e: &Entry) -> io::Result<()> {
    match e.class {
        Class::Full => fs::remove_dir_all(&e.path),
        Class::Summary => fs::remove_file(&e.path),
    }
}

fn prune_list(mut list: Vec<Entry>, cap: u64, protect: Option<&Path>, gone: &mut Vec<Pruned>) {
    let mut total: u64 = list.iter().map(|x| x.bytes).sum();
    list.sort_by_key(|x| x.modified);
    for e in list {
        if total <= cap {
            break;
        }
        if Some(e.path.as_path()) == protect {
            continue;
        }
        if remove_entry(&e).is_ok() {
            total = total.saturating_sub(e.bytes);
            gone.push(Pruned {
                path: e.path,
                class: e.class,
                bytes: e.bytes,
            });
        }
    }
}

/// Applies the caps, oldest first within each class, then the total cap over everything.
/// `protect` (the record just written) is never deleted. Returns what was deleted.
pub fn prune(dir: &Path, caps: Caps, protect: Option<&Path>) -> Vec<Pruned> {
    let mut gone = vec![];
    for (class, cap) in [(Class::Summary, caps.summary), (Class::Full, caps.full)] {
        if let Some(cap) = cap {
            let list = entries(dir)
                .into_iter()
                .filter(|e| e.class == class)
                .collect();
            prune_list(list, cap, protect, &mut gone);
        }
    }
    if let Some(cap) = caps.total {
        prune_list(entries(dir), cap, protect, &mut gone);
    }
    gone
}

/// When free space on the retention filesystem is low enough to warn about.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiskFloors {
    /// Warn below this many free MiB...
    pub min_free_mib: u64,
    /// ...or below this percent of the filesystem (the larger floor applies).
    pub min_free_pct: f64,
}

impl Default for DiskFloors {
    fn default() -> Self {
        Self {
            min_free_mib: 1024,
            min_free_pct: 5.0,
        }
    }
}

/// A low-space warning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LowDisk {
    /// Free bytes.
    pub free_bytes: u64,
    /// Filesystem size, bytes.
    pub total_bytes: u64,
    /// The floor that applied, bytes.
    pub floor_bytes: u64,
}

impl std::fmt::Display for LowDisk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "low disk space: {} MiB free of {} MiB, floor {} MiB",
            self.free_bytes / (1024 * 1024),
            self.total_bytes / (1024 * 1024),
            self.floor_bytes / (1024 * 1024)
        )
    }
}

/// Pure: is `free` of `total` bytes below the floors?
pub fn evaluate_disk(free: u64, total: u64, floors: &DiskFloors) -> Option<LowDisk> {
    let by_pct = (total as f64 * floors.min_free_pct.max(0.0) / 100.0) as u64;
    let floor_bytes = by_pct.max(floors.min_free_mib.saturating_mul(1024 * 1024));
    (free < floor_bytes).then_some(LowDisk {
        free_bytes: free,
        total_bytes: total,
        floor_bytes,
    })
}

/// Reads the filesystem holding `path` and evaluates it. `None` also when it cannot be read.
pub fn check_disk(path: &Path, floors: &DiskFloors) -> Option<LowDisk> {
    let free = crate::admission::free_bytes(path)?;
    let total = crate::admission::total_bytes(path)?;
    evaluate_disk(free, total, floors)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn mk(d: &Path, kb: usize) {
        fs::create_dir_all(d.join("sub")).unwrap();
        fs::write(d.join("run.log"), vec![b'x'; kb * 1024]).unwrap();
        fs::write(d.join("sub/audit.json"), b"{}").unwrap();
    }

    fn age(p: &Path, secs_ago: u64) {
        let t = SystemTime::now() - Duration::from_secs(secs_ago);
        let f = fs::File::open(p).unwrap();
        f.set_modified(t).unwrap();
    }

    #[test]
    fn a_failure_keeps_everything_and_empties_the_source() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("c1");
        mk(&src, 8);
        let r = retain(&src, &t.path().join("kept"), "c1-1", Disposition::Full).unwrap();
        assert_eq!(r.class, Class::Full);
        assert!(!src.exists());
        assert!(r.at.join("run.log").exists() && r.at.join("sub/audit.json").exists());
        assert_eq!(r.kept_bytes, r.source_bytes);
    }

    #[test]
    fn a_valid_session_keeps_a_manifest_with_hashes() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("c2");
        mk(&src, 4);
        let disp = disposition_for(
            Mode::FailuresFull,
            true,
            json!({"timings": {"start_s": 1.5}}),
        );
        let r = retain(&src, &t.path().join("kept"), "c2-1", disp).unwrap();
        assert_eq!(r.class, Class::Summary);
        assert!(!src.exists());
        assert!(r.kept_bytes < r.source_bytes + 2048);
        let doc: Value = serde_json::from_slice(&fs::read(&r.at).unwrap()).unwrap();
        assert_eq!(doc["class"], "summary");
        assert_eq!(doc["record"]["timings"]["start_s"], 1.5);
        assert_eq!(doc["dropped"]["files"], 2);
        assert_eq!(doc["dropped"]["bytes"], 4 * 1024 + 2);
        let m = doc["dropped"]["manifest"].as_array().unwrap();
        assert_eq!(m[0]["path"], "run.log");
        assert_eq!(m[0]["sha256"].as_str().unwrap().len(), 64);
        // sha256 of "{}"
        assert_eq!(
            m[1]["sha256"],
            "44136fa355b3678a1146ad16f7e8649e94fb4fc21fe77e8310c060f61caaff8a"
        );
    }

    #[test]
    fn modes_pick_the_class() {
        let v = json!({});
        assert!(matches!(
            disposition_for(Mode::FailuresFull, true, v.clone()),
            Disposition::Summary { .. }
        ));
        assert!(matches!(
            disposition_for(Mode::FailuresFull, false, v.clone()),
            Disposition::Full
        ));
        assert!(matches!(
            disposition_for(Mode::KeepAll, true, v),
            Disposition::Full
        ));
    }

    #[test]
    fn a_summary_that_cannot_be_written_becomes_a_full_record() {
        let t = tempfile::tempdir().unwrap();
        let kept = t.path().join("kept");
        fs::create_dir_all(&kept).unwrap();
        // `summary` is a file, so the manifest cannot be written
        fs::write(kept.join("summary"), b"").unwrap();
        let src = t.path().join("c3");
        mk(&src, 1);
        let disp = Disposition::Summary {
            record: json!({}),
            reason: "valid".into(),
        };
        let r = retain(&src, &kept, "c3-1", disp).unwrap();
        assert_eq!(r.class, Class::Full);
        assert!(r.note.as_deref().unwrap().contains("summary failed"));
        assert!(r.at.join("run.log").exists());
    }

    #[test]
    fn nothing_is_deleted_when_the_record_cannot_be_kept() {
        let t = tempfile::tempdir().unwrap();
        let bad = t.path().join("notadir");
        fs::write(&bad, b"").unwrap();
        let src = t.path().join("c4");
        mk(&src, 1);
        assert!(retain(&src, &bad, "c4-1", Disposition::Full).is_err());
        assert!(src.join("run.log").exists());
        // a name cannot escape either, and an existing record is never overwritten
        assert!(retain(&src, &t.path().join("kept"), "../x", Disposition::Full).is_err());
        let kept = t.path().join("kept");
        retain(&src, &kept, "dup", Disposition::Full).unwrap();
        mk(&src, 1);
        assert!(retain(&src, &kept, "dup", Disposition::Full).is_err());
        assert!(src.join("run.log").exists());
    }

    #[test]
    fn copy_tree_is_the_cross_filesystem_fallback() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("a");
        mk(&a, 2);
        copy_tree(&a, &t.path().join("b")).unwrap();
        assert_eq!(dir_bytes(&a), dir_bytes(&t.path().join("b")));
    }

    fn seed(kept: &Path) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
        let src = kept.parent().unwrap().join("src");
        let mk_one = |name: &str, full: bool, kb: usize, ago: u64| {
            let d = src.join(name);
            mk(&d, kb);
            let disp = if full {
                Disposition::Full
            } else {
                Disposition::Summary {
                    record: json!({"pad": "y".repeat(kb * 1024)}),
                    reason: "valid".into(),
                }
            };
            let r = retain(&d, kept, name, disp).unwrap();
            age(&r.at, ago);
            r.at
        };
        (
            mk_one("old-full", true, 64, 400),
            mk_one("new-full", true, 64, 100),
            mk_one("old-sum", false, 8, 300),
            mk_one("new-sum", false, 8, 50),
        )
    }

    #[test]
    fn no_cap_no_pruning_and_class_totals_count() {
        let t = tempfile::tempdir().unwrap();
        let kept = t.path().join("kept");
        seed(&kept);
        assert!(prune(&kept, Caps::default(), None).is_empty());
        assert!(prune(
            &kept,
            Caps {
                total: Some(u64::MAX),
                ..Caps::default()
            },
            None
        )
        .is_empty());
        assert_eq!(class_totals(&kept, Class::Full).0, 2);
        assert_eq!(class_totals(&kept, Class::Summary).0, 2);
        let es = entries(&kept);
        assert_eq!(es.len(), 4);
        assert!(
            es.windows(2).all(|w| w[0].modified <= w[1].modified),
            "oldest first"
        );
    }

    #[test]
    fn caps_prune_oldest_first_within_their_class() {
        let t = tempfile::tempdir().unwrap();
        let kept = t.path().join("kept");
        let (old_full, new_full, old_sum, new_sum) = seed(&kept);
        let one_sum = class_totals(&kept, Class::Summary).1 / 2;
        let gone = prune(
            &kept,
            Caps {
                summary: Some(one_sum + 1),
                ..Caps::default()
            },
            None,
        );
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].path, old_sum);
        assert!(!old_sum.exists() && new_sum.exists());
        assert!(
            old_full.exists() && new_full.exists(),
            "the summary cap leaves full records"
        );
        // full cap: drops the oldest full directory
        let gone = prune(
            &kept,
            Caps {
                full: Some(dir_bytes(&new_full)),
                ..Caps::default()
            },
            None,
        );
        assert_eq!(gone.len(), 1);
        assert_eq!(gone[0].class, Class::Full);
        assert!(!old_full.exists() && new_full.exists());
    }

    #[test]
    fn the_total_cap_goes_oldest_first_across_classes_and_protects_the_new_record() {
        let t = tempfile::tempdir().unwrap();
        let kept = t.path().join("kept");
        let (old_full, new_full, old_sum, new_sum) = seed(&kept);
        // total 0 would delete everything; the protected record survives
        let gone = prune(
            &kept,
            Caps {
                total: Some(0),
                ..Caps::default()
            },
            Some(&new_full),
        );
        assert_eq!(gone.len(), 3);
        // oldest first: old-full (400s), old-sum (300s), new-sum (50s)
        assert_eq!(gone[0].path, old_full);
        assert_eq!(gone[1].path, old_sum);
        assert_eq!(gone[2].path, new_sum);
        assert!(new_full.exists());
    }

    #[test]
    fn low_disk_is_evaluated_against_the_larger_floor() {
        let mib = 1024 * 1024;
        let f = DiskFloors {
            min_free_mib: 1024,
            min_free_pct: 5.0,
        };
        // 100 GiB: 5 % = 5 GiB beats 1 GiB
        let total = 100 * 1024 * mib;
        assert!(evaluate_disk(6 * 1024 * mib, total, &f).is_none());
        let w = evaluate_disk(4 * 1024 * mib, total, &f).unwrap();
        assert_eq!(w.floor_bytes, (total as f64 * 0.05) as u64);
        assert!(w.to_string().contains("low disk space"));
        // 10 GiB: 1 GiB absolute beats 512 MiB
        let small = 10 * 1024 * mib;
        assert!(evaluate_disk(2 * 1024 * mib, small, &f).is_none());
        assert!(evaluate_disk(512 * mib, small, &f).is_some());
        // exactly at the floor is not a warning
        assert!(evaluate_disk(1024 * mib, small, &f).is_none());
    }

    #[test]
    fn the_real_filesystem_can_be_checked() {
        let t = tempfile::tempdir().unwrap();
        // a floor of 0 never warns; an absurd floor always does
        assert!(check_disk(
            t.path(),
            &DiskFloors {
                min_free_mib: 0,
                min_free_pct: 0.0
            }
        )
        .is_none());
        assert!(check_disk(
            t.path(),
            &DiskFloors {
                min_free_mib: u64::MAX / (1024 * 1024),
                min_free_pct: 0.0
            }
        )
        .is_some());
    }
}
