//! Install the latest (or a named) webfold release.
//!
//! Releases come from a [`ReleaseSource`]: the real one shells out to `gh`, whose credentials already
//! cover the private repository; tests use a directory. The archive is installed only when the
//! release carries a `SHA256SUMS` asset and the archive's SHA-256 matches it. A release without
//! checksums is refused, not installed with a warning.

use crate::{jsonterm, Error, Result};
use apeiron::crypto::sha256::sha256;
use semver::Version;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use wirefold::codec::syntax::{Atom, SyntaxTerm};

/// Binaries that must be in the archive.
pub const REQUIRED: [&str; 2] = ["webfold", "webfold-mcp"];
/// Binaries installed when present.
pub const OPTIONAL: [&str; 2] = ["flaresolverr", "webfold-scanner"];

/// Where releases come from.
pub trait ReleaseSource {
    /// Tags of published, non-draft, non-prerelease releases.
    fn tags(&self) -> Result<Vec<String>>;
    /// Download the assets matching `patterns` for `tag` into `dest`.
    fn fetch(&self, tag: &str, patterns: &[String], dest: &Path) -> Result<()>;
}

/// The real source: the `gh` CLI.
pub struct GhCli {
    /// The `gh` executable.
    pub gh: PathBuf,
    /// `owner/name`.
    pub repo: String,
}

impl ReleaseSource for GhCli {
    fn tags(&self) -> Result<Vec<String>> {
        let out = Command::new(&self.gh)
            .args([
                "release",
                "list",
                "--repo",
                &self.repo,
                "--limit",
                "100",
                "--json",
                "tagName,isPrerelease,isDraft",
            ])
            .output()
            .map_err(|e| Error::io(format!("run {} release list", self.gh.display()), &e))?;
        if !out.status.success() {
            return Err(Error::new(
                format!("gh release list --repo {}", self.repo),
                String::from_utf8_lossy(&out.stderr).trim(),
            ));
        }
        let doc = jsonterm::parse(&String::from_utf8_lossy(&out.stdout))?;
        let SyntaxTerm::Fourth(items) = doc else {
            return Err(Error::new("gh release list", "expected a JSON array"));
        };
        Ok(items
            .iter()
            .filter(|r| {
                !is_true(jsonterm::get(r, "isPrerelease")) && !is_true(jsonterm::get(r, "isDraft"))
            })
            .filter_map(|r| {
                jsonterm::get(r, "tagName")
                    .and_then(jsonterm::as_str)
                    .map(str::to_string)
            })
            .collect())
    }

    fn fetch(&self, tag: &str, patterns: &[String], dest: &Path) -> Result<()> {
        let mut cmd = Command::new(&self.gh);
        cmd.args(["release", "download", tag, "--repo", &self.repo, "--dir"])
            .arg(dest);
        for p in patterns {
            cmd.args(["--pattern", p]);
        }
        let out = cmd
            .output()
            .map_err(|e| Error::io(format!("run {} release download", self.gh.display()), &e))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(Error::new(
                format!("gh release download {tag} --repo {}", self.repo),
                String::from_utf8_lossy(&out.stderr).trim(),
            ))
        }
    }
}

/// A release already downloaded into a directory (the archive and `SHA256SUMS`, as `gh release
/// download` leaves them). Used for offline installs and to verify a staged release before it is
/// published. The checksum rule applies exactly as for a remote release.
pub struct DirSource {
    /// The release tag the directory holds, for example `v0.2.0`.
    pub tag: String,
    /// The directory.
    pub dir: PathBuf,
}

impl ReleaseSource for DirSource {
    fn tags(&self) -> Result<Vec<String>> {
        Ok(vec![self.tag.clone()])
    }

    fn fetch(&self, tag: &str, patterns: &[String], dest: &Path) -> Result<()> {
        if tag != self.tag {
            return Err(Error::new(
                "select release",
                format!("{} holds {}, not {tag}", self.dir.display(), self.tag),
            ));
        }
        let mut copied = 0;
        for p in patterns {
            let from = self.dir.join(p);
            if from.is_file() {
                fs::copy(&from, dest.join(p))
                    .map_err(|e| Error::io(format!("copy {}", from.display()), &e))?;
                copied += 1;
            }
        }
        if copied == 0 {
            return Err(Error::new(
                "select release",
                format!("none of {patterns:?} found in {}", self.dir.display()),
            ));
        }
        Ok(())
    }
}

fn is_true(t: Option<&SyntaxTerm>) -> bool {
    matches!(t, Some(SyntaxTerm::B(Atom::Bool(true))))
}

/// The highest stable semver among `tags` (a leading `v` is accepted). Pre-releases and tags that
/// are not semver are ignored.
#[must_use]
pub fn latest(tags: &[String]) -> Option<(Version, String)> {
    tags.iter()
        .filter_map(|t| {
            let v = Version::parse(t.strip_prefix('v').unwrap_or(t)).ok()?;
            v.pre.is_empty().then(|| (v, t.clone()))
        })
        .max_by(|a, b| a.0.cmp(&b.0))
}

/// The archive name for a tag, architecture and libc flavour.
#[must_use]
pub fn asset_name(tag: &str, arch: &str, libc: &str) -> String {
    format!("webfold-{tag}-{arch}-unknown-linux-{libc}.tar.gz")
}

/// Parse `sha256sum` output (`<hex>  <name>` or `<hex> *<name>`).
#[must_use]
pub fn parse_sums(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let (h, rest) = l.trim().split_once(char::is_whitespace)?;
            let name = rest.trim_start().trim_start_matches('*');
            (h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()) && !name.is_empty())
                .then(|| (h.to_ascii_lowercase(), name.to_string()))
        })
        .collect()
}

/// Lowercase hex of a digest.
#[must_use]
pub fn hex(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Check `archive` against the checksum listed for `asset` in `sums`.
pub fn verify(archive: &Path, asset: &str, sums: &str) -> Result<()> {
    let want = parse_sums(sums)
        .into_iter()
        .find(|(_, n)| n == asset)
        .map(|(h, _)| h)
        .ok_or_else(|| {
            Error::new(
                "verify checksum",
                format!("SHA256SUMS has no entry for {asset}"),
            )
        })?;
    let bytes =
        fs::read(archive).map_err(|e| Error::io(format!("read {}", archive.display()), &e))?;
    let got = hex(&sha256(&bytes));
    if got == want {
        Ok(())
    } else {
        Err(Error::new(
            "verify checksum",
            format!("{asset}: expected {want}, got {got}; refusing to install"),
        ))
    }
}

/// What to install and where.
pub struct Options {
    /// A tag such as `v0.2.0`; `None` selects the latest stable semver.
    pub version: Option<String>,
    /// Destination directory.
    pub bin_dir: PathBuf,
    /// Architecture, normally `std::env::consts::ARCH`.
    pub arch: String,
    /// `gnu` or `musl`.
    pub libc: String,
    /// Resolve and download but install nothing.
    pub dry_run: bool,
}

/// The outcome of an install.
#[derive(Debug)]
pub struct Installed {
    /// The tag installed.
    pub tag: String,
    /// Files written (or that would be, for a dry run).
    pub files: Vec<PathBuf>,
}

/// Give `path` the executable bit. Unix needs mode 0o755; Windows has no executable bit, so a
/// freshly copied file is already runnable there and this does nothing.
#[cfg(unix)]
fn set_executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn set_executable(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn find_files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(root) else { return };
    for e in rd.flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => find_files(&p, out),
            Ok(t) if t.is_file() => out.push(p),
            _ => {}
        }
    }
}

/// The version a binary reports from `--version` (`webfold v0.2.0` gives `0.2.0`).
pub fn reported_version(bin: &Path) -> Result<String> {
    let out = Command::new(bin)
        .arg("--version")
        .output()
        .map_err(|e| Error::io(format!("run {} --version", bin.display()), &e))?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.split_whitespace()
        .last()
        .map(|v| v.trim_start_matches('v').to_string())
        .filter(|v| Version::parse(v).is_ok())
        .ok_or_else(|| {
            Error::new(
                format!("{} --version", bin.display()),
                format!("no version in {text:?}"),
            )
        })
}

/// Install a release. See the module documentation for the checksum rule.
pub fn install(src: &dyn ReleaseSource, opts: &Options) -> Result<Installed> {
    let tag = match &opts.version {
        Some(v) if v.starts_with('v') => v.clone(),
        Some(v) => format!("v{v}"),
        None => latest(&src.tags()?)
            .map(|(_, t)| t)
            .ok_or_else(|| Error::new("select release", "no stable semver release found"))?,
    };
    let asset = asset_name(&tag, &opts.arch, &opts.libc);

    fs::create_dir_all(&opts.bin_dir)
        .map_err(|e| Error::io(format!("create {}", opts.bin_dir.display()), &e))?;
    let staging = Staging(
        opts.bin_dir
            .join(format!(".wizard-staging-{}", std::process::id())),
    );
    fs::create_dir_all(&staging.0)
        .map_err(|e| Error::io(format!("create {}", staging.0.display()), &e))?;

    src.fetch(&tag, &[asset.clone(), "SHA256SUMS".to_string()], &staging.0)?;
    let sums = fs::read_to_string(staging.0.join("SHA256SUMS")).map_err(|_| {
        Error::new(
            "verify checksum",
            format!(
                "release {tag} has no SHA256SUMS asset; refusing to install unverified binaries"
            ),
        )
    })?;
    let archive = staging.0.join(&asset);
    verify(&archive, &asset, &sums)?;

    let extract = staging.0.join("extract");
    fs::create_dir_all(&extract)
        .map_err(|e| Error::io(format!("create {}", extract.display()), &e))?;
    let status = Command::new("tar")
        .arg("-xzf")
        .arg(&archive)
        .arg("-C")
        .arg(&extract)
        .status()
        .map_err(|e| Error::io("run tar", &e))?;
    if !status.success() {
        return Err(Error::new("extract", format!("tar exited with {status}")));
    }

    let mut all = Vec::new();
    find_files(&extract, &mut all);
    let pick = |name: &str| {
        all.iter()
            .find(|p| p.file_name().is_some_and(|f| f == name))
            .cloned()
    };
    let mut chosen = Vec::new();
    for name in REQUIRED {
        chosen.push((
            name,
            pick(name).ok_or_else(|| Error::new("extract", format!("{asset} has no {name}")))?,
        ));
    }
    for name in OPTIONAL {
        if let Some(p) = pick(name) {
            chosen.push((name, p));
        }
    }

    let files: Vec<PathBuf> = chosen.iter().map(|(n, _)| opts.bin_dir.join(n)).collect();
    if opts.dry_run {
        return Ok(Installed { tag, files });
    }
    for (name, from) in &chosen {
        let dest = opts.bin_dir.join(name);
        let new = opts.bin_dir.join(format!(".{name}.wizard-new"));
        fs::copy(from, &new).map_err(|e| Error::io(format!("copy {name}"), &e))?;
        set_executable(&new).map_err(|e| Error::io(format!("chmod {}", new.display()), &e))?;
        if dest.exists() {
            let prev = opts.bin_dir.join(format!("{name}.prev"));
            let _ = fs::remove_file(&prev);
            fs::rename(&dest, &prev).map_err(|e| Error::io(format!("keep previous {name}"), &e))?;
        }
        fs::rename(&new, &dest).map_err(|e| Error::io(format!("install {name}"), &e))?;
    }

    let want = tag.trim_start_matches('v');
    let got = reported_version(&opts.bin_dir.join("webfold"))?;
    if got != want {
        return Err(Error::new(
            "verify install",
            format!("webfold reports {got} but the release is {tag}; the previous binaries are kept as *.prev"),
        ));
    }
    Ok(Installed { tag, files })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn tags(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn latest_picks_highest_stable_and_ignores_the_rest() {
        let (v, t) = latest(&tags(&[
            "v0.1.0",
            "v0.10.0",
            "v0.9.9",
            "v1.0.0-rc.1",
            "nightly",
            "release-2",
        ]))
        .unwrap();
        assert_eq!(
            (v.to_string(), t.as_str()),
            ("0.10.0".to_string(), "v0.10.0")
        );
        assert!(latest(&tags(&["nightly", "v1.0.0-beta"])).is_none());
    }

    proptest! {
        #[test]
        fn latest_is_never_below_any_stable_input(parts in proptest::collection::vec((0u64..30, 0u64..30, 0u64..30), 1..12)) {
            let ts: Vec<String> = parts.iter().map(|(a, b, c)| format!("v{a}.{b}.{c}")).collect();
            let (best, _) = latest(&ts).unwrap();
            for t in &ts {
                prop_assert!(Version::parse(&t[1..]).unwrap() <= best);
            }
        }
    }

    #[test]
    fn sums_parse_both_separators_and_reject_junk() {
        let h = "a".repeat(64);
        let s = format!(
            "{h}  one.tgz\n{h} *two.tgz\nnothex  three.tgz\n{}  \n",
            "b".repeat(64)
        );
        let got = parse_sums(&s);
        assert_eq!(
            got.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(),
            ["one.tgz", "two.tgz"]
        );
    }

    #[test]
    fn hex_is_lowercase_64() {
        assert_eq!(
            hex(&sha256(b"abc")),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
