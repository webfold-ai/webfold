//! Baseline management.
//!
//! * [`BaselineManifest`]: the original flat name -> entry manifest (kept as is).
//! * [`BaselineStore`]: a content-addressed, per-branch baseline store with a review workflow
//!   (`propose` -> `list_pending` -> `accept` / `reject`).

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BaselineEntry {
    pub name: String,
    pub blake3: String,
    pub width: u32,
    pub height: u32,
    pub file_path: String,
    pub updated_at: chrono::DateTime<chrono::Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BaselineManifest {
    pub version: u32,
    pub entries: HashMap<String, BaselineEntry>,
}

impl BaselineManifest {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self {
                version: 1,
                entries: HashMap::new(),
            });
        }
        let data = std::fs::read_to_string(path)?;
        let manifest = serde_json::from_str(&data)?;
        Ok(manifest)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        crate::fsutil::write_atomic(path, json.as_bytes())?;
        Ok(())
    }

    pub fn update(&mut self, name: &str, image_path: &Path, blake3: &str, width: u32, height: u32) {
        self.entries.insert(
            name.to_string(),
            BaselineEntry {
                name: name.to_string(),
                blake3: blake3.to_string(),
                width,
                height,
                file_path: image_path.to_string_lossy().to_string(),
                updated_at: chrono::Utc::now(),
            },
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Content-addressed, per-branch store
// ---------------------------------------------------------------------------------------------

use image::RgbaImage;
use std::path::PathBuf;

/// Errors from [`BaselineStore`].
#[derive(Debug, thiserror::Error)]
pub enum BaselineError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("image error: {0}")]
    Image(#[from] image::ImageError),
    #[error("invalid baseline key: {0}")]
    InvalidKey(String),
    #[error("invalid branch name: {0}")]
    InvalidBranch(String),
    #[error("no pending baseline for {0} on branch {1}")]
    NotPending(String, String),
    #[error("stored image {hash} is corrupt (content hashes to {actual})")]
    Corrupt { hash: String, actual: String },
    #[error("image object {0} is missing from the store")]
    MissingObject(String),
}

/// Identifies one screenshot slot: what was captured and under which conditions.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BaselineKey {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub theme: String,
    pub locale: String,
}

impl BaselineKey {
    pub fn new(name: &str, width: u32, height: u32, theme: &str, locale: &str) -> Self {
        Self {
            name: name.to_string(),
            width,
            height,
            theme: theme.to_string(),
            locale: locale.to_string(),
        }
    }

    fn validate(&self) -> Result<(), BaselineError> {
        if self.name.is_empty() {
            return Err(BaselineError::InvalidKey("name is empty".into()));
        }
        if self.width == 0 || self.height == 0 {
            return Err(BaselineError::InvalidKey("viewport has a zero side".into()));
        }
        for (what, v) in [
            ("name", &self.name),
            ("theme", &self.theme),
            ("locale", &self.locale),
        ] {
            if v.chars().any(|c| c == '\0' || c == '\u{1f}') {
                return Err(BaselineError::InvalidKey(format!(
                    "{what} contains a forbidden character"
                )));
            }
        }
        Ok(())
    }

    /// Stable, filesystem-safe identifier derived from the whole key.
    pub fn id(&self) -> String {
        let canonical = format!(
            "{}\u{1f}{}x{}\u{1f}{}\u{1f}{}",
            self.name, self.width, self.height, self.theme, self.locale
        );
        blake3::hash(canonical.as_bytes()).to_hex()[..24].to_string()
    }

    /// Human-readable label, e.g. `button/primary @1280x720 dark en-US`.
    pub fn label(&self) -> String {
        format!(
            "{} @{}x{} {} {}",
            self.name, self.width, self.height, self.theme, self.locale
        )
    }
}

/// An accepted baseline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredBaseline {
    pub key: BaselineKey,
    /// BLAKE3 of the stored PNG bytes; also the object's file name.
    pub blake3: String,
    pub width: u32,
    pub height: u32,
    pub accepted_at: chrono::DateTime<chrono::Utc>,
}

/// A candidate screenshot waiting for `accept` or `reject`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingBaseline {
    pub key: BaselineKey,
    pub blake3: String,
    pub width: u32,
    pub height: u32,
    /// Hash of the baseline this candidate would replace, if the branch has one.
    pub replaces: Option<String>,
    pub proposed_at: chrono::DateTime<chrono::Utc>,
}

/// What `propose` found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProposeOutcome {
    /// Identical to the current baseline; nothing recorded (a stale pending entry is cleared).
    Unchanged,
    /// No baseline exists for the key; recorded as pending.
    New,
    /// Differs from the current baseline; recorded as pending.
    Changed,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct BranchManifest {
    version: u32,
    entries: std::collections::BTreeMap<String, StoredBaseline>,
}

/// Content-addressed baseline store with per-branch manifests.
///
/// Layout under the root directory:
///
/// ```text
/// objects/<aa>/<blake3>.png            images, addressed by the hash of their bytes
/// branches/<branch>/manifest.json      accepted baselines (key id -> entry)
/// pending/<branch>/<key id>.json       candidates awaiting review
/// ```
///
/// Every file is written atomically (temp file + rename), so readers never see a partial file.
/// There is no cross-process locking: use one writer per branch at a time.
#[derive(Debug, Clone)]
pub struct BaselineStore {
    root: PathBuf,
}

fn branch_dir_name(branch: &str) -> Result<String, BaselineError> {
    if branch.is_empty() || branch.contains('\0') {
        return Err(BaselineError::InvalidBranch(branch.to_string()));
    }
    let slug: String = branch
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let slug = slug.trim_matches('.');
    // The hash suffix keeps `a/b` and `a_b` apart and neutralises `..`.
    Ok(format!(
        "{}-{}",
        if slug.is_empty() { "branch" } else { slug },
        &blake3::hash(branch.as_bytes()).to_hex()[..8]
    ))
}

impl BaselineStore {
    /// Opens (without creating) a store rooted at `root`.
    pub fn open(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn object_path(&self, hash: &str) -> PathBuf {
        self.root
            .join("objects")
            .join(&hash[..2.min(hash.len())])
            .join(format!("{hash}.png"))
    }

    fn manifest_path(&self, branch: &str) -> Result<PathBuf, BaselineError> {
        Ok(self
            .root
            .join("branches")
            .join(branch_dir_name(branch)?)
            .join("manifest.json"))
    }

    fn pending_dir(&self, branch: &str) -> Result<PathBuf, BaselineError> {
        Ok(self.root.join("pending").join(branch_dir_name(branch)?))
    }

    fn read_manifest(&self, branch: &str) -> Result<BranchManifest, BaselineError> {
        let p = self.manifest_path(branch)?;
        match std::fs::read_to_string(&p) {
            Ok(s) => Ok(serde_json::from_str(&s)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BranchManifest {
                version: 1,
                ..Default::default()
            }),
            Err(e) => Err(e.into()),
        }
    }

    fn write_manifest(&self, branch: &str, m: &BranchManifest) -> Result<(), BaselineError> {
        let json = serde_json::to_string_pretty(m)?;
        crate::fsutil::write_atomic(&self.manifest_path(branch)?, json.as_bytes())?;
        Ok(())
    }

    /// Stores an image and returns its content hash. Idempotent.
    pub fn put_image(&self, img: &RgbaImage) -> Result<String, BaselineError> {
        let mut buf = std::io::Cursor::new(Vec::new());
        img.write_to(&mut buf, image::ImageFormat::Png)?;
        let bytes = buf.into_inner();
        let hash = blake3::hash(&bytes).to_hex().to_string();
        let path = self.object_path(&hash);
        if !path.exists() {
            crate::fsutil::write_atomic(&path, &bytes)?;
        }
        Ok(hash)
    }

    /// Loads an image by hash, verifying the stored bytes still hash to `hash`.
    pub fn load_image(&self, hash: &str) -> Result<RgbaImage, BaselineError> {
        if hash.len() < 8 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(BaselineError::MissingObject(hash.to_string()));
        }
        let bytes = match std::fs::read(self.object_path(hash)) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(BaselineError::MissingObject(hash.to_string()))
            }
            Err(e) => return Err(e.into()),
        };
        let actual = blake3::hash(&bytes).to_hex().to_string();
        if actual != hash {
            return Err(BaselineError::Corrupt {
                hash: hash.to_string(),
                actual,
            });
        }
        Ok(image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)?.to_rgba8())
    }

    /// The accepted baseline for `key` on `branch`, if any.
    pub fn baseline(
        &self,
        branch: &str,
        key: &BaselineKey,
    ) -> Result<Option<StoredBaseline>, BaselineError> {
        key.validate()?;
        Ok(self.read_manifest(branch)?.entries.get(&key.id()).cloned())
    }

    /// Like [`baseline`](Self::baseline) but falls back to `fallback_branch` (typically the
    /// default branch) when `branch` has no baseline for the key. Returns the entry and the
    /// branch it came from.
    pub fn resolve(
        &self,
        branch: &str,
        fallback_branch: &str,
        key: &BaselineKey,
    ) -> Result<Option<(StoredBaseline, String)>, BaselineError> {
        if let Some(b) = self.baseline(branch, key)? {
            return Ok(Some((b, branch.to_string())));
        }
        if branch != fallback_branch {
            if let Some(b) = self.baseline(fallback_branch, key)? {
                return Ok(Some((b, fallback_branch.to_string())));
            }
        }
        Ok(None)
    }

    /// All accepted baselines on a branch, sorted by key label.
    pub fn list_baselines(&self, branch: &str) -> Result<Vec<StoredBaseline>, BaselineError> {
        let mut v: Vec<_> = self.read_manifest(branch)?.entries.into_values().collect();
        v.sort_by_key(|b| b.key.label());
        Ok(v)
    }

    /// Records `img` as a candidate for `key` on `branch`, unless it equals the branch's
    /// current baseline (in which case any stale pending entry is dropped).
    ///
    /// `against` selects the baseline to compare with; pass the result of
    /// [`resolve`](Self::resolve) to compare with an inherited baseline, or `None` to use the
    /// branch's own.
    pub fn propose(
        &self,
        branch: &str,
        key: &BaselineKey,
        img: &RgbaImage,
        against: Option<&StoredBaseline>,
    ) -> Result<ProposeOutcome, BaselineError> {
        key.validate()?;
        let own;
        let current = match against {
            Some(b) => Some(b),
            None => {
                own = self.baseline(branch, key)?;
                own.as_ref()
            }
        };
        let hash = self.put_image(img)?;
        let pending_path = self.pending_dir(branch)?.join(format!("{}.json", key.id()));
        if current.is_some_and(|b| b.blake3 == hash) {
            match std::fs::remove_file(&pending_path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            return Ok(ProposeOutcome::Unchanged);
        }
        let entry = PendingBaseline {
            key: key.clone(),
            blake3: hash,
            width: img.width(),
            height: img.height(),
            replaces: current.map(|b| b.blake3.clone()),
            proposed_at: chrono::Utc::now(),
        };
        let json = serde_json::to_string_pretty(&entry)?;
        crate::fsutil::write_atomic(&pending_path, json.as_bytes())?;
        Ok(if current.is_some() {
            ProposeOutcome::Changed
        } else {
            ProposeOutcome::New
        })
    }

    /// Drops the pending candidate for `key`, if any. Returns whether one existed.
    pub fn discard_pending(&self, branch: &str, key: &BaselineKey) -> Result<bool, BaselineError> {
        key.validate()?;
        let path = self.pending_dir(branch)?.join(format!("{}.json", key.id()));
        match std::fs::remove_file(path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    /// Candidates awaiting review on `branch`, sorted by key label.
    pub fn list_pending(&self, branch: &str) -> Result<Vec<PendingBaseline>, BaselineError> {
        let dir = self.pending_dir(branch)?;
        let rd = match std::fs::read_dir(&dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        for entry in rd {
            let path = entry?.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            out.push(serde_json::from_str::<PendingBaseline>(
                &std::fs::read_to_string(path)?,
            )?);
        }
        out.sort_by_key(|p| p.key.label());
        Ok(out)
    }

    fn take_pending(
        &self,
        branch: &str,
        key: &BaselineKey,
    ) -> Result<(PendingBaseline, PathBuf), BaselineError> {
        key.validate()?;
        let path = self.pending_dir(branch)?.join(format!("{}.json", key.id()));
        match std::fs::read_to_string(&path) {
            Ok(s) => Ok((serde_json::from_str(&s)?, path)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Err(BaselineError::NotPending(key.label(), branch.to_string()))
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Promotes the pending candidate for `key` to the branch baseline. The image object is
    /// verified to exist and hash correctly before the manifest changes.
    pub fn accept(&self, branch: &str, key: &BaselineKey) -> Result<StoredBaseline, BaselineError> {
        let (pending, path) = self.take_pending(branch, key)?;
        // Refuse to point the manifest at a missing or corrupt object.
        self.load_image(&pending.blake3)?;
        let mut m = self.read_manifest(branch)?;
        let stored = StoredBaseline {
            key: pending.key,
            blake3: pending.blake3,
            width: pending.width,
            height: pending.height,
            accepted_at: chrono::Utc::now(),
        };
        m.entries.insert(key.id(), stored.clone());
        self.write_manifest(branch, &m)?;
        std::fs::remove_file(path)?;
        Ok(stored)
    }

    /// Discards the pending candidate for `key`. The baseline, if any, is untouched.
    pub fn reject(
        &self,
        branch: &str,
        key: &BaselineKey,
    ) -> Result<PendingBaseline, BaselineError> {
        let (pending, path) = self.take_pending(branch, key)?;
        std::fs::remove_file(path)?;
        Ok(pending)
    }

    /// Accepts every pending candidate on `branch`; returns how many were accepted.
    pub fn accept_all(&self, branch: &str) -> Result<usize, BaselineError> {
        let pending = self.list_pending(branch)?;
        for p in &pending {
            self.accept(branch, &p.key)?;
        }
        Ok(pending.len())
    }

    /// Deletes image objects not referenced by any branch manifest or pending entry. Returns
    /// the number of objects removed.
    pub fn gc(&self) -> Result<usize, BaselineError> {
        let mut live = std::collections::HashSet::new();
        let branches = self.root.join("branches");
        if let Ok(rd) = std::fs::read_dir(&branches) {
            for e in rd {
                let mp = e?.path().join("manifest.json");
                if let Ok(s) = std::fs::read_to_string(&mp) {
                    let m: BranchManifest = serde_json::from_str(&s)?;
                    live.extend(m.entries.into_values().map(|b| b.blake3));
                }
            }
        }
        if let Ok(rd) = std::fs::read_dir(self.root.join("pending")) {
            for d in rd {
                for f in std::fs::read_dir(d?.path())? {
                    let p = f?.path();
                    if p.extension().and_then(|e| e.to_str()) == Some("json") {
                        let pb: PendingBaseline =
                            serde_json::from_str(&std::fs::read_to_string(&p)?)?;
                        live.insert(pb.blake3);
                    }
                }
            }
        }
        let mut removed = 0;
        let objects = self.root.join("objects");
        if let Ok(rd) = std::fs::read_dir(&objects) {
            for shard in rd {
                for f in std::fs::read_dir(shard?.path())? {
                    let p = f?.path();
                    let stem = p
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_string();
                    if p.extension().and_then(|e| e.to_str()) == Some("png")
                        && !live.contains(&stem)
                    {
                        std::fs::remove_file(&p)?;
                        removed += 1;
                    }
                }
            }
        }
        Ok(removed)
    }
}
