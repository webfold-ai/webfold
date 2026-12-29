//! Local, explicit Cubicle QA evidence import and visual review. No network or baseline promotion.
//! Receipt integrity authenticates bytes against the supplied receipt, not the actor or build.

use crate::evidence::cert::{EvidenceManifest, MANIFEST_FILE};
use crate::fsutil::read_bounded_inside;
use crate::visual::diff::{
    compare_images_with, DiffConfig, DiffOptions, DiffResult, SizeMismatchPolicy,
};
use anyhow::{bail, ensure, Context, Result};
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Path, PathBuf};

const RECEIPT: &str = "receipt.json";
const MAX_RECEIPT: u64 = 64 * 1024;
const MAX_MEDIA: u64 = 16 * 1024 * 1024;
const MAX_PNG_PIXELS: u64 = 8_294_400;
const MAX_VIDEO_PIXELS: u64 = 2_073_600;
const MAX_SIDE: u32 = 8192;
const MAX_DURATION_MS: u64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptureReceipt {
    pub schema: String,
    pub capture_id: String,
    pub sha256: String,
    pub bytes: u64,
    pub media_type: String,
    pub source: String,
    pub surface: String,
    pub backend: String,
    pub observed_at: String,
    pub session_id: Option<String>,
    pub page: Option<String>,
    pub build: Option<String>,
    pub region: Option<Region>,
    pub frames: Option<u32>,
    pub duration_ms: u64,
    pub user_initiated: bool,
    pub upload: bool,
}

/// Safe local summary: no page, notes, or build label is echoed into agent stdout.
#[derive(Debug, Clone, Serialize)]
pub struct Verification {
    pub capture_id: String,
    pub sha256: String,
    pub bytes: u64,
    pub media_type: String,
    pub observed_at: String,
    pub surface: String,
    pub backend: String,
    pub region: Option<Region>,
    pub frames: Option<u32>,
    pub duration_ms: u64,
    pub validation: &'static str,
    pub source_authentication: &'static str,
    pub context_status: &'static str,
    pub manifest_root_blake3: Option<String>,
}

struct VerifiedCapture {
    receipt: CaptureReceipt,
    receipt_bytes: Vec<u8>,
    media: Vec<u8>,
    image: Option<image::RgbaImage>,
    manifest_root: Option<String>,
}

impl VerifiedCapture {
    fn file_name(&self) -> &'static str {
        if self.image.is_some() {
            "evidence.png"
        } else {
            "evidence.webm"
        }
    }

    fn summary(&self) -> Verification {
        let r = &self.receipt;
        Verification {
            capture_id: r.capture_id.clone(),
            sha256: r.sha256.clone(),
            bytes: r.bytes,
            media_type: r.media_type.clone(),
            observed_at: r.observed_at.clone(),
            surface: r.surface.clone(),
            backend: r.backend.clone(),
            region: r.region,
            frames: r.frames,
            duration_ms: r.duration_ms,
            validation: if self.image.is_some() {
                "sha256_and_png_decode"
            } else {
                "sha256_and_webm_header_only"
            },
            source_authentication: "unsigned_local_receipt",
            context_status: "user_supplied_unverified",
            manifest_root_blake3: self.manifest_root.clone(),
        }
    }
}

fn lowercase_hex(v: &str) -> bool {
    v.bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn uuid_v4(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && [8, 13, 18, 23].iter().all(|&i| b[i] == b'-')
        && b[14] == b'4'
        && matches!(b[19], b'8' | b'9' | b'a' | b'b')
        && s.split('-').map(str::len).eq([8, 4, 4, 4, 12])
        && s.split('-').all(lowercase_hex)
}

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn validate_dimensions(width: u32, height: u32, pixels: u64) -> Result<()> {
    ensure!(
        width > 0 && height > 0 && width <= MAX_SIDE && height <= MAX_SIDE,
        "invalid capture dimensions"
    );
    ensure!(
        u64::from(width) * u64::from(height) <= pixels,
        "capture pixel limit exceeded"
    );
    Ok(())
}

fn validate_receipt(r: &CaptureReceipt) -> Result<()> {
    ensure!(
        r.schema == "cubicle.qa.capture.v1" && r.source == "cubicle",
        "unsupported capture receipt schema/source"
    );
    ensure!(
        uuid_v4(&r.capture_id),
        "capture ID must be a lowercase UUIDv4"
    );
    ensure!(
        r.sha256.len() == 64 && lowercase_hex(&r.sha256),
        "invalid SHA-256"
    );
    ensure!(
        r.bytes > 0 && r.bytes <= MAX_MEDIA,
        "media byte limit exceeded"
    );
    ensure!(
        r.user_initiated && !r.upload,
        "only explicit, local manual captures are accepted"
    );
    ensure!(
        DateTime::parse_from_rfc3339(&r.observed_at)?
            .offset()
            .local_minus_utc()
            == 0,
        "capture time must be UTC"
    );
    ensure!(
        r.duration_ms <= MAX_DURATION_MS,
        "capture duration exceeds 60 seconds"
    );
    for label in [&r.session_id, &r.page, &r.build].into_iter().flatten() {
        ensure!(
            label.len() <= 8192 && !label.chars().any(char::is_control),
            "invalid context label"
        );
    }
    let native = r.surface == "native_region";
    ensure!(
        native || r.surface == "compositor_portal_import",
        "unknown capture surface"
    );
    ensure!(
        !native || r.region.is_some(),
        "native capture requires a region"
    );
    ensure!(
        if native {
            matches!(
                r.backend.as_str(),
                "x11_frame_source" | "wayland_screencopy"
            )
        } else {
            r.backend == "user_selected_file"
        },
        "capture surface/backend mismatch"
    );
    let video = match r.media_type.as_str() {
        "image/png" => {
            ensure!(
                r.frames == Some(1) && r.duration_ms == 0,
                "PNG screenshot must contain one frame and no duration"
            );
            false
        }
        "video/webm" => {
            ensure!(r.duration_ms > 0, "video must have nonzero duration");
            if native {
                ensure!(
                    matches!(r.frames, Some(1..=600)),
                    "native video frame limit exceeded"
                );
            } else {
                ensure!(r.frames != Some(0), "empty video");
            }
            true
        }
        _ => bail!("unsupported QA media type"),
    };
    if let Some(region) = r.region {
        let max = if video && native {
            MAX_VIDEO_PIXELS
        } else {
            MAX_PNG_PIXELS
        };
        validate_dimensions(u32::from(region.width), u32::from(region.height), max)?;
    }
    Ok(())
}

fn load_png(bytes: &[u8], region: Option<Region>) -> Result<image::RgbaImage> {
    // Inspect IHDR before allocating a decoded image. Do not accept another format.
    ensure!(
        bytes.len() >= 33
            && &bytes[..8] == b"\x89PNG\r\n\x1a\n"
            && &bytes[8..12] == [0, 0, 0, 13]
            && &bytes[12..16] == b"IHDR",
        "invalid PNG header"
    );
    let w = u32::from_be_bytes(bytes[16..20].try_into()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into()?);
    validate_dimensions(w, h, MAX_PNG_PIXELS)?;
    if let Some(r) = region {
        ensure!(
            (w, h) == (u32::from(r.width), u32::from(r.height)),
            "PNG dimensions disagree with captured region"
        );
    }
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)?.to_rgba8();
    ensure!(image.dimensions() == (w, h), "decoded PNG size mismatch");
    Ok(image)
}

// Validate the bounded EBML header and its declared DocType. Does not decode or certify video
// frames/playback; the receipt explicitly distinguishes native recording from imported bytes.
fn validate_webm_header(bytes: &[u8]) -> Result<()> {
    fn vint(data: &[u8], keep_marker: bool) -> Result<(u64, usize)> {
        let first = *data.first().context("truncated EBML integer")?;
        ensure!(first != 0, "invalid EBML integer");
        let n = first.leading_zeros() as usize + 1;
        ensure!(
            data.len() >= n && n <= if keep_marker { 4 } else { 8 },
            "invalid EBML integer length"
        );
        let mut v = u64::from(if keep_marker {
            first
        } else {
            first & ((0xffu16 >> n) as u8)
        });
        for b in &data[1..n] {
            v = (v << 8) | u64::from(*b);
        }
        if !keep_marker {
            ensure!(v != (1u64 << (7 * n)) - 1, "unknown EBML header size");
        }
        Ok((v, n))
    }
    ensure!(
        bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]),
        "invalid WebM EBML magic"
    );
    let (size, n) = vint(&bytes[4..], false)?;
    ensure!(size <= 4096, "EBML header too large");
    let start = 4 + n;
    let end = start + size as usize;
    ensure!(end <= bytes.len(), "truncated EBML header");
    let mut header = &bytes[start..end];
    let mut found = false;
    while !header.is_empty() {
        let (id, id_n) = vint(header, true)?;
        let (len, len_n) = vint(&header[id_n..], false)?;
        let offset = id_n + len_n;
        ensure!(
            len <= (header.len() - offset) as u64,
            "truncated EBML element"
        );
        let next = offset + len as usize;
        if id == 0x4282 {
            ensure!(
                !found && &header[offset..next] == b"webm",
                "invalid WebM DocType"
            );
            found = true;
        }
        header = &header[next..];
    }
    ensure!(
        found && bytes[end..].starts_with(&[0x18, 0x53, 0x80, 0x67]) && bytes.len() > end + 4,
        "missing WebM DocType or segment"
    );
    Ok(())
}

fn read_capture(dir: &Path) -> Result<VerifiedCapture> {
    let manifest = match std::fs::symlink_metadata(dir.join(MANIFEST_FILE)) {
        Ok(_) => {
            let m = EvidenceManifest::load(dir)?;
            ensure!(
                m.verify(dir)?.ok(),
                "local evidence manifest verification failed"
            );
            Some(m)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let receipt_bytes = read_bounded_inside(dir, RECEIPT, MAX_RECEIPT)?;
    let receipt: CaptureReceipt = serde_json::from_slice(&receipt_bytes)?;
    validate_receipt(&receipt)?;
    let name = if receipt.media_type == "image/png" {
        "evidence.png"
    } else {
        "evidence.webm"
    };
    let media = read_bounded_inside(dir, name, MAX_MEDIA)?;
    ensure!(
        media.len() as u64 == receipt.bytes && sha256(&media) == receipt.sha256,
        "capture bytes disagree with receipt"
    );
    // Bind the exact already-read bytes to the verified manifest as well; concurrent local
    // replacement of both media and receipt cannot silently reuse an older verified root.
    if let Some(m) = &manifest {
        for (path, raw) in [(RECEIPT, &receipt_bytes), (name, &media)] {
            let entry = m
                .entries
                .iter()
                .find(|entry| entry.path == path)
                .context("capture file missing from evidence manifest")?;
            ensure!(
                entry.bytes == raw.len() as u64
                    && entry.blake3 == blake3::hash(raw).to_hex().as_str(),
                "capture file changed after manifest verification"
            );
        }
    }
    let manifest_root = manifest.map(|m| m.root_blake3);
    let image = if name == "evidence.png" {
        Some(load_png(&media, receipt.region)?)
    } else {
        validate_webm_header(&media)?;
        None
    };
    Ok(VerifiedCapture {
        receipt,
        receipt_bytes,
        media,
        image,
        manifest_root,
    })
}

pub fn verify(dir: &Path) -> Result<Verification> {
    Ok(read_capture(dir)?.summary())
}

/// Output is a new, user-local directory, never a Git worktree or an existing directory.
fn private_dir(out: &Path) -> Result<PathBuf> {
    let name = out
        .file_name()
        .context("output must name a new directory")?;
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent = parent.canonicalize()?;
    for ancestor in parent.ancestors() {
        match std::fs::symlink_metadata(ancestor.join(".git")) {
            Ok(_) => bail!("QA evidence must be outside Git worktrees"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    let dest = parent.join(name);
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .create(&dest)
        .context("create new private evidence directory")?;
    Ok(dest)
}

fn write_new(dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(dir.join(name))?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

pub fn import(capture: &Path, output: &Path) -> Result<Verification> {
    let c = read_capture(capture)?;
    let dir = private_dir(output)?;
    write_new(&dir, RECEIPT, &c.receipt_bytes)?;
    write_new(&dir, c.file_name(), &c.media)?;
    let mut result = c.summary();
    result.manifest_root_blake3 = None;
    write_new(
        &dir,
        "verification.json",
        &serde_json::to_vec_pretty(&result)?,
    )?;
    let manifest = EvidenceManifest::write(&dir)?;
    result.manifest_root_blake3 = Some(manifest.root_blake3);
    Ok(result)
}

#[derive(Debug, Clone, Serialize)]
pub struct CompareReport {
    pub before: Verification,
    pub after: Verification,
    pub comparison: DiffResult,
    pub verdict: &'static str,
    pub baseline_promoted: bool,
    pub manifest_root_blake3: Option<String>,
}

/// Compare explicitly selected before/after PNG evidence, not videos. Context labels remain
/// unsigned. Matching region geometry is required: a differently scoped capture cannot pretend
/// to be a valid regression comparison, and no result automatically accepts a fix.
pub fn compare(before: &Path, after: &Path, output: &Path) -> Result<CompareReport> {
    let a = read_capture(before)?;
    let b = read_capture(after)?;
    ensure!(
        a.receipt.capture_id != b.receipt.capture_id,
        "distinct before and after captures required"
    );
    ensure!(
        DateTime::parse_from_rfc3339(&a.receipt.observed_at)?
            <= DateTime::parse_from_rfc3339(&b.receipt.observed_at)?,
        "after capture predates before"
    );
    ensure!(
        a.receipt.surface == b.receipt.surface
            && a.receipt.backend == b.receipt.backend
            && a.receipt.region.is_some()
            && a.receipt.region == b.receipt.region,
        "matching known capture region and surface required"
    );
    if let (Some(a_page), Some(b_page)) = (&a.receipt.page, &b.receipt.page) {
        ensure!(a_page == b_page, "capture page labels differ");
    }
    let (a_image, b_image) = (
        a.image.as_ref().context("before must be PNG")?,
        b.image.as_ref().context("after must be PNG")?,
    );
    ensure!(
        a_image.dimensions() == b_image.dimensions(),
        "capture dimensions differ"
    );
    let dir = private_dir(output)?;
    write_new(&dir, "before.png", &a.media)?;
    write_new(&dir, "after.png", &b.media)?;
    write_new(&dir, "before-receipt.json", &a.receipt_bytes)?;
    write_new(&dir, "after-receipt.json", &b.receipt_bytes)?;
    let mut options = DiffOptions::from(DiffConfig {
        threshold: 0.0,
        max_diff_percentage: 0.0,
        detect_antialiasing: false,
        ..DiffConfig::default()
    });
    options.size_policy = SizeMismatchPolicy::Fail;
    let comparison = compare_images_with(a_image, b_image, &options, Some(&dir.join("diff.png")))?;
    let mut report = CompareReport {
        before: a.summary(),
        after: b.summary(),
        comparison,
        verdict: "visual_change_only_requires_human_review",
        baseline_promoted: false,
        manifest_root_blake3: None,
    };
    write_new(
        &dir,
        "comparison.json",
        &serde_json::to_vec_pretty(&report)?,
    )?;
    report.manifest_root_blake3 = Some(EvidenceManifest::write(&dir)?.root_blake3);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};
    fn fixture(dir: &Path, id: &str, color: u8) -> CaptureReceipt {
        let img = ImageBuffer::from_pixel(8, 4, Rgba([color, 0, 0, 255u8]));
        let mut png = std::io::Cursor::new(Vec::new());
        img.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let bytes = png.into_inner();
        std::fs::write(dir.join("evidence.png"), &bytes).unwrap();
        let r = CaptureReceipt {
            schema: "cubicle.qa.capture.v1".into(),
            capture_id: id.into(),
            sha256: sha256(&bytes),
            bytes: bytes.len() as u64,
            media_type: "image/png".into(),
            source: "cubicle".into(),
            surface: "native_region".into(),
            backend: "x11_frame_source".into(),
            observed_at: "2026-12-29T00:00:00Z".into(),
            session_id: None,
            page: Some("https://example.invalid/private".into()),
            build: Some("unverified".into()),
            region: Some(Region {
                x: 10,
                y: 20,
                width: 8,
                height: 4,
            }),
            frames: Some(1),
            duration_ms: 0,
            user_initiated: true,
            upload: false,
        };
        write_receipt(dir, &r);
        r
    }

    const A: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
    const B: &str = "bbbbbbbb-bbbb-4bbb-9bbb-bbbbbbbbbbbb";

    fn write_receipt(dir: &Path, r: &CaptureReceipt) {
        std::fs::write(dir.join(RECEIPT), serde_json::to_vec(r).unwrap()).unwrap();
    }

    #[test]
    fn import_compare_and_verify_actual_png_bytes() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        fixture(a.path(), A, 0);
        fixture(b.path(), B, 255);
        let imported = out.path().join("imported");
        let v = import(a.path(), &imported).unwrap();
        assert_eq!(
            verify(&imported).unwrap().manifest_root_blake3,
            v.manifest_root_blake3
        );
        assert_eq!(v.context_status, "user_supplied_unverified");
        assert!(!serde_json::to_string(&v)
            .unwrap()
            .contains("example.invalid"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&imported).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                std::fs::metadata(imported.join("evidence.png"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
        let dest = out.path().join("comparison");
        let report = compare(&imported, b.path(), &dest).unwrap();
        assert_eq!(report.comparison.diff_pixels, 32);
        assert!(!report.baseline_promoted);
        assert!(EvidenceManifest::load(&dest)
            .unwrap()
            .verify(&dest)
            .unwrap()
            .ok());
        assert!(import(a.path(), &imported).is_err());
        std::fs::write(imported.join("verification.json"), "{}").unwrap();
        assert!(verify(&imported).is_err());
    }

    #[test]
    fn refuses_tampered_pixels_false_consent_geometry_and_git_output() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        fixture(a.path(), A, 0);
        let mut media = std::fs::read(a.path().join("evidence.png")).unwrap();
        media[30] ^= 1;
        std::fs::write(a.path().join("evidence.png"), &media).unwrap();
        assert!(verify(a.path()).is_err());
        let mut r = fixture(a.path(), A, 0);
        r.upload = true;
        write_receipt(a.path(), &r);
        assert!(verify(a.path()).is_err());
        fixture(a.path(), A, 0);
        let mut r = fixture(b.path(), B, 0);
        r.region.as_mut().unwrap().x += 1;
        write_receipt(b.path(), &r);
        assert!(compare(a.path(), b.path(), &out.path().join("comparison")).is_err());
        r.region.as_mut().unwrap().width += 1;
        write_receipt(b.path(), &r);
        assert!(verify(b.path()).is_err());
        assert!(!out.path().join("comparison").exists());
        std::fs::create_dir(out.path().join(".git")).unwrap();
        assert!(import(a.path(), &out.path().join("private")).is_err());
    }

    #[test]
    fn webm_header_and_unknown_portal_geometry() {
        let bytes = b"\x1a\x45\xdf\xa3\x87\x42\x82\x84webm\x18\x53\x80\x67\xff";
        assert!(validate_webm_header(bytes).is_ok());
        assert!(validate_webm_header(b"\x1a\x45\xdf\xa3\x87\x42\x82\x84fake\x18").is_err());
        assert!(validate_webm_header(b"\x1a\x45\xdf\xa3\xff").is_err());
        let a = tempfile::tempdir().unwrap();
        let mut r = fixture(a.path(), A, 0);
        r.media_type = "video/webm".into();
        r.surface = "compositor_portal_import".into();
        r.backend = "user_selected_file".into();
        r.region = None;
        r.frames = None;
        r.duration_ms = 500;
        r.sha256 = sha256(bytes);
        r.bytes = bytes.len() as u64;
        std::fs::write(a.path().join("evidence.webm"), bytes).unwrap();
        write_receipt(a.path(), &r);
        assert_eq!(
            verify(a.path()).unwrap().validation,
            "sha256_and_webm_header_only"
        );
        let b = tempfile::tempdir().unwrap();
        fixture(b.path(), B, 0);
        let out = tempfile::tempdir().unwrap();
        assert!(compare(a.path(), b.path(), &out.path().join("comparison")).is_err());
    }
}
