//! Repo walk + fingerprint detection → evidence records.

use crate::scanner::ghfetch;
use crate::scanner::registry::{glob_match, tok_hit, Pack};
use regex::Regex;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const MAX_FILE: u64 = 2_000_000;
const MAX_SOURCE_SCAN: u64 = 512_000;

const HARD_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    "out",
    "vendor",
    "__pycache__",
    ".next",
    ".nuxt",
    "coverage",
    "Pods",
    "fixtures",
    "__tests__",
    "testdata",
    ".storybook",
    "storybook-static",
    ".venv",
    "venv",
    ".gradle",
    ".idea",
    ".vscode",
    ".svelte-kit",
    "DerivedData",
];

const MANIFEST_NAMES: &[&str] = &[
    "package.json",
    "Cargo.toml",
    "go.mod",
    "pyproject.toml",
    "composer.json",
    "Gemfile",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "settings.gradle",
    "settings.gradle.kts",
    "pubspec.yaml",
    "Mix.exs",
    "Podfile",
    "requirements.txt",
];

#[derive(Debug, PartialEq, Clone, Copy)]
enum Cat {
    Manifest,
    Workflow,
    Compose,
    Dockerfile,
    EnvExample,
    Catalog,
    Source,
    Other,
}

#[derive(Clone, serde::Serialize)]
pub struct Evidence {
    pub id: String,
    pub pack: String,
    pub detector: String,
    pub tool: String,
    pub classification: String,
    pub signal: String,
    pub strength: String,
    pub path: String,
    pub line: Option<usize>,
    pub excerpt: String,
    pub file_sha: String,
}

pub struct ScanResult {
    pub root_display: String,
    pub files_total: usize,
    pub files_scanned: usize,
    pub coverage: f64,
    pub partial: bool,
    pub evidence: Vec<Evidence>,
    pub surfaces: Vec<String>,
    pub catalogs: usize,
    pub candidate_string_files: usize,
    pub candidate_strings: usize,
    pub locale_ci_gate: bool,
    pub pack_summaries: Vec<String>,
}

struct Sink<'a> {
    root: &'a Path,
    items: Vec<Evidence>,
    seen: HashSet<(String, String, String, usize)>,
    pack_id: String,
    pack_ver: u32,
    tool_id: String,
    classification: String,
}

impl<'a> Sink<'a> {
    fn push(
        &mut self,
        signal: &str,
        strength: &str,
        rel: &str,
        line: Option<usize>,
        text_excerpt: &str,
        sha: &str,
    ) {
        let key = (
            self.tool_id.clone(),
            signal.to_string(),
            rel.to_string(),
            line.unwrap_or(0),
        );
        if !self.seen.insert(key) {
            return;
        }
        let excerpt: String = text_excerpt.trim().chars().take(120).collect();
        self.items.push(Evidence {
            id: String::new(), // assigned after sort
            pack: self.pack_id.clone(),
            detector: format!("{}@v{}", self.tool_id, self.pack_ver),
            tool: self.tool_id.clone(),
            classification: self.classification.clone(),
            signal: signal.to_string(),
            strength: strength.to_string(),
            path: rel.to_string(),
            line,
            excerpt,
            file_sha: sha.to_string(),
        });
    }

    fn rel(&self, p: &Path) -> String {
        p.strip_prefix(self.root)
            .unwrap_or(p)
            .to_string_lossy()
            .replace('\\', "/")
    }
}

fn sha16(content: &[u8]) -> String {
    let h = Sha256::digest(content);
    hex_short(&h)
}

fn hex_short(h: &[u8]) -> String {
    h.iter().take(8).map(|b| format!("{:02x}", b)).collect()
}

fn categorize(rel: &str, name: &str) -> Cat {
    if rel.starts_with(".github/workflows/") && (name.ends_with(".yml") || name.ends_with(".yaml"))
    {
        return Cat::Workflow;
    }
    if name == ".env.example" || name.ends_with(".env.example") {
        return Cat::EnvExample;
    }
    if MANIFEST_NAMES.contains(&name) || name.ends_with(".csproj") {
        return Cat::Manifest;
    }
    if name == "compose.yaml" || name == "compose.yml" || name.starts_with("docker-compose") {
        return Cat::Compose;
    }
    if name == "Dockerfile" || name.starts_with("Dockerfile.") || name.ends_with(".dockerfile") {
        return Cat::Dockerfile;
    }
    if is_catalog(rel, name) {
        return Cat::Catalog;
    }
    let ext = ext_of(name);
    if matches!(
        ext,
        Some("ts")
            | Some("tsx")
            | Some("js")
            | Some("jsx")
            | Some("mjs")
            | Some("cjs")
            | Some("vue")
            | Some("svelte")
            | Some("py")
            | Some("go")
            | Some("rb")
            | Some("java")
            | Some("kt")
            | Some("php")
            | Some("cs")
    ) {
        return Cat::Source;
    }
    Cat::Other
}

fn ext_of(name: &str) -> Option<&str> {
    name.rsplit_once('.').map(|(_, e)| e)
}

fn is_catalog(rel: &str, name: &str) -> bool {
    let ext = ext_of(name).unwrap_or("");
    if matches!(
        ext,
        "po" | "pot"
            | "arb"
            | "ftl"
            | "xlf"
            | "xliff"
            | "strings"
            | "stringsdict"
            | "resx"
            | "properties"
    ) {
        return true;
    }
    if name == "strings.xml" && rel.contains("/values") {
        return true;
    }
    if rel.contains(".lproj") {
        return true;
    }
    if matches!(ext, "json" | "yaml" | "yml") && locale_path(rel) {
        return true;
    }
    false
}

fn locale_path(rel: &str) -> bool {
    rel.split('/').any(|seg| {
        matches!(
            seg,
            "locales" | "locale" | "messages" | "lang" | "l10n" | "translations" | "i18n"
        )
    })
}

fn jsx_text_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r">\s*[A-Z][A-Za-z0-9 ,.&'!?-]{2,}\s*<").unwrap())
}

fn ui_attr_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?:placeholder|title|aria-label|alt|label)="[A-Za-z][^"]{2,}""#).unwrap()
    })
}

fn locale_gate_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new("(?i)i18n|locale|translat|lingo|crowdin|tolgee|inlang|paraglide").unwrap()
    })
}

fn flatten_keys(v: &serde_json::Value, prefix: &str, out: &mut HashSet<String>) {
    match v {
        serde_json::Value::Object(m) => {
            for (k, val) in m {
                let p = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                flatten_keys(val, &p, out);
            }
        }
        serde_json::Value::Array(a) => {
            for (i, val) in a.iter().enumerate() {
                flatten_keys(val, &format!("{prefix}[{i}]"), out);
            }
        }
        _ => {
            out.insert(prefix.to_string());
        }
    }
}

pub fn scan_repo(root: &Path, packs: &[Pack]) -> anyhow::Result<ScanResult> {
    let sidx = build_sink_index(packs);
    let mut sinks: Vec<Sink> = Vec::new();
    for p in packs {
        for t in &p.tools {
            sinks.push(Sink {
                root,
                items: Vec::new(),
                seen: HashSet::new(),
                pack_id: p.id.clone(),
                pack_ver: p.version,
                tool_id: t.id.clone(),
                classification: t.classification.clone(),
            });
        }
    }

    let mut files_total = 0usize;
    let mut files_scanned = 0usize;
    let mut partial = false;
    let mut surfaces: Vec<String> = Vec::new();
    let mut catalogs = 0usize;
    let mut cand_files = 0usize;
    let mut cand_total = 0usize;
    let mut locale_ci_gate = false;
    let mut parity: HashMap<String, Vec<(String, HashSet<String>)>> = HashMap::new();

    // per-tool path lookups
    for entry in walkdir::WalkDir::new(root).sort_by_file_name().into_iter() {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => {
                partial = true;
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path: PathBuf = entry.path().to_path_buf();
        let name = entry.file_name().to_string_lossy().to_string();
        let rel = sinks
            .first()
            .map(|s| s.rel(&path))
            .unwrap_or_else(|| path.to_string_lossy().to_string());
        if rel.split('/').any(|seg| HARD_DIRS.contains(&seg)) {
            continue;
        }
        files_total += 1;
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        let cat = categorize(&rel, &name);

        // path fingerprints need no content
        for (si, p) in packs.iter().enumerate() {
            for (ti, t) in p.tools.iter().enumerate() {
                let sink = &mut sinks[sidx[si][ti]];
                if t.strong_paths.iter().any(|g| glob_match(g, &rel)) {
                    sink.push("PATH_FINGERPRINT", "strong", &rel, None, &name, "");
                } else if t.medium_paths.iter().any(|g| glob_match(g, &rel)) {
                    sink.push("PATH_FINGERPRINT", "medium", &rel, None, &name, "");
                }
            }
        }

        let read = matches!(
            cat,
            Cat::Manifest
                | Cat::Workflow
                | Cat::Compose
                | Cat::Dockerfile
                | Cat::EnvExample
                | Cat::Catalog
                | Cat::Source
        );
        if !read {
            continue;
        }
        if size > MAX_FILE {
            partial = true;
            continue;
        }
        let content = match fs::read(&path) {
            Ok(c) => c,
            Err(_) => {
                partial = true;
                continue;
            }
        };
        files_scanned += 1;
        let text = String::from_utf8_lossy(&content).to_string();
        let sha = sha16(&content);

        if cat == Cat::Catalog {
            catalogs += 1;
            if ext_of(&name) == Some("json") && size <= MAX_SOURCE_SCAN {
                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                    let mut keys = HashSet::new();
                    flatten_keys(&v, "", &mut keys);
                    let parent = rel
                        .rsplit_once('/')
                        .map(|(d, _)| d.to_string())
                        .unwrap_or_else(|| ".".to_string());
                    parity.entry(parent).or_default().push((name.clone(), keys));
                }
            }
        }

        let mut surface_hit = |s: &str, surfaces: &mut Vec<String>| {
            if !surfaces.iter().any(|x| x == s) {
                surfaces.push(s.to_string());
            }
        };

        match cat {
            Cat::Manifest => {
                if text.contains("\"react\"") || text.contains("'react'") {
                    surface_hit("react", &mut surfaces);
                }
                if text.contains("\"next\"") {
                    surface_hit("next", &mut surfaces);
                }
                if text.contains("\"vue\"") {
                    surface_hit("vue", &mut surfaces);
                }
                if text.contains("\"svelte\"") || text.contains("@sveltejs/") {
                    surface_hit("svelte", &mut surfaces);
                }
                if text.contains("@angular/") {
                    surface_hit("angular", &mut surfaces);
                }
                if name == "pubspec.yaml" {
                    surface_hit("flutter", &mut surfaces);
                }
                if text.contains("com.android.application") {
                    surface_hit("android", &mut surfaces);
                }
                for (si, p) in packs.iter().enumerate() {
                    for (ti, t) in p.tools.iter().enumerate() {
                        let sink = &mut sinks[sidx[si][ti]];
                        for dep in &t.deps {
                            if let Some(i) = text.lines().enumerate().find(|(_, l)| tok_hit(dep, l))
                            {
                                sink.push(
                                    "DEP_FINGERPRINT",
                                    "strong",
                                    &rel,
                                    Some(i.0 + 1),
                                    i.1,
                                    &sha,
                                );
                            }
                        }
                        for cmd in &t.commands {
                            if let Some(i) = text.lines().enumerate().find(|(_, l)| tok_hit(cmd, l))
                            {
                                sink.push(
                                    "COMMAND_FINGERPRINT",
                                    "strong",
                                    &rel,
                                    Some(i.0 + 1),
                                    i.1,
                                    &sha,
                                );
                            }
                        }
                    }
                }
            }
            Cat::Workflow => {
                if locale_gate_re().is_match(&text) {
                    locale_ci_gate = true;
                }
                for (si, p) in packs.iter().enumerate() {
                    for (ti, t) in p.tools.iter().enumerate() {
                        let sink = &mut sinks[sidx[si][ti]];
                        for dep in &t.deps {
                            if let Some(i) = text.lines().enumerate().find(|(_, l)| tok_hit(dep, l))
                            {
                                sink.push(
                                    "DEP_FINGERPRINT",
                                    "strong",
                                    &rel,
                                    Some(i.0 + 1),
                                    i.1,
                                    &sha,
                                );
                            }
                        }
                        for cmd in &t.commands {
                            if let Some(i) = text.lines().enumerate().find(|(_, l)| tok_hit(cmd, l))
                            {
                                sink.push(
                                    "COMMAND_FINGERPRINT",
                                    "strong",
                                    &rel,
                                    Some(i.0 + 1),
                                    i.1,
                                    &sha,
                                );
                            }
                        }
                        for act in &t.ci_actions {
                            if let Some(i) = text.lines().enumerate().find(|(_, l)| tok_hit(act, l))
                            {
                                sink.push(
                                    "CI_FINGERPRINT",
                                    "strong",
                                    &rel,
                                    Some(i.0 + 1),
                                    i.1,
                                    &sha,
                                );
                            }
                        }
                        for ev in &t.env {
                            if let Some(i) = text.lines().enumerate().find(|(_, l)| tok_hit(ev, l))
                            {
                                sink.push(
                                    "ENV_FINGERPRINT",
                                    "medium",
                                    &rel,
                                    Some(i.0 + 1),
                                    i.1,
                                    &sha,
                                );
                            }
                        }
                    }
                }
            }
            Cat::Compose | Cat::Dockerfile => {
                for (si, p) in packs.iter().enumerate() {
                    for (ti, t) in p.tools.iter().enumerate() {
                        let sink = &mut sinks[sidx[si][ti]];
                        for img in &t.docker_images {
                            if let Some(i) = text.lines().enumerate().find(|(_, l)| tok_hit(img, l))
                            {
                                sink.push(
                                    "DOCKER_IMAGE_FINGERPRINT",
                                    "strong",
                                    &rel,
                                    Some(i.0 + 1),
                                    i.1,
                                    &sha,
                                );
                            }
                        }
                        for ev in &t.env {
                            if let Some(i) = text.lines().enumerate().find(|(_, l)| tok_hit(ev, l))
                            {
                                sink.push(
                                    "ENV_FINGERPRINT",
                                    "medium",
                                    &rel,
                                    Some(i.0 + 1),
                                    i.1,
                                    &sha,
                                );
                            }
                        }
                        for cmd in &t.commands {
                            if let Some(i) = text.lines().enumerate().find(|(_, l)| tok_hit(cmd, l))
                            {
                                sink.push(
                                    "COMMAND_FINGERPRINT",
                                    "strong",
                                    &rel,
                                    Some(i.0 + 1),
                                    i.1,
                                    &sha,
                                );
                            }
                        }
                    }
                }
            }
            Cat::EnvExample => {
                for (si, p) in packs.iter().enumerate() {
                    for (ti, t) in p.tools.iter().enumerate() {
                        let sink = &mut sinks[sidx[si][ti]];
                        for ev in &t.env {
                            if let Some(i) = text.lines().enumerate().find(|(_, l)| tok_hit(ev, l))
                            {
                                sink.push(
                                    "ENV_FINGERPRINT",
                                    "medium",
                                    &rel,
                                    Some(i.0 + 1),
                                    i.1,
                                    &sha,
                                );
                            }
                        }
                    }
                }
            }
            Cat::Source => {
                let ext = ext_of(&name);
                // ext-derived surfaces: only iOS is trusted from a bare extension.
                // vue/svelte extensions appear in test fixtures/syntax assets of
                // unrelated repos (measured: sharkdp/bat) — require manifest deps.
                match ext {
                    Some("swift") => surface_hit("ios", &mut surfaces),
                    _ => {}
                }
                if rel.contains(".xcodeproj") || name == "Podfile" {
                    surface_hit("ios", &mut surfaces);
                }
                if rel.ends_with(".kt") || rel.ends_with(".java") {
                    if root.join("AndroidManifest.xml").exists()
                        || walk_contains(root, "AndroidManifest.xml", 4)
                    {
                        surface_hit("android", &mut surfaces);
                    }
                }
                if size <= MAX_SOURCE_SCAN {
                    for (si, p) in packs.iter().enumerate() {
                        for (ti, t) in p.tools.iter().enumerate() {
                            let sink = &mut sinks[sidx[si][ti]];
                            for pat in &t.source_patterns {
                                if let Some(i) = text
                                    .lines()
                                    .enumerate()
                                    .find(|(_, l)| l.contains(pat.as_str()))
                                {
                                    sink.push(
                                        "SOURCE_PATTERN",
                                        "medium",
                                        &rel,
                                        Some(i.0 + 1),
                                        i.1,
                                        &sha,
                                    );
                                }
                            }
                        }
                    }
                    if matches!(
                        ext,
                        Some("tsx") | Some("jsx") | Some("vue") | Some("svelte")
                    ) {
                        let n = jsx_text_re().find_iter(&text).count()
                            + ui_attr_re().find_iter(&text).count();
                        if n > 0 {
                            cand_files += 1;
                            cand_total += n;
                        }
                    }
                } else {
                    partial = true;
                }
            }
            Cat::Manifest
            | Cat::Workflow
            | Cat::Compose
            | Cat::Dockerfile
            | Cat::EnvExample
            | Cat::Catalog
            | Cat::Other => {}
        }
    }

    // locale keyset parity → pain evidence
    {
        let (si, ti) = i18n_standards_slot(packs);
        if let (Some(a), Some(b)) = (si, ti) {
            let idx = sidx[a][b];
            for (dir, files) in &parity {
                if files.len() < 2 {
                    continue;
                }
                let mut sorted: Vec<_> = files.iter().collect();
                sorted.sort_by(|a, b| a.0.cmp(&b.0));
                let (base_name, base_keys) = sorted[0];
                for (name, keys) in sorted.iter().skip(1) {
                    let missing = base_keys.difference(keys).count();
                    if missing > 0 {
                        let excerpt =
                            format!("{missing} key(s) present in {base_name} missing from {name}");
                        sinks[idx].push("PAIN_LOCALE_DRIFT", "medium", dir, None, &excerpt, "");
                    }
                }
            }
        }
    }

    let mut evidence: Vec<Evidence> = Vec::new();
    for s in sinks {
        evidence.extend(s.items);
    }
    evidence.sort_by(|a, b| (&a.pack, &a.tool, &a.path).cmp(&(&b.pack, &b.tool, &b.path)));
    for (i, e) in evidence.iter_mut().enumerate() {
        e.id = format!("ev_{:04}", i + 1);
    }

    let files_total_m = files_total.max(1);
    Ok(ScanResult {
        root_display: root.display().to_string(),
        files_total,
        files_scanned,
        coverage: files_scanned as f64 / files_total_m as f64,
        partial,
        evidence,
        surfaces,
        catalogs,
        candidate_string_files: cand_files,
        candidate_strings: cand_total,
        locale_ci_gate,
        pack_summaries: packs
            .iter()
            .map(|p| format!("{}@v{}", p.id, p.version))
            .collect(),
    })
}

/// per-pack, per-tool sink position (sinks are pushed tool-major, sequential).
fn build_sink_index(packs: &[Pack]) -> Vec<Vec<usize>> {
    let mut out = Vec::with_capacity(packs.len());
    let mut next = 0usize;
    for p in packs {
        let mut per_tool = Vec::with_capacity(p.tools.len());
        for _ in &p.tools {
            per_tool.push(next);
            next += 1;
        }
        out.push(per_tool);
    }
    out
}

fn i18n_standards_slot(packs: &[Pack]) -> (Option<usize>, Option<usize>) {
    for (si, p) in packs.iter().enumerate() {
        if p.id == "i18n" {
            for (ti, t) in p.tools.iter().enumerate() {
                if t.id == "standards" {
                    return (Some(si), Some(ti));
                }
            }
        }
    }
    (None, None)
}

fn walk_contains(root: &Path, name: &str, depth: usize) -> bool {
    walkdir::WalkDir::new(root)
        .max_depth(depth)
        .into_iter()
        .any(|e| {
            e.map(|x| x.file_name().to_string_lossy() == name)
                .unwrap_or(false)
        })
}

#[allow(dead_code)]
fn meta_note(m: Option<&ghfetch::RepoMeta>) -> String {
    match m {
        Some(m) => format!("{} stars={}", m.full_name, m.stars),
        None => "no meta".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scanner::registry::load_pack;

    fn packs() -> Vec<Pack> {
        vec![
            load_pack(Path::new("packs/i18n.yaml")).unwrap(),
            load_pack(Path::new("packs/datainfra.yaml")).unwrap(),
        ]
    }

    #[test]
    fn detects_crowdin_and_noop() {
        let dir = std::env::temp_dir().join(format!("mf_test_{}", std::process::id()));
        let sub = dir.join("repo");
        fs::create_dir_all(sub.join(".github/workflows")).unwrap();
        fs::write(
            sub.join("crowdin.yml"),
            "files:\n  - source: /locales/en.json\n",
        )
        .unwrap();
        fs::write(
            sub.join(".github/workflows/ci.yml"),
            "jobs:\n  t:\n    steps:\n      - uses: actions/checkout@v4\n",
        )
        .unwrap();
        let r = scan_repo(&sub, &packs()).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(r.evidence.iter().any(|e| e.classification == "CROWDIN"
            && e.signal == "PATH_FINGERPRINT"
            && e.strength == "strong"));
        assert_eq!(r.surfaces, Vec::<String>::new());
    }

    #[test]
    fn locale_parity_pain() {
        let dir = std::env::temp_dir().join(format!("mf_test2_{}", std::process::id()));
        let sub = dir.join("repo");
        fs::create_dir_all(sub.join("locales")).unwrap();
        fs::write(sub.join("locales/en.json"), r#"{"a":"1","b":"2"}"#).unwrap();
        fs::write(sub.join("locales/fr.json"), r#"{"a":"1"}"#).unwrap();
        let r = scan_repo(&sub, &packs()).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(r.evidence.iter().any(|e| e.signal == "PAIN_LOCALE_DRIFT"));
    }

    #[test]
    fn no_i18n_counts_candidates() {
        let dir = std::env::temp_dir().join(format!("mf_test3_{}", std::process::id()));
        let sub = dir.join("repo");
        fs::create_dir_all(&sub).unwrap();
        fs::write(
            sub.join("package.json"),
            r#"{"dependencies":{"react":"18.0.0"}}"#,
        )
        .unwrap();
        fs::write(
            sub.join("App.tsx"),
            r#"<div><h1>Welcome Home</h1><input placeholder="Search here" /></div>"#,
        )
        .unwrap();
        let r = scan_repo(&sub, &packs()).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        assert!(r.surfaces.contains(&"react".to_string()));
        assert!(r.candidate_strings >= 2);
        assert!(!r.evidence.iter().any(|e| e.pack == "i18n"));
    }
}
