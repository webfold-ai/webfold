//! `qa.toml` configuration for `webfold-qa visual run`.
//!
//! ```toml
//! [run]
//! baseline_dir = "qa/baselines"
//! output_dir = "qa/output"
//! branch = "main"                 # optional; detected from CI env / git otherwise
//! on_missing_baseline = "fail"    # fail | accept | pass
//!
//! [capture]
//! backend = "webfold"             # or "cdp"
//! cdp_endpoint = "ws://127.0.0.1:9222"
//!
//! [compare]
//! threshold = 0.1                 # pixelmatch-style, lower is stricter
//! max_diff_percentage = 0.0002    # fraction of pixels (0.0002 = 0.02%)
//!
//! [matrix]
//! themes = ["light", "dark"]
//! locales = ["en-US"]
//!
//! [[viewports]]
//! name = "desktop"
//! width = 1280
//! height = 720
//!
//! [[targets]]
//! kind = "file"                   # url | file | dir | storybook
//! name = "home"
//! path = "site/index.html"
//! ignore = [{ x = 0, y = 0, w = 200, h = 40 }]
//! ```
//!
//! Relative paths are resolved against the directory containing the config file.

use super::Viewport;
use crate::visual::diff::{Rect, SizeMismatchPolicy};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read config {0}: {1}")]
    Read(PathBuf, std::io::Error),
    #[error("invalid TOML in config: {0}")]
    Parse(#[from] toml::de::Error),
    #[error("invalid config: {0}")]
    Invalid(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackendKind {
    #[default]
    Webfold,
    Cdp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnMissingBaseline {
    /// A screenshot with no baseline is a failure until it is accepted.
    #[default]
    Fail,
    /// Accept it as the new baseline immediately.
    Accept,
    /// Report it as new but do not fail the run; it stays pending.
    Pass,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RunSection {
    pub baseline_dir: PathBuf,
    pub output_dir: PathBuf,
    pub branch: Option<String>,
    pub fallback_branch: String,
    pub on_missing_baseline: OnMissingBaseline,
}

impl Default for RunSection {
    fn default() -> Self {
        Self {
            baseline_dir: "qa/baselines".into(),
            output_dir: "qa/output".into(),
            branch: None,
            fallback_branch: "main".into(),
            on_missing_baseline: OnMissingBaseline::Fail,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CaptureSection {
    pub backend: BackendKind,
    pub cdp_endpoint: Option<String>,
    /// webfold backend: allow fetching loopback URLs.
    pub allow_loopback: bool,
    /// webfold backend: `<html>` attribute that receives the theme name.
    pub theme_attribute: Option<String>,
    pub full_page: bool,
    pub scale: f64,
    pub max_full_page_height: u32,
    pub wait_ms: u64,
    pub timeout_ms: u64,
    pub concurrency: usize,
    /// Host name the embedded static server is advertised under (CDP backend, local targets).
    pub serve_host: String,
    /// Address the embedded static server binds.
    pub serve_bind: String,
    /// Run the rendered accessibility audit on captured HTML.
    pub a11y: bool,
}

impl Default for CaptureSection {
    fn default() -> Self {
        Self {
            backend: BackendKind::Webfold,
            cdp_endpoint: None,
            allow_loopback: false,
            theme_attribute: None,
            full_page: false,
            scale: 1.0,
            max_full_page_height: 16_384,
            wait_ms: 0,
            timeout_ms: 30_000,
            concurrency: 4,
            serve_host: "127.0.0.1".into(),
            serve_bind: "127.0.0.1:0".into(),
            a11y: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CompareSection {
    /// pixelmatch-style per-pixel colour threshold in 0..=1 (default 0.1), converted with
    /// [`crate::visual::pixelmatch_threshold`]. Lower is stricter.
    pub threshold: f32,
    pub max_diff_percentage: f32,
    pub detect_antialiasing: bool,
    pub size_policy: SizeMismatchPolicy,
    pub region_merge_distance: u32,
    pub ssim: bool,
    pub ciede2000: bool,
}

impl Default for CompareSection {
    fn default() -> Self {
        Self {
            threshold: 0.1,
            max_diff_percentage: 0.0002,
            detect_antialiasing: true,
            size_policy: SizeMismatchPolicy::PadToLargest,
            region_merge_distance: 8,
            ssim: true,
            ciede2000: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct MatrixSection {
    pub themes: Vec<String>,
    pub locales: Vec<String>,
}

impl Default for MatrixSection {
    fn default() -> Self {
        Self {
            themes: vec!["light".into()],
            locales: vec!["en-US".into()],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TargetKind {
    Url,
    File,
    Dir,
    Storybook,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetConfig {
    pub kind: TargetKind,
    pub name: String,
    /// `url` targets: the page URL. `storybook` targets: base URL of a deployed Storybook.
    #[serde(default)]
    pub url: Option<String>,
    /// `file`: the HTML file. `dir`: the site root. `storybook`: the static build directory or
    /// its `index.json` / `stories.json`.
    #[serde(default)]
    pub path: Option<PathBuf>,
    /// `dir` targets: skip files whose relative path contains any of these substrings.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// `dir` / `storybook` targets: fail if more than this many pages are found.
    #[serde(default = "default_max_pages")]
    pub max_pages: usize,
    #[serde(default)]
    pub threshold: Option<f32>,
    #[serde(default)]
    pub max_diff_percentage: Option<f32>,
    #[serde(default)]
    pub ignore: Vec<Rect>,
    #[serde(default)]
    pub ignore_mask: Option<PathBuf>,
    /// Restrict to these viewport names (all when empty).
    #[serde(default)]
    pub viewports: Vec<String>,
    #[serde(default)]
    pub themes: Vec<String>,
    #[serde(default)]
    pub locales: Vec<String>,
    #[serde(default)]
    pub full_page: Option<bool>,
}

fn default_max_pages() -> usize {
    500
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QaConfig {
    #[serde(default)]
    pub run: RunSection,
    #[serde(default)]
    pub capture: CaptureSection,
    #[serde(default)]
    pub compare: CompareSection,
    #[serde(default)]
    pub matrix: MatrixSection,
    #[serde(default)]
    pub viewports: Vec<Viewport>,
    #[serde(default)]
    pub targets: Vec<TargetConfig>,
}

impl QaConfig {
    /// Parses and validates `toml`. Relative paths are left as written; use
    /// [`QaConfig::load`] to anchor them to the config file.
    pub fn parse(toml_text: &str) -> Result<Self, ConfigError> {
        let cfg: QaConfig = toml::from_str(toml_text)?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Reads, parses and validates a config file, resolving every relative path against the
    /// file's directory.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text =
            std::fs::read_to_string(path).map_err(|e| ConfigError::Read(path.to_path_buf(), e))?;
        let mut cfg = Self::parse(&text)?;
        let base = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        cfg.resolve_paths(base);
        Ok(cfg)
    }

    pub fn resolve_paths(&mut self, base: &Path) {
        let fix = |p: &mut PathBuf| {
            if p.is_relative() {
                *p = base.join(&*p);
            }
        };
        fix(&mut self.run.baseline_dir);
        fix(&mut self.run.output_dir);
        for t in &mut self.targets {
            if let Some(p) = t.path.as_mut() {
                fix(p);
            }
            if let Some(p) = t.ignore_mask.as_mut() {
                fix(p);
            }
        }
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        let bad = |m: String| Err(ConfigError::Invalid(m));
        if self.viewports.is_empty() {
            return bad("at least one [[viewports]] entry is required".into());
        }
        let mut names = HashSet::new();
        for v in &self.viewports {
            if v.width == 0 || v.height == 0 || v.width > 16_384 || v.height > 16_384 {
                return bad(format!(
                    "viewport '{}' must be 1..=16384 px per side, got {}x{}",
                    v.name, v.width, v.height
                ));
            }
            if v.name.is_empty() {
                return bad("every viewport needs a non-empty name".into());
            }
            if !names.insert(v.name.clone()) {
                return bad(format!("duplicate viewport name '{}'", v.name));
            }
        }
        if self.targets.is_empty() {
            return bad("at least one [[targets]] entry is required".into());
        }
        if self.matrix.themes.is_empty() || self.matrix.locales.is_empty() {
            return bad("matrix.themes and matrix.locales must not be empty".into());
        }
        if self.capture.backend == BackendKind::Cdp {
            match self.capture.cdp_endpoint.as_deref() {
                Some(e) if e.starts_with("ws://") || e.starts_with("wss://") => {}
                Some(e) => {
                    return bad(format!(
                        "capture.cdp_endpoint must be ws:// or wss://, got '{e}'"
                    ))
                }
                None => {
                    return bad("capture.backend = \"cdp\" requires capture.cdp_endpoint".into())
                }
            }
        }
        if !(self.capture.scale.is_finite()
            && self.capture.scale > 0.0
            && self.capture.scale <= 8.0)
        {
            return bad("capture.scale must be in (0, 8]".into());
        }
        if self.capture.concurrency == 0 {
            return bad("capture.concurrency must be at least 1".into());
        }
        let in_unit = |x: f32| (0.0..=1.0).contains(&x);
        if !in_unit(self.compare.threshold) || !in_unit(self.compare.max_diff_percentage) {
            return bad(
                "compare.threshold and compare.max_diff_percentage must be in 0..=1".into(),
            );
        }
        let mut seen = HashSet::new();
        for t in &self.targets {
            if t.name.is_empty() || t.name.contains('\0') {
                return bad("every target needs a non-empty name".into());
            }
            if !seen.insert(t.name.clone()) {
                return bad(format!("duplicate target name '{}'", t.name));
            }
            let missing = |what: &str| {
                bad(format!(
                    "target '{}' (kind {:?}) requires {what}",
                    t.name, t.kind
                ))
            };
            match t.kind {
                TargetKind::Url if t.url.is_none() => return missing("`url`"),
                TargetKind::File | TargetKind::Dir if t.path.is_none() => return missing("`path`"),
                TargetKind::Storybook if t.path.is_none() && t.url.is_none() => {
                    return missing("`path` (static build) or `url` (deployed Storybook)")
                }
                _ => {}
            }
            if let Some(u) = &t.url {
                if !(u.starts_with("http://") || u.starts_with("https://"))
                    && t.kind == TargetKind::Url
                {
                    return bad(format!(
                        "target '{}': url must be http(s)://, got '{u}'",
                        t.name
                    ));
                }
            }
            for f in [t.threshold, t.max_diff_percentage].into_iter().flatten() {
                if !in_unit(f) {
                    return bad(format!("target '{}': thresholds must be in 0..=1", t.name));
                }
            }
            for vn in &t.viewports {
                if !names.contains(vn) {
                    return bad(format!(
                        "target '{}' refers to unknown viewport '{vn}'",
                        t.name
                    ));
                }
            }
            if t.max_pages == 0 {
                return bad(format!("target '{}': max_pages must be at least 1", t.name));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINIMAL: &str = r#"
[[viewports]]
name = "desktop"
width = 1280
height = 720

[[targets]]
kind = "url"
name = "home"
url = "https://example.com/"
"#;

    #[test]
    fn minimal_config_gets_documented_defaults() {
        let c = QaConfig::parse(MINIMAL).unwrap();
        assert_eq!(c.capture.backend, BackendKind::Webfold);
        assert_eq!(c.run.on_missing_baseline, OnMissingBaseline::Fail);
        assert_eq!(c.compare.size_policy, SizeMismatchPolicy::PadToLargest);
        assert_eq!(c.matrix.themes, vec!["light"]);
        assert!((c.compare.threshold - 0.1).abs() < 1e-6);
    }

    #[test]
    fn rejects_invalid_configs_with_specific_messages() {
        let cases: &[(&str, &str)] = &[
            ("[[targets]]\nkind=\"url\"\nname=\"a\"\nurl=\"https://x\"\n", "viewports"),
            (&format!("{MINIMAL}\n[capture]\nbackend=\"cdp\"\n"), "cdp_endpoint"),
            (&format!("{MINIMAL}\n[capture]\nbackend=\"cdp\"\ncdp_endpoint=\"http://x\"\n"), "ws://"),
            (&format!("{MINIMAL}\n[capture]\nscale=0\n"), "scale"),
            (&format!("{MINIMAL}\n[compare]\nthreshold=2.0\n"), "0..=1"),
            (&format!("{MINIMAL}\n[[targets]]\nkind=\"url\"\nname=\"home\"\nurl=\"https://y\"\n"), "duplicate target"),
            (&format!("{MINIMAL}\n[[targets]]\nkind=\"file\"\nname=\"f\"\n"), "path"),
            (&format!("{MINIMAL}\n[[targets]]\nkind=\"url\"\nname=\"v\"\nurl=\"ftp://x\"\n"), "http(s)"),
            (&format!("{MINIMAL}\n[[targets]]\nkind=\"url\"\nname=\"v\"\nurl=\"https://x\"\nviewports=[\"nope\"]\n"), "unknown viewport"),
            ("[[viewports]]\nname=\"a\"\nwidth=0\nheight=5\n[[targets]]\nkind=\"url\"\nname=\"a\"\nurl=\"https://x\"\n", "viewport"),
            (&format!("{MINIMAL}\n[[viewports]]\nname=\"desktop\"\nwidth=5\nheight=5\n"), "duplicate viewport"),
        ];
        for (text, needle) in cases {
            let err = QaConfig::parse(text).unwrap_err().to_string();
            assert!(err.contains(needle), "expected '{needle}' in: {err}");
        }
    }

    #[test]
    fn unknown_keys_are_rejected_not_ignored() {
        let err =
            QaConfig::parse(&format!("{MINIMAL}\n[compare]\nthreshhold = 0.2\n")).unwrap_err();
        assert!(err.to_string().contains("threshhold"), "{err}");
    }

    #[test]
    fn load_resolves_relative_paths_against_the_config_directory() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("qa.toml");
        std::fs::write(
            &p,
            format!("{MINIMAL}\n[[targets]]\nkind=\"file\"\nname=\"f\"\npath=\"site/index.html\"\nignore_mask=\"m.png\"\n"),
        )
        .unwrap();
        let c = QaConfig::load(&p).unwrap();
        assert_eq!(c.run.baseline_dir, dir.path().join("qa/baselines"));
        assert_eq!(
            c.targets[1].path.as_deref(),
            Some(dir.path().join("site/index.html").as_path())
        );
        assert_eq!(
            c.targets[1].ignore_mask.as_deref(),
            Some(dir.path().join("m.png").as_path())
        );
        assert!(matches!(
            QaConfig::load(&dir.path().join("missing.toml")),
            Err(ConfigError::Read(..))
        ));
    }
}
