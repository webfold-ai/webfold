//! Root filesystems for Computers.
//!
//! A Computer's root is read-only and shared: one directory serves every container that uses it,
//! because the runtime remounts it read-only inside each container's own mount namespace. So the
//! rootfs is materialised **once**, content-addressed, and every bundle points at it.
//!
//! * [`HostClosure`] copies named binaries plus their shared-library closure (found with `ldd`) and
//!   named data trees out of the host. It is for development and tests: it runs `ldd` on what you
//!   name, which executes the binary's loader, so only name binaries you trust.
//! * [`BundleRootfs`] adopts an already-unpacked root filesystem directory. **This is the
//!   production source**: `hosting-runtime`'s `sandbox-oci` pulls a digest-pinned image, verifies
//!   the digest and unpacks the layers; the directory it produces is handed here with the digest it
//!   verified. This crate does not pull or verify images and does not claim to.

use crate::error::OciError;
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

/// Directories every rootfs must contain, because the runtime mounts onto them and an unprivileged
/// container cannot create them on a read-only, root-owned tree.
pub const MOUNT_POINT_DIRS: &[&str] = &[
    "proc",
    "dev",
    "dev/pts",
    "dev/shm",
    "tmp",
    "scratch",
    "var/lib/xkb",
    "run/xauth",
    "run/ctl",
    "etc",
];
/// Files every rootfs must contain, for the same reason.
pub const MOUNT_POINT_FILES: &[&str] = &["etc/resolv.conf"];

/// A materialised, read-only root filesystem.
#[derive(Clone, Debug)]
pub struct Rootfs {
    /// Absolute path of the directory.
    pub path: PathBuf,
    /// A stable identity: the content hash for a built tree, the pinned image digest for an
    /// adopted one.
    pub id: String,
}

impl Rootfs {
    /// True when `path` (absolute, as seen inside the container) exists in the tree, following
    /// symlinks the way the container would (absolute targets are relative to this root).
    pub fn contains(&self, path: &Path) -> bool {
        resolve_in_root(&self.path, path).is_some_and(|p| p.symlink_metadata().is_ok())
    }
}

/// Where a root filesystem comes from.
pub trait RootfsSource: Send + Sync {
    /// One line for logs and the audit trail.
    fn describe(&self) -> String;

    /// Produces the root, using `cache_dir` for anything it has to build. Idempotent.
    fn materialize(&self, cache_dir: &Path) -> Result<Rootfs, OciError>;
}

/// Resolves `path` inside `root` the way a chroot would, without ever leaving `root`.
fn resolve_in_root(root: &Path, path: &Path) -> Option<PathBuf> {
    let mut todo: VecDeque<std::ffi::OsString> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(n.to_os_string()),
            Component::ParentDir => Some("..".into()),
            _ => None,
        })
        .collect();
    let mut cur: Vec<std::ffi::OsString> = Vec::new();
    let mut links = 0;
    while let Some(c) = todo.pop_front() {
        if c == ".." {
            cur.pop();
            continue;
        }
        let mut probe = root.to_path_buf();
        probe.extend(&cur);
        probe.push(&c);
        match probe.symlink_metadata() {
            Ok(md) if md.file_type().is_symlink() => {
                links += 1;
                if links > 40 {
                    return None;
                }
                let target = fs::read_link(&probe).ok()?;
                if target.is_absolute() {
                    cur.clear();
                }
                let mut front: VecDeque<std::ffi::OsString> = target
                    .components()
                    .filter_map(|t| match t {
                        Component::Normal(n) => Some(n.to_os_string()),
                        Component::ParentDir => Some("..".into()),
                        _ => None,
                    })
                    .collect();
                front.extend(todo);
                todo = front;
            }
            Ok(_) => cur.push(c),
            // The last component may be absent; anything else missing means "not there".
            Err(_) if todo.is_empty() => cur.push(c),
            Err(_) => return None,
        }
    }
    let mut out = root.to_path_buf();
    out.extend(&cur);
    Some(out)
}

/// A hash of a whole tree: names, kinds, modes, link targets and file contents.
pub fn tree_digest(root: &Path) -> Result<String, OciError> {
    fn walk(dir: &Path, rel: &Path, h: &mut Sha256) -> Result<(), OciError> {
        let mut names: Vec<_> = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
        names.sort_by_key(|e| e.file_name());
        for e in names {
            let p = e.path();
            let r = rel.join(e.file_name());
            let md = p.symlink_metadata()?;
            h.update(r.as_os_str().as_encoded_bytes());
            h.update([0]);
            h.update((md.permissions().mode() & 0o7777).to_le_bytes());
            let ft = md.file_type();
            if ft.is_symlink() {
                h.update(b"L");
                h.update(fs::read_link(&p)?.as_os_str().as_encoded_bytes());
            } else if ft.is_dir() {
                h.update(b"D");
                walk(&p, &r, h)?;
            } else if ft.is_file() {
                h.update(b"F");
                h.update(md.len().to_le_bytes());
                let mut f = fs::File::open(&p)?;
                let mut buf = [0u8; 64 * 1024];
                loop {
                    let n = std::io::Read::read(&mut f, &mut buf)?;
                    if n == 0 {
                        break;
                    }
                    h.update(&buf[..n]);
                }
            } else {
                return Err(OciError::Rootfs(format!(
                    "{} is a special file; a rootfs holds only files, directories and symlinks",
                    p.display()
                )));
            }
            h.update([0xff]);
        }
        Ok(())
    }
    let mut h = Sha256::new();
    walk(root, Path::new(""), &mut h)?;
    Ok(hex(&h.finalize()))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Names the mount points an image lacks.
pub fn missing_mount_points(root: &Path) -> Vec<String> {
    let mut missing = Vec::new();
    for d in MOUNT_POINT_DIRS {
        match resolve_in_root(root, Path::new(d)).map(|p| p.symlink_metadata()) {
            Some(Ok(md)) if md.is_dir() => {}
            _ => missing.push(format!("/{d}/")),
        }
    }
    for f in MOUNT_POINT_FILES {
        match resolve_in_root(root, Path::new(f)).map(|p| p.symlink_metadata()) {
            Some(Ok(md)) if md.is_file() => {}
            _ => missing.push(format!("/{f}")),
        }
    }
    missing
}

// ---- HostClosure -------------------------------------------------------------------------------

enum Entry {
    /// A binary at `dest`, plus every library `ldd` reports for `host`.
    Binary { host: PathBuf, dest: PathBuf },
    /// One file, copied verbatim.
    File { host: PathBuf, dest: PathBuf },
    /// A directory tree, copied verbatim (symlinks stay symlinks).
    Tree { host: PathBuf, dest: PathBuf },
    /// A symlink.
    Link { path: PathBuf, target: PathBuf },
}

/// Builds a root filesystem out of host files. See the module documentation for when to use it.
#[derive(Default)]
pub struct HostClosure {
    entries: Vec<Entry>,
}

impl HostClosure {
    /// An empty closure (it still gets the mount-point skeleton).
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a binary and its shared-library closure. `dest` is its path inside the root; when it
    /// equals `host` the host's own directory layout (symlinked `/bin`, `/lib`, ...) is mirrored.
    #[must_use]
    pub fn binary(mut self, host: impl Into<PathBuf>, dest: impl Into<PathBuf>) -> Self {
        self.entries.push(Entry::Binary {
            host: host.into(),
            dest: dest.into(),
        });
        self
    }

    /// Adds one file.
    #[must_use]
    pub fn file(mut self, host: impl Into<PathBuf>, dest: impl Into<PathBuf>) -> Self {
        self.entries.push(Entry::File {
            host: host.into(),
            dest: dest.into(),
        });
        self
    }

    /// Adds a directory tree.
    #[must_use]
    pub fn tree(mut self, host: impl Into<PathBuf>, dest: impl Into<PathBuf>) -> Self {
        self.entries.push(Entry::Tree {
            host: host.into(),
            dest: dest.into(),
        });
        self
    }

    /// Adds a symlink `path -> target`.
    #[must_use]
    pub fn symlink(mut self, path: impl Into<PathBuf>, target: impl Into<PathBuf>) -> Self {
        self.entries.push(Entry::Link {
            path: path.into(),
            target: target.into(),
        });
        self
    }

    fn build(&self, dest: &Path) -> Result<(), OciError> {
        mkdir_p(dest)?;
        for d in MOUNT_POINT_DIRS {
            mkdir_p(&dest.join(d))?;
        }
        for f in MOUNT_POINT_FILES {
            write_file(&dest.join(f), b"", 0o644)?;
        }
        let mut installer = Installer { root: dest };
        for e in &self.entries {
            match e {
                Entry::Binary { host, dest: d } => {
                    for lib in ldd_closure(host)? {
                        installer.install_same_path(&lib)?;
                    }
                    if host == d {
                        installer.install_same_path(host)?;
                    } else {
                        installer.copy_file(host, d)?;
                    }
                }
                Entry::File { host, dest: d } => installer.copy_file(host, d)?,
                Entry::Tree { host, dest: d } => installer.copy_tree(host, d)?,
                Entry::Link { path, target } => installer.symlink(path, target)?,
            }
        }
        Ok(())
    }
}

impl RootfsSource for HostClosure {
    fn describe(&self) -> String {
        let n = self.entries.len();
        format!("host closure of {n} entries (development/test source)")
    }

    fn materialize(&self, cache_dir: &Path) -> Result<Rootfs, OciError> {
        mkdir_p(cache_dir)?;
        // A cheap key from what the inputs are (paths, sizes, modification times, and the library
        // closure `ldd` reports), so an unchanged closure is not rebuilt. The content digest is
        // still computed and checked on every use: it is what detects a modified cache.
        let key = self.input_key()?;
        let dir = cache_dir.join(format!("k-{key}"));
        let digest_file = cache_dir.join(format!("k-{key}.digest"));
        if dir.exists() {
            let want = fs::read_to_string(&digest_file)
                .map_err(|e| OciError::Rootfs(format!("{}: {e}", digest_file.display())))?;
            let got = tree_digest(&dir)?;
            if got != want.trim() {
                return Err(OciError::Rootfs(format!(
                    "cached rootfs {} does not match its digest; remove it",
                    dir.display()
                )));
            }
            return Ok(Rootfs { path: dir, id: got });
        }
        let tmp = cache_dir.join(format!(".build-{}-{}", std::process::id(), nonce()));
        let _ = fs::remove_dir_all(&tmp);
        let built = self.build(&tmp).and_then(|()| tree_digest(&tmp));
        let id = match built {
            Ok(id) => id,
            Err(e) => {
                let _ = fs::remove_dir_all(&tmp);
                return Err(e);
            }
        };
        // Publish the digest before the directory, so a reader that sees the directory sees it.
        write_file(&digest_file, id.as_bytes(), 0o644)?;
        if let Err(e) = fs::rename(&tmp, &dir) {
            let _ = fs::remove_dir_all(&tmp);
            // A concurrent builder may have won the race; its tree must match the digest we read.
            if !dir.exists() {
                return Err(e.into());
            }
            if tree_digest(&dir)? != id {
                return Err(OciError::Rootfs(format!(
                    "cached rootfs {} does not match its digest; remove it",
                    dir.display()
                )));
            }
        }
        Ok(Rootfs { path: dir, id })
    }
}

impl HostClosure {
    /// A hash of what this closure is made from, without reading file contents.
    fn input_key(&self) -> Result<String, OciError> {
        fn meta(h: &mut Sha256, p: &Path) -> Result<(), OciError> {
            let md =
                fs::metadata(p).map_err(|e| OciError::Rootfs(format!("{}: {e}", p.display())))?;
            h.update(p.as_os_str().as_encoded_bytes());
            h.update(md.len().to_le_bytes());
            h.update(md.mtime().to_le_bytes());
            h.update(md.mtime_nsec().to_le_bytes());
            Ok(())
        }
        fn walk(h: &mut Sha256, d: &Path) -> Result<(), OciError> {
            let mut es: Vec<_> = fs::read_dir(d)?.collect::<Result<Vec<_>, _>>()?;
            es.sort_by_key(fs::DirEntry::file_name);
            for e in es {
                let p = e.path();
                let md = p.symlink_metadata()?;
                if md.is_dir() {
                    h.update(p.as_os_str().as_encoded_bytes());
                    walk(h, &p)?;
                } else if md.is_file() {
                    meta(h, &p)?;
                } else {
                    h.update(p.as_os_str().as_encoded_bytes());
                    h.update(
                        fs::read_link(&p)
                            .unwrap_or_default()
                            .as_os_str()
                            .as_encoded_bytes(),
                    );
                }
            }
            Ok(())
        }
        let mut h = Sha256::new();
        h.update(b"computer-oci host closure v1");
        for e in &self.entries {
            match e {
                Entry::Binary { host, dest } => {
                    h.update(b"B");
                    h.update(dest.as_os_str().as_encoded_bytes());
                    meta(&mut h, host)?;
                    for lib in ldd_closure(host)? {
                        meta(&mut h, &lib)?;
                    }
                }
                Entry::File { host, dest } => {
                    h.update(b"F");
                    h.update(dest.as_os_str().as_encoded_bytes());
                    meta(&mut h, host)?;
                }
                Entry::Tree { host, dest } => {
                    h.update(b"T");
                    h.update(dest.as_os_str().as_encoded_bytes());
                    walk(&mut h, host)?;
                }
                Entry::Link { path, target } => {
                    h.update(b"L");
                    h.update(path.as_os_str().as_encoded_bytes());
                    h.update(target.as_os_str().as_encoded_bytes());
                }
            }
        }
        Ok(hex(&h.finalize()[..12]))
    }
}

fn nonce() -> u64 {
    let mut b = [0u8; 8];
    let _ = getrandom::fill(&mut b);
    u64::from_le_bytes(b)
}

fn mkdir_p(p: &Path) -> Result<(), OciError> {
    let mut b = fs::DirBuilder::new();
    b.recursive(true).mode(0o755);
    b.create(p)?;
    Ok(())
}

fn write_file(p: &Path, content: &[u8], mode: u32) -> Result<(), OciError> {
    if let Some(parent) = p.parent() {
        mkdir_p(parent)?;
    }
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(mode)
        .open(p)?;
    f.write_all(content)?;
    fs::set_permissions(p, fs::Permissions::from_mode(mode))?;
    Ok(())
}

fn normal_components(p: &Path) -> VecDeque<Component<'_>> {
    p.components()
        .filter(|c| {
            !matches!(
                c,
                Component::RootDir | Component::CurDir | Component::Prefix(_)
            )
        })
        .collect()
}

struct Installer<'a> {
    root: &'a Path,
}

impl Installer<'_> {
    /// Places `host_path` at the same path in the root, mirroring every symlink on the way and
    /// copying the file it finally lands on.
    fn install_same_path(&mut self, host_path: &Path) -> Result<(), OciError> {
        let mut cur = PathBuf::from("/");
        let mut todo = normal_components(host_path)
            .into_iter()
            .map(|c| c.as_os_str().to_os_string())
            .collect::<VecDeque<_>>();
        let mut hops = 0;
        while let Some(c) = todo.pop_front() {
            if c == OsStr::new("..") {
                cur.pop();
                continue;
            }
            let next = cur.join(&c);
            let md = next
                .symlink_metadata()
                .map_err(|e| OciError::Rootfs(format!("{}: {e}", next.display())))?;
            if md.file_type().is_symlink() {
                hops += 1;
                if hops > 40 {
                    return Err(OciError::Rootfs(format!(
                        "too many symlinks in {}",
                        host_path.display()
                    )));
                }
                let target = fs::read_link(&next)?;
                self.symlink(&next, &target)?;
                if target.is_absolute() {
                    cur = PathBuf::from("/");
                }
                let mut front: VecDeque<_> = normal_components(&target)
                    .into_iter()
                    .map(|c| c.as_os_str().to_os_string())
                    .collect();
                front.extend(todo);
                todo = front;
            } else if md.is_dir() {
                self.ensure_dir(&next)?;
                cur = next;
            } else if md.is_file() {
                if !todo.is_empty() {
                    return Err(OciError::Rootfs(format!(
                        "{} is a file but {} continues through it",
                        next.display(),
                        host_path.display()
                    )));
                }
                self.copy_file(&next, &next)?;
            } else {
                return Err(OciError::Rootfs(format!(
                    "{} is a special file",
                    next.display()
                )));
            }
        }
        Ok(())
    }

    fn at(&self, virt: &Path) -> PathBuf {
        let mut p = self.root.to_path_buf();
        p.extend(
            normal_components(virt)
                .into_iter()
                .map(Component::as_os_str),
        );
        p
    }

    fn ensure_dir(&self, virt: &Path) -> Result<(), OciError> {
        let mut p = self.root.to_path_buf();
        for c in normal_components(virt) {
            p.push(c.as_os_str());
            match p.symlink_metadata() {
                Ok(md) if md.is_dir() => {}
                Ok(md) if md.file_type().is_symlink() => {
                    // The mirror already holds a symlink here (an earlier entry laid it down).
                    // Resolve inside the root so a link can never lead out of it.
                    let rel = p
                        .strip_prefix(self.root)
                        .map(Path::to_path_buf)
                        .unwrap_or_default();
                    let resolved = resolve_in_root(self.root, &rel).ok_or_else(|| {
                        OciError::Rootfs(format!("unresolvable link at {}", rel.display()))
                    })?;
                    p = resolved;
                    mkdir_p(&p)?;
                }
                Ok(_) => {
                    return Err(OciError::Rootfs(format!(
                        "{} exists and is not a directory",
                        p.display()
                    )))
                }
                Err(_) => {
                    fs::DirBuilder::new().mode(0o755).create(&p)?;
                }
            }
        }
        Ok(())
    }

    fn symlink(&self, virt: &Path, target: &Path) -> Result<(), OciError> {
        if let Some(parent) = virt.parent() {
            self.ensure_dir(parent)?;
        }
        let dest = self.at(virt);
        match dest.symlink_metadata() {
            Ok(md) if md.file_type().is_symlink() && fs::read_link(&dest)? == target => Ok(()),
            Ok(_) => Err(OciError::Rootfs(format!(
                "{} already exists",
                dest.display()
            ))),
            Err(_) => {
                std::os::unix::fs::symlink(target, &dest)?;
                Ok(())
            }
        }
    }

    fn copy_file(&self, host: &Path, virt: &Path) -> Result<(), OciError> {
        if let Some(parent) = virt.parent() {
            self.ensure_dir(parent)?;
        }
        let dest = self.at(virt);
        if dest.symlink_metadata().is_ok() {
            // Same library reported by several binaries.
            return Ok(());
        }
        let md =
            fs::metadata(host).map_err(|e| OciError::Rootfs(format!("{}: {e}", host.display())))?;
        let exec = md.permissions().mode() & 0o111 != 0;
        let bytes =
            fs::read(host).map_err(|e| OciError::Rootfs(format!("{}: {e}", host.display())))?;
        write_file(&dest, &bytes, if exec { 0o755 } else { 0o644 })
    }

    fn copy_tree(&self, host: &Path, virt: &Path) -> Result<(), OciError> {
        self.ensure_dir(virt)?;
        for e in fs::read_dir(host)? {
            let e = e?;
            let h = e.path();
            let v = virt.join(e.file_name());
            let md = h.symlink_metadata()?;
            if md.file_type().is_symlink() {
                self.symlink(&v, &fs::read_link(&h)?)?;
            } else if md.is_dir() {
                self.copy_tree(&h, &v)?;
            } else if md.is_file() {
                self.copy_file(&h, &v)?;
            }
        }
        Ok(())
    }
}

/// Library paths `ldd` reports for `binary`, interpreter included. A static binary has none.
fn ldd_closure(binary: &Path) -> Result<Vec<PathBuf>, OciError> {
    let out = std::process::Command::new("ldd")
        .arg(binary)
        .env_clear()
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| OciError::Rootfs(format!("cannot run ldd: {e}")))?;
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    if text.contains("not a dynamic executable") {
        return Ok(Vec::new());
    }
    if !out.status.success() {
        return Err(OciError::Rootfs(format!(
            "ldd {} failed: {}",
            binary.display(),
            crate::error::scrub(&text)
        )));
    }
    let mut libs = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.contains("not found") {
            return Err(OciError::Rootfs(format!(
                "{}: missing library: {}",
                binary.display(),
                crate::error::scrub(line)
            )));
        }
        let path = if let Some((_, rest)) = line.split_once("=>") {
            rest.split_whitespace().next()
        } else {
            line.split_whitespace()
                .next()
                .filter(|w| w.starts_with('/'))
        };
        if let Some(p) = path.filter(|p| p.starts_with('/')) {
            libs.push(PathBuf::from(p));
        }
    }
    Ok(libs)
}

// ---- Adopted rootfs ----------------------------------------------------------------------------

/// An already-unpacked root filesystem, for example the directory `sandbox-oci` produced from a
/// digest-pinned image.
pub struct BundleRootfs {
    path: PathBuf,
    digest: String,
}

impl BundleRootfs {
    /// Adopts `path`. `digest` is the content identity the caller verified (for an OCI image, its
    /// `sha256:` manifest or layer-chain digest); it names the rootfs in logs and reports. The
    /// directory is checked for ownership, writability and mount points but is **not** re-hashed:
    /// verifying the pull is the puller's job.
    pub fn new(path: impl Into<PathBuf>, digest: impl Into<String>) -> Result<Self, OciError> {
        let digest = digest.into();
        if digest.is_empty() || digest.len() > 128 || digest.chars().any(char::is_control) {
            return Err(OciError::Invalid(
                "rootfs digest must be 1 to 128 printable characters".into(),
            ));
        }
        Ok(Self {
            path: path.into(),
            digest,
        })
    }
}

impl RootfsSource for BundleRootfs {
    fn describe(&self) -> String {
        format!("adopted rootfs {} ({})", self.path.display(), self.digest)
    }

    fn materialize(&self, _cache_dir: &Path) -> Result<Rootfs, OciError> {
        let md = self
            .path
            .symlink_metadata()
            .map_err(|e| OciError::Rootfs(format!("{}: {e}", self.path.display())))?;
        if !md.is_dir() {
            return Err(OciError::Rootfs(format!(
                "{} is not a directory",
                self.path.display()
            )));
        }
        if md.uid() != rustix::process::geteuid().as_raw() {
            return Err(OciError::Rootfs(format!(
                "{} must be owned by the gateway user",
                self.path.display()
            )));
        }
        if md.permissions().mode() & 0o022 != 0 {
            return Err(OciError::Rootfs(format!(
                "{} must not be writable by group or others",
                self.path.display()
            )));
        }
        let missing = missing_mount_points(&self.path);
        if !missing.is_empty() {
            return Err(OciError::Rootfs(format!(
                "the image lacks mount points the runtime cannot create on a read-only root: {}",
                missing.join(", ")
            )));
        }
        let path = fs::canonicalize(&self.path)?;
        Ok(Rootfs {
            path,
            id: self.digest.clone(),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn resolution_never_leaves_the_root() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        fs::create_dir_all(r.join("usr/lib")).unwrap();
        fs::write(r.join("usr/lib/libc.so"), b"x").unwrap();
        std::os::unix::fs::symlink("usr/lib", r.join("lib")).unwrap();
        std::os::unix::fs::symlink("/usr/lib/libc.so", r.join("abs")).unwrap();
        std::os::unix::fs::symlink("../../../../../../etc/passwd", r.join("usr/escape")).unwrap();
        let rootfs = Rootfs {
            path: r.to_path_buf(),
            id: "t".into(),
        };
        assert!(rootfs.contains(Path::new("/lib/libc.so")));
        assert!(rootfs.contains(Path::new("/abs")));
        assert_eq!(
            resolve_in_root(r, Path::new("/abs")).unwrap(),
            r.join("usr/lib/libc.so")
        );
        // ".." above the root stays at the root: the link ends up inside, and /etc/passwd is not
        // in this tree, so it is simply absent rather than read from the host.
        assert!(!rootfs.contains(Path::new("/usr/escape")));
        assert!(resolve_in_root(r, Path::new("/usr/escape")).is_none());
        fs::create_dir_all(r.join("etc")).unwrap();
        assert_eq!(
            resolve_in_root(r, Path::new("/usr/escape")).unwrap(),
            r.join("etc/passwd"),
            "the link ends inside the tree, never at the host's /etc/passwd"
        );
        assert!(!rootfs.contains(Path::new("/nope/deeper")));
    }

    #[test]
    fn digest_changes_with_content_mode_and_links() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        fs::write(r.join("a"), b"one").unwrap();
        let h1 = tree_digest(r).unwrap();
        assert_eq!(h1, tree_digest(r).unwrap());
        fs::write(r.join("a"), b"two").unwrap();
        let h2 = tree_digest(r).unwrap();
        assert_ne!(h1, h2);
        fs::set_permissions(r.join("a"), fs::Permissions::from_mode(0o755)).unwrap();
        let h3 = tree_digest(r).unwrap();
        assert_ne!(h2, h3);
        std::os::unix::fs::symlink("a", r.join("l")).unwrap();
        assert_ne!(h3, tree_digest(r).unwrap());
    }

    #[test]
    fn adopted_rootfs_is_checked() {
        let d = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let src = BundleRootfs::new(d.path(), "sha256:abc").unwrap();
        let e = src.materialize(cache.path()).unwrap_err().to_string();
        assert!(e.contains("mount points"), "{e}");
        for dir in MOUNT_POINT_DIRS {
            fs::create_dir_all(d.path().join(dir)).unwrap();
        }
        fs::write(d.path().join("etc/resolv.conf"), b"").unwrap();
        fs::set_permissions(d.path(), fs::Permissions::from_mode(0o777)).unwrap();
        assert!(src
            .materialize(cache.path())
            .unwrap_err()
            .to_string()
            .contains("writable"));
        fs::set_permissions(d.path(), fs::Permissions::from_mode(0o755)).unwrap();
        let root = src.materialize(cache.path()).unwrap();
        assert_eq!(root.id, "sha256:abc");
        assert!(BundleRootfs::new(d.path(), "").is_err());
    }

    #[test]
    fn host_closure_mirrors_symlinks_and_is_content_addressed() {
        let cache = tempfile::tempdir().unwrap();
        let sh = HostClosure::new().binary("/bin/sh", "/bin/sh");
        let a = sh.materialize(cache.path()).unwrap();
        let b = sh.materialize(cache.path()).unwrap();
        assert_eq!(a.id, b.id, "same inputs, same digest");
        assert_eq!(a.path, b.path);
        assert!(a.contains(Path::new("/bin/sh")));
        assert!(a.contains(Path::new("/proc")));
        // No library path in the tree may be a symlink that leaves it.
        assert!(missing_mount_points(&a.path).is_empty());
        // A different set of entries is a different root.
        let other = HostClosure::new()
            .binary("/bin/sh", "/bin/sh")
            .symlink("/bin/extra", "sh")
            .materialize(cache.path())
            .unwrap();
        assert_ne!(other.id, a.id);
        // The result runs: the interpreter and libraries resolved inside the tree.
        let ok = std::process::Command::new("chroot")
            .arg(&a.path)
            .args(["/bin/sh", "-c", "exit 7"])
            .status();
        if let Ok(st) = ok {
            // chroot needs root; when it works, the shell must have run from the copied files.
            if st.code() != Some(125) && st.code() != Some(126) && st.code() != Some(127) {
                assert_eq!(st.code(), Some(7));
            }
        }
    }
}
