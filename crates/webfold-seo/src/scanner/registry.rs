//! Versioned fingerprint pack registry + path glob matching.

use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Deserialize, Clone)]
pub struct Pack {
    pub id: String,
    pub version: u32,
    #[serde(default)]
    pub classes: Vec<String>,
    pub tools: Vec<Tool>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct Tool {
    pub id: String,
    pub label: String,
    pub classification: String,
    #[serde(default)]
    pub strong_paths: Vec<String>,
    #[serde(default)]
    pub medium_paths: Vec<String>,
    #[serde(default)]
    pub deps: Vec<String>,
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub env: Vec<String>,
    #[serde(default)]
    pub ci_actions: Vec<String>,
    #[serde(default)]
    pub docker_images: Vec<String>,
    #[serde(default)]
    pub source_patterns: Vec<String>,
}

pub fn load_pack(path: &Path) -> anyhow::Result<Pack> {
    let text = std::fs::read_to_string(path)?;
    let pack: Pack = serde_yaml::from_str(&text)?;
    anyhow::ensure!(!pack.tools.is_empty(), "pack {} has no tools", pack.id);
    Ok(pack)
}

/// Glob match against a repo-relative path. Supports `**` (any dirs),
/// and `*` within one segment. Case-sensitive.
pub fn glob_match(pat: &str, path: &str) -> bool {
    let ps: Vec<&str> = pat.split('/').collect();
    let vs: Vec<&str> = path.split('/').collect();
    match_rec(&ps, &vs)
}

fn match_rec(p: &[&str], v: &[&str]) -> bool {
    if p.is_empty() {
        return v.is_empty();
    }
    if p[0] == "**" {
        (0..=v.len()).any(|i| match_rec(&p[1..], &v[i..]))
    } else {
        !v.is_empty() && seg_match(p[0], v[0]) && match_rec(&p[1..], &v[1..])
    }
}

fn seg_match(pat: &str, s: &str) -> bool {
    let pc: Vec<char> = pat.chars().collect();
    let sc: Vec<char> = s.chars().collect();
    fn rec(p: &[char], s: &[char]) -> bool {
        if p.is_empty() {
            return s.is_empty();
        }
        if p[0] == '*' {
            // '*' stays within one path segment: never cross '/'
            for i in 0..=s.len() {
                if i > 0 && s[i - 1] == '/' {
                    break;
                }
                if rec(&p[1..], &s[i..]) {
                    return true;
                }
            }
            false
        } else {
            !s.is_empty() && p[0] == s[0] && rec(&p[1..], &s[1..])
        }
    }
    rec(&pc, &sc)
}

/// Dependency/command token hit: `ns/*` and `ns/` are prefix matches.
pub fn tok_hit(tok: &str, hay: &str) -> bool {
    if let Some(ns) = tok.strip_suffix("/*") {
        return hay.contains(ns);
    }
    if let Some(ns) = tok.strip_suffix('/') {
        return hay.contains(ns);
    }
    hay.contains(tok)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_star_star() {
        assert!(glob_match("**/i18n.json", "packages/app/i18n.json"));
        assert!(glob_match("**/i18n.json", "i18n.json"));
        assert!(!glob_match("**/i18n.json", "a/i18n.json.bak"));
    }

    #[test]
    fn glob_wild_segments() {
        assert!(glob_match("**/tolgee.config.*", "cfg/tolgee.config.js"));
        assert!(glob_match(
            "res/values-*/strings.xml",
            "res/values-fr/strings.xml"
        ));
        assert!(!glob_match(
            "res/values-*/strings.xml",
            "app/res/values-fr/strings.xml"
        ));
        assert!(glob_match(
            "**/*.lproj/Localizable.strings",
            "iOS/en.lproj/Localizable.strings"
        ));
    }

    #[test]
    fn glob_no_cross_slash() {
        assert!(!seg_match("*.json", "a/b.json"));
        assert!(seg_match("*.json", "b.json"));
    }

    #[test]
    fn token_hits() {
        assert!(tok_hit("@tolgee/*", "\"@tolgee/react\""));
        assert!(tok_hit("go.temporal.io/", "go.temporal.io/sdk"));
        assert!(tok_hit("i18next", "deps: i18next"));
        assert!(!tok_hit("@tolgee/*", "\"tolgee\""));
    }

    #[test]
    fn pack_loads() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let p = load_pack(&root.join("assets/packs/i18n.yaml")).expect("pack loads");
        assert_eq!(p.id, "i18n");
        assert!(p.tools.iter().any(|t| t.id == "crowdin"));
    }
}
