//! Cryptographic release manifest & JUnit XML test report generator.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Escapes text for use in XML attribute values and character data. Control characters that
/// XML 1.0 forbids are dropped.
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestCase {
    pub name: String,
    pub classname: String,
    pub duration_seconds: f64,
    pub passed: bool,
    pub failure_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestSuite {
    pub name: String,
    pub tests: usize,
    pub failures: usize,
    pub duration_seconds: f64,
    pub test_cases: Vec<TestCase>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseCertificate {
    pub git_commit: String,
    pub timestamp: chrono::DateTime<chrono::Utc>,
    pub total_tests: usize,
    pub total_failures: usize,
    pub passed: bool,
    pub duration_seconds: f64,
    pub certificate_blake3: String,
    pub suites: Vec<TestSuite>,
}

impl ReleaseCertificate {
    pub fn build(git_commit: &str, suites: Vec<TestSuite>) -> Self {
        let total_tests: usize = suites.iter().map(|s| s.tests).sum();
        let total_failures: usize = suites.iter().map(|s| s.failures).sum();
        let duration_seconds: f64 = suites.iter().map(|s| s.duration_seconds).sum();
        let passed = total_failures == 0;
        let timestamp = chrono::Utc::now();

        let mut hasher = blake3::Hasher::new();
        hasher.update(git_commit.as_bytes());
        hasher.update(timestamp.to_rfc3339().as_bytes());
        hasher.update(&total_tests.to_le_bytes());
        hasher.update(&total_failures.to_le_bytes());

        let certificate_blake3 = hasher.finalize().to_hex().to_string();

        Self {
            git_commit: git_commit.to_string(),
            timestamp,
            total_tests,
            total_failures,
            passed,
            duration_seconds,
            certificate_blake3,
            suites,
        }
    }

    /// Emits standard JUnit XML for CI systems. All names and messages are XML-escaped.
    pub fn to_junit_xml(&self) -> String {
        let mut xml = String::new();
        xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        xml.push_str(&format!(
            "<testsuites tests=\"{}\" failures=\"{}\" time=\"{:.4}\">\n",
            self.total_tests, self.total_failures, self.duration_seconds
        ));

        for suite in &self.suites {
            xml.push_str(&format!(
                "  <testsuite name=\"{}\" tests=\"{}\" failures=\"{}\" time=\"{:.4}\">\n",
                xml_escape(&suite.name),
                suite.tests,
                suite.failures,
                suite.duration_seconds
            ));
            for tc in &suite.test_cases {
                xml.push_str(&format!(
                    "    <testcase name=\"{}\" classname=\"{}\" time=\"{:.4}\"",
                    xml_escape(&tc.name),
                    xml_escape(&tc.classname),
                    tc.duration_seconds
                ));
                if tc.passed {
                    xml.push_str(" />\n");
                } else {
                    xml.push_str(">\n");
                    xml.push_str(&format!(
                        "      <failure message=\"{}\">{}</failure>\n",
                        xml_escape(tc.failure_message.as_deref().unwrap_or("Test failed")),
                        xml_escape(tc.failure_message.as_deref().unwrap_or(""))
                    ));
                    xml.push_str("    </testcase>\n");
                }
            }
            xml.push_str("  </testsuite>\n");
        }

        xml.push_str("</testsuites>\n");
        xml
    }

    pub fn save_junit(&self, path: &Path) -> Result<()> {
        crate::fsutil::write_atomic(path, self.to_junit_xml().as_bytes())?;
        Ok(())
    }

    pub fn save_cert(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self)?;
        crate::fsutil::write_atomic(path, json.as_bytes())?;
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Evidence bundle manifest
// ---------------------------------------------------------------------------------------------

/// Name of the manifest file inside an evidence bundle directory.
pub const MANIFEST_FILE: &str = "manifest.json";

/// One file in an evidence bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    /// Path relative to the bundle directory, `/`-separated.
    pub path: String,
    pub bytes: u64,
    pub blake3: String,
}

/// A manifest of BLAKE3 hashes for every file in a directory. `root_blake3` commits to all
/// paths and hashes, so one value attests the whole bundle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceManifest {
    pub version: u32,
    pub root_blake3: String,
    pub entries: Vec<ManifestEntry>,
}

/// Result of [`EvidenceManifest::verify`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifyReport {
    /// Listed files whose content no longer matches.
    pub mismatched: Vec<String>,
    /// Listed files that no longer exist.
    pub missing: Vec<String>,
    /// Files present on disk but not listed.
    pub unlisted: Vec<String>,
    /// The manifest's own `root_blake3` does not match its entries.
    pub root_mismatch: bool,
}

impl VerifyReport {
    pub fn ok(&self) -> bool {
        self.mismatched.is_empty()
            && self.missing.is_empty()
            && self.unlisted.is_empty()
            && !self.root_mismatch
    }
}

fn root_hash(entries: &[ManifestEntry]) -> String {
    let mut h = blake3::Hasher::new();
    for e in entries {
        h.update(e.path.as_bytes());
        h.update(&[0]);
        h.update(e.blake3.as_bytes());
        h.update(b"\n");
    }
    h.finalize().to_hex().to_string()
}

fn list_files(dir: &Path) -> Result<Vec<String>> {
    let root = std::fs::symlink_metadata(dir)?;
    anyhow::ensure!(
        root.is_dir() && !root.file_type().is_symlink(),
        "unsafe evidence directory"
    );
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(dir)
        .follow_links(false)
        .sort_by_file_name()
    {
        let entry = entry?;
        anyhow::ensure!(
            !entry.file_type().is_symlink(),
            "symlink in evidence bundle"
        );
        if !entry.file_type().is_file() {
            anyhow::ensure!(
                entry.file_type().is_dir(),
                "non-regular entry in evidence bundle"
            );
            continue;
        }
        let rel = entry
            .path()
            .strip_prefix(dir)?
            .components()
            .map(|c| {
                c.as_os_str()
                    .to_str()
                    .ok_or_else(|| anyhow::anyhow!("non-UTF-8 evidence path"))
            })
            .collect::<Result<Vec<_>>>()?
            .join("/");
        crate::fsutil::validate_relative_path(&rel)?;
        // Atomic-write temp files are never evidence.
        if rel == MANIFEST_FILE || rel.contains(".tmp.") {
            continue;
        }
        out.push(rel);
    }
    out.sort();
    Ok(out)
}

fn hash_file(dir: &Path, relative: &str) -> Result<(u64, String)> {
    use std::io::Read;
    let mut file = crate::fsutil::open_regular_inside(dir, relative)?;
    let mut hasher = blake3::Hasher::new();
    let mut total = 0u64;
    let mut chunk = [0; 64 * 1024];
    loop {
        let n = file.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        total = total
            .checked_add(n as u64)
            .ok_or_else(|| anyhow::anyhow!("evidence size overflow"))?;
        hasher.update(&chunk[..n]);
    }
    Ok((total, hasher.finalize().to_hex().to_string()))
}

impl EvidenceManifest {
    /// Hashes every file under `dir` (except the manifest itself).
    pub fn build(dir: &Path) -> Result<Self> {
        let mut entries = Vec::new();
        for rel in list_files(dir)? {
            let (bytes, blake3) = hash_file(dir, &rel)?;
            entries.push(ManifestEntry {
                path: rel,
                bytes,
                blake3,
            });
        }
        Ok(Self {
            version: 1,
            root_blake3: root_hash(&entries),
            entries,
        })
    }

    /// Builds the manifest for `dir` and writes it to `dir/manifest.json`.
    pub fn write(dir: &Path) -> Result<Self> {
        let m = Self::build(dir)?;
        let json = serde_json::to_string_pretty(&m)?;
        crate::fsutil::write_atomic(&dir.join(MANIFEST_FILE), json.as_bytes())?;
        Ok(m)
    }

    pub fn load(dir: &Path) -> Result<Self> {
        Ok(serde_json::from_slice(
            &crate::fsutil::read_bounded_inside(dir, MANIFEST_FILE, 16 * 1024 * 1024)?,
        )?)
    }

    /// Re-hashes `dir` against this manifest.
    pub fn verify(&self, dir: &Path) -> Result<VerifyReport> {
        anyhow::ensure!(self.version == 1, "unsupported evidence manifest version");
        let mut listed = std::collections::HashSet::new();
        // Validate every path/identity before opening any file from an untrusted manifest.
        for e in &self.entries {
            crate::fsutil::validate_relative_path(&e.path)?;
            anyhow::ensure!(
                e.path != MANIFEST_FILE && !e.path.contains(".tmp."),
                "reserved evidence path"
            );
            anyhow::ensure!(listed.insert(e.path.as_str()), "duplicate evidence path");
        }
        let available = list_files(dir)?;
        let present: std::collections::HashSet<_> = available.iter().map(String::as_str).collect();
        let mut report = VerifyReport {
            root_mismatch: root_hash(&self.entries) != self.root_blake3,
            ..VerifyReport::default()
        };
        for e in &self.entries {
            if !present.contains(e.path.as_str()) {
                report.missing.push(e.path.clone());
                continue;
            }
            let (bytes, hash) = hash_file(dir, &e.path)?;
            if hash != e.blake3 || bytes != e.bytes {
                report.mismatched.push(e.path.clone());
            }
        }
        for rel in available {
            if !listed.contains(rel.as_str()) {
                report.unlisted.push(rel);
            }
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(name: &str, msg: Option<&str>) -> TestCase {
        TestCase {
            name: name.into(),
            classname: "c<l>ass".into(),
            duration_seconds: 0.5,
            passed: msg.is_none(),
            failure_message: msg.map(str::to_string),
        }
    }

    #[test]
    fn junit_escapes_names_and_messages() {
        let suite = TestSuite {
            name: "s&\"x\"".into(),
            tests: 2,
            failures: 1,
            duration_seconds: 1.0,
            test_cases: vec![
                case("a <b> & 'c'", None),
                case("bad", Some("1 < 2 && \"quoted\" \u{1}")),
            ],
        };
        let cert = ReleaseCertificate::build("abc", vec![suite]);
        let xml = cert.to_junit_xml();
        assert!(xml.contains("name=\"s&amp;&quot;x&quot;\""), "{xml}");
        assert!(
            xml.contains("name=\"a &lt;b&gt; &amp; &apos;c&apos;\""),
            "{xml}"
        );
        assert!(xml.contains("classname=\"c&lt;l&gt;ass\""), "{xml}");
        assert!(
            xml.contains("message=\"1 &lt; 2 &amp;&amp; &quot;quoted&quot; \""),
            "{xml}"
        );
        assert!(!xml.contains('\u{1}'));
        // Raw markup characters never survive inside attribute values.
        for line in xml.lines().filter(|l| l.contains("<testcase")) {
            let attrs = &line[line.find("name=").unwrap()..];
            let inner: String = attrs.split('"').skip(1).step_by(2).collect();
            assert!(!inner.contains('<') && !inner.contains('>'), "{line}");
        }
    }

    #[test]
    fn manifest_hashes_everything_and_verifies() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("a.txt"), "alpha").unwrap();
        std::fs::write(dir.path().join("sub/b.txt"), "beta").unwrap();
        let m = EvidenceManifest::write(dir.path()).unwrap();
        assert_eq!(m.entries.len(), 2);
        assert_eq!(m.entries[0].path, "a.txt");
        assert_eq!(
            m.entries[0].blake3,
            blake3::hash(b"alpha").to_hex().to_string()
        );
        assert_eq!(m.entries[1].path, "sub/b.txt");
        assert!(dir.path().join(MANIFEST_FILE).exists());
        // The manifest is not listed in itself, so rebuilding is stable.
        assert_eq!(EvidenceManifest::build(dir.path()).unwrap(), m);
        let loaded = EvidenceManifest::load(dir.path()).unwrap();
        assert!(loaded.verify(dir.path()).unwrap().ok());
    }

    #[test]
    fn verify_detects_tampering_deletion_additions_and_forged_root() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "alpha").unwrap();
        std::fs::write(dir.path().join("b.txt"), "beta").unwrap();
        std::fs::write(dir.path().join("c.txt"), "gamma").unwrap();
        let m = EvidenceManifest::write(dir.path()).unwrap();

        std::fs::write(dir.path().join("a.txt"), "ALPHA").unwrap();
        std::fs::remove_file(dir.path().join("b.txt")).unwrap();
        std::fs::write(dir.path().join("d.txt"), "new").unwrap();
        let r = m.verify(dir.path()).unwrap();
        assert_eq!(r.mismatched, vec!["a.txt"]);
        assert_eq!(r.missing, vec!["b.txt"]);
        assert_eq!(r.unlisted, vec!["d.txt"]);
        assert!(!r.ok());

        let mut forged = m.clone();
        forged.root_blake3 = "0".repeat(64);
        std::fs::write(dir.path().join("a.txt"), "alpha").unwrap();
        std::fs::write(dir.path().join("b.txt"), "beta").unwrap();
        std::fs::remove_file(dir.path().join("d.txt")).unwrap();
        assert!(m.verify(dir.path()).unwrap().ok());
        assert!(forged.verify(dir.path()).unwrap().root_mismatch);
    }

    #[test]
    fn root_hash_depends_on_paths_not_just_contents() {
        let a = vec![ManifestEntry {
            path: "x".into(),
            bytes: 1,
            blake3: "h".into(),
        }];
        let b = vec![ManifestEntry {
            path: "y".into(),
            bytes: 1,
            blake3: "h".into(),
        }];
        assert_ne!(root_hash(&a), root_hash(&b));
    }

    #[test]
    fn rejects_traversal_absolute_and_duplicate_entries_before_reading() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "alpha").unwrap();
        let original = EvidenceManifest::build(dir.path()).unwrap();
        for bad in [
            "../outside",
            "/etc/passwd",
            "sub/../a.txt",
            "a\\b",
            "sub//a.txt",
            "manifest.json",
        ] {
            let mut forged = original.clone();
            forged.entries[0].path = bad.into();
            forged.root_blake3 = root_hash(&forged.entries);
            assert!(forged.verify(dir.path()).is_err(), "{bad}");
        }
        let mut duplicate = original.clone();
        duplicate.entries.push(duplicate.entries[0].clone());
        duplicate.root_blake3 = root_hash(&duplicate.entries);
        assert!(duplicate.verify(dir.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_file_and_directory_and_manifest() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("target"), "private").unwrap();
        std::fs::write(dir.path().join("a"), "a").unwrap();
        let m = EvidenceManifest::build(dir.path()).unwrap();
        symlink(outside.path().join("target"), dir.path().join("alias")).unwrap();
        assert!(m.verify(dir.path()).is_err());
        std::fs::remove_file(dir.path().join("alias")).unwrap();
        symlink(outside.path(), dir.path().join("alias")).unwrap();
        assert!(EvidenceManifest::build(dir.path()).is_err());
        std::fs::remove_file(dir.path().join("alias")).unwrap();
        symlink(
            outside.path().join("target"),
            dir.path().join(MANIFEST_FILE),
        )
        .unwrap();
        assert!(EvidenceManifest::load(dir.path()).is_err());
    }
}
