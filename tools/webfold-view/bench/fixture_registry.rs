//! `bench/fixture_registry.rs` — fixture registry generator + verifier.
//!
//! Walks `bench/fixtures/` and emits two artefacts:
//!
//! - `bench/fixtures/registry.json` — the index: every fixture's path,
//!   SHA-256, domain, which tracks consume it, last-verified date, and
//!   pointer to its `.provenance.json`.
//! - `bench/fixtures/registry.sha256` — the per-fixture SHA-256 manifest
//!   in `sha256sum -b`'s native format, suitable for `sha256sum -c`.
//!
//! `cargo run --bin fixture_registry` — emit the defaults.
//! `cargo run --bin fixture_registry -- --check` — verify every fixture's
//!   SHA-256 against its current bytes; exit non-zero on any mismatch.
//!   PLAN.md M3.2's gate command.
//! `cargo run --bin fixture_registry -- --check --strict` — additionally
//!   verify each fixture has a `.provenance.json` sibling.
//!
//! The `--check` mode is what `bench/fixtures/fixture_registry_pin_mismatch.sh`
//! drives the BASELINE GREEN → MUTANT RED → RESTORE GREEN protocol on.
//! The negative mutation mutates one fixture byte and expects the SHA-256
//! check to flip RED.

#![allow(clippy::needless_raw_string_hashes)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const FIXTURES_DIR: &str = "tools/webfold-view/bench/fixtures";
const REGISTRY_JSON: &str = "tools/webfold-view/bench/fixtures/registry.json";
const REGISTRY_SHA256: &str = "tools/webfold-view/bench/fixtures/registry.sha256";

/// Files in a fixture directory that are NOT themselves fixtures. These
/// are walked past, not indexed.
const SKIP_SUFFIXES: &[&str] = &[".provenance.json", ".sha256", ".sh"];

#[derive(Debug)]
struct FixtureEntry {
    rel_path: String,
    domain: String,
    id: String,
    size: u64,
    sha256: String,
    has_provenance: bool,
    last_verified: String,
}

fn today_utc() -> String {
    // No chrono dependency; a small fixed-format stamp is enough for the
    // registry's last-verified field. Use the system clock's y-m-d.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let secs_per_day = 86_400u64;
    let days = now / secs_per_day;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02}", y, m, d)
}

fn sha256_of(bytes: &[u8]) -> String {
    // Minimal hand-rolled SHA-256; avoids pulling a crate dep just to fingerprint
    // a handful of fixture files. Mirrors FIPS 180-4 §6.2.
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut buf = bytes.to_vec();
    let bit_len = (buf.len() as u64) * 8;
    buf.push(0x80);
    while buf.len() % 64 != 56 {
        buf.push(0);
    }
    buf.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in buf.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut a = h[0];
        let mut b = h[1];
        let mut c = h[2];
        let mut d = h[3];
        let mut e = h[4];
        let mut f = h[5];
        let mut g = h[6];
        let mut hh = h[7];
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let mj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(mj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = String::with_capacity(64);
    for word in &h {
        out.push_str(&format!("{:08x}", word));
    }
    out
}

fn walk(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let entries = match fs::read_dir(root) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("FAIL: cannot read {}: {e}", root.display());
            return out;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(walk(&path));
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if SKIP_SUFFIXES.iter().any(|s| name.ends_with(s)) {
                continue;
            }
            // Skip the registry artefacts themselves.
            if name == "registry.json" || name == "registry.sha256" || name == "README.md" {
                continue;
            }
            out.push(path);
        }
    }
    out.sort();
    out
}

fn build_entry(root: &Path, path: &Path) -> Result<FixtureEntry, String> {
    let rel = path
        .strip_prefix(root)
        .map_err(|e| format!("strip_prefix: {e}"))?
        .to_string_lossy()
        .replace('\\', "/");
    let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let sha = sha256_of(&bytes);

    // Domain is the first path component: html/, document/, etc.
    let domain = rel.split('/').next().unwrap_or("unknown").to_string();
    // ID is `<domain>/<stem>`.
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown");
    let id = format!("{domain}/{stem}");

    let prov_path = path.with_extension("").with_file_name(format!(
        "{}.provenance.json",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("")
    ));
    let has_provenance = prov_path.exists();

    Ok(FixtureEntry {
        rel_path: rel,
        domain,
        id,
        size: bytes.len() as u64,
        sha256: sha,
        has_provenance,
        last_verified: today_utc(),
    })
}

fn render_registry(entries: &[FixtureEntry]) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str("  \"schema_version\": \"1.0.0\",\n");
    out.push_str("  \"tool\": \"bench/fixture_registry.rs\",\n");
    out.push_str("  \"generated_on\": \"");
    out.push_str(&today_utc());
    out.push_str("\",\n");
    out.push_str("  \"fixtures\": [\n");
    for (i, e) in entries.iter().enumerate() {
        let comma = if i + 1 < entries.len() { "," } else { "" };
        let prov = format!("{}.provenance.json", e.rel_path);
        out.push_str(&format!(
            "    {{ \"id\": \"{id}\", \"path\": \"{p}\", \"domain\": \"{d}\", \
             \"size_bytes\": {sa}, \"sha256\": \"{s}\", \
             \"provenance\": \"{pv}\", \
             \"last_verified\": \"{lv}\" }}{cm}\n",
            id = e.id,
            p = e.rel_path,
            d = e.domain,
            sa = e.size,
            s = e.sha256,
            pv = json_escape(&prov),
            lv = e.last_verified,
            cm = comma,
        ));
    }
    out.push_str("  ]\n");
    out.push_str("}\n");
    out
}

fn render_sha256_manifest(entries: &[FixtureEntry]) -> String {
    // `sha256sum -b <file>` produces lines: `<hex> *<file>\n` (binary mode).
    // `sha256sum -c <manifest>` accepts that exact format and verifies
    // each line against the on-disk bytes.
    let mut out = String::new();
    for e in entries {
        out.push_str(&format!("{} *{}\n", e.sha256, e.rel_path));
    }
    out
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn check(strict: bool) -> Result<(), String> {
    let root = Path::new(FIXTURES_DIR);
    let files = walk(root);
    if files.is_empty() {
        return Err(format!("no fixtures under {}", root.display()));
    }
    let mut errors = Vec::new();
    let mut entries = Vec::new();
    for f in &files {
        match build_entry(root, f) {
            Ok(e) => entries.push(e),
            Err(e) => errors.push(e),
        }
    }
    if !errors.is_empty() {
        return Err(format!(
            "{} error(s):\n  - {}",
            errors.len(),
            errors.join("\n  - ")
        ));
    }
    // Read the on-disk manifest so the check is a true bit-for-bit
    // comparison against the pinned pins, not a tautology against a
    // re-rendered manifest. This is the surface the negative mutation
    // targets.
    let manifest_path = Path::new(REGISTRY_SHA256);
    let manifest = match fs::read_to_string(manifest_path) {
        Ok(s) => s,
        Err(e) => {
            return Err(format!("cannot read {REGISTRY_SHA256}: {e}"));
        }
    };
    let mut line_no = 0usize;
    for line in manifest.lines() {
        line_no += 1;
        let mut parts = line.splitn(2, ' ');
        let want = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("");
        let path = rest.trim_start_matches('*').trim_start();
        let abs = root.join(path);
        let bytes = match fs::read(&abs) {
            Ok(b) => b,
            Err(e) => {
                errors.push(format!("line {}: cannot read {}: {e}", line_no, path));
                continue;
            }
        };
        let got = sha256_of(&bytes);
        if got != want {
            errors.push(format!(
                "line {}: {} sha256 mismatch (want {}, got {})",
                line_no, path, want, got
            ));
        }
    }
    if strict {
        for e in &entries {
            if !e.has_provenance {
                errors.push(format!(
                    "{}: missing sibling provenance (expected {}.provenance.json)",
                    e.rel_path, e.rel_path
                ));
            }
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} verification error(s):\n  - {}",
            errors.len(),
            errors.join("\n  - ")
        ))
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    let mut check_mode = false;
    let mut strict = false;
    for a in args.iter().skip(1) {
        match a.as_str() {
            "--check" => check_mode = true,
            "--strict" => strict = true,
            other => {
                eprintln!("unknown flag: {other}");
                return ExitCode::from(2);
            }
        }
    }
    let root = Path::new(FIXTURES_DIR);
    if check_mode {
        match check(strict) {
            Ok(()) => {
                let mut msg = format!(
                    "PASS: {} fixture(s) under {} verified",
                    walk(root).len(),
                    FIXTURES_DIR
                );
                if strict {
                    msg.push_str(" (strict: provenance required)");
                }
                println!("{msg}");
                ExitCode::SUCCESS
            }
            Err(msg) => {
                eprintln!("FAIL: {msg}");
                ExitCode::from(1)
            }
        }
    } else {
        let files = walk(root);
        let mut entries = Vec::new();
        let mut errors = Vec::new();
        for f in &files {
            match build_entry(root, f) {
                Ok(e) => entries.push(e),
                Err(e) => errors.push(e),
            }
        }
        if !errors.is_empty() {
            eprintln!(
                "FAIL: {} error(s):\n  - {}",
                errors.len(),
                errors.join("\n  - ")
            );
            return ExitCode::from(2);
        }
        let registry = render_registry(&entries);
        let sha = render_sha256_manifest(&entries);
        if let Err(e) = fs::write(REGISTRY_JSON, registry) {
            eprintln!("FAIL: write {REGISTRY_JSON}: {e}");
            return ExitCode::from(2);
        }
        if let Err(e) = fs::write(REGISTRY_SHA256, sha) {
            eprintln!("FAIL: write {REGISTRY_SHA256}: {e}");
            return ExitCode::from(2);
        }
        println!(
            "wrote {} and {} ({} fixture(s))",
            REGISTRY_JSON,
            REGISTRY_SHA256,
            entries.len()
        );
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_of_known_string_matches_rfc_vector() {
        // RFC 6234 §7 / NIST CAVP "abc" SHA-256 vector.
        let h = sha256_of(b"abc");
        assert_eq!(
            h,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn sha256_of_empty_matches_rfc_vector() {
        // RFC 6234 "empty input" vector.
        let h = sha256_of(b"");
        assert_eq!(
            h,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn json_escape_handles_quotes_and_backslashes() {
        assert_eq!(json_escape("a\"b"), "a\\\"b");
        assert_eq!(json_escape("a\\b"), "a\\\\b");
        assert_eq!(json_escape("a\nb"), "a\\nb");
    }
}
