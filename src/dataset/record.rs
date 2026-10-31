//! The dataset catalog record, schema v1.
//!
//! The same record is produced by corpusforge's providers (Hugging Face, Kaggle, NVIDIA,
//! pirateface.co) and by webfold's schema.org extractor, so a consumer reads one shape. Fields a
//! source does not state are `null`; nothing is inferred. List fields (`formats`, `languages`,
//! `tags`, `modalities`, `files`) are `null` when the source says nothing and an array when it does.
//!
//! Records that arrive from another producer are carried as raw `serde_json::Value` (see
//! [`validate_v1`]), not re-modelled, so a field this crate does not know survives a search.

use serde_json::{json, Value};

pub const SCHEMA_VERSION: u64 = 1;
/// `description` is cut to this many characters (schema v1).
pub const DESCRIPTION_MAX_CHARS: usize = 2000;

/// The `source` values schema v1 allows.
pub const SOURCES: [&str; 6] = [
    "huggingface",
    "kaggle",
    "nvidia-ngc",
    "nvidia-hf",
    "pirateface",
    "schema-org",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Licence {
    pub raw: Option<String>,
    pub spdx: Option<String>,
    /// `open` | `restricted` | `noncommercial` | `unknown`.
    pub class: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Access {
    /// `true`/`false` or the strings `"auto"`/`"manual"`; `None` is unknown.
    pub gated: Option<Value>,
    pub auth_required: Option<bool>,
    pub terms_acceptance: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FileEntry {
    pub path: String,
    pub size: Option<u64>,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Provenance {
    pub query: Option<String>,
    pub endpoint: Option<String>,
    pub http_status: Option<u16>,
    /// Lowercase hex SHA-256 of the response body the record was read from.
    pub response_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DatasetRecord {
    pub source: String,
    pub id: String,
    pub kind: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub url: Option<String>,
    pub licence: Licence,
    pub access: Access,
    pub revision: Option<String>,
    pub size_bytes: Option<u64>,
    pub files: Option<Vec<FileEntry>>,
    pub formats: Option<Vec<String>>,
    pub modalities: Option<Vec<String>>,
    pub languages: Option<Vec<String>>,
    pub tags: Option<Vec<String>>,
    pub downloads: Option<u64>,
    pub likes: Option<u64>,
    pub updated_at: Option<String>,
    pub retrieved_at: Option<String>,
    pub discovered_via: Option<String>,
    pub provenance: Provenance,
}

impl DatasetRecord {
    pub fn to_json(&self) -> Value {
        let files = self.files.as_ref().map(|fs| {
            fs.iter()
                .map(|f| json!({ "path": f.path, "size": f.size, "sha256": f.sha256 }))
                .collect::<Vec<_>>()
        });
        json!({
            "schema": SCHEMA_VERSION,
            "source": self.source,
            "id": self.id,
            "kind": self.kind,
            "title": self.title,
            "description": self.description,
            "url": self.url,
            "licence": {
                "raw": self.licence.raw,
                "spdx": self.licence.spdx,
                "class": self.licence.class,
            },
            "access": {
                "gated": self.access.gated,
                "auth_required": self.access.auth_required,
                "terms_acceptance": self.access.terms_acceptance,
            },
            "revision": self.revision,
            "size_bytes": self.size_bytes,
            "files": files,
            "formats": self.formats,
            "modalities": self.modalities,
            "languages": self.languages,
            "tags": self.tags,
            "downloads": self.downloads,
            "likes": self.likes,
            "updated_at": self.updated_at,
            "retrieved_at": self.retrieved_at,
            "discovered_via": self.discovered_via,
            "provenance": {
                "query": self.provenance.query,
                "endpoint": self.provenance.endpoint,
                "http_status": self.provenance.http_status,
                "response_sha256": self.provenance.response_sha256,
            },
        })
    }

    /// Parse a v1 record. Strict about `schema`, `source`, `id` and `kind`; every other field may
    /// be absent or null.
    pub fn from_json(v: &Value) -> Result<Self, String> {
        validate_v1(v)?;
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        let strs = |val: Option<&Value>| -> Option<Vec<String>> {
            val.and_then(Value::as_array).map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
        };
        let lic = v.get("licence").unwrap_or(&Value::Null);
        let acc = v.get("access").unwrap_or(&Value::Null);
        let prov = v.get("provenance").unwrap_or(&Value::Null);
        let files = v.get("files").and_then(Value::as_array).map(|a| {
            a.iter()
                .filter_map(|f| {
                    Some(FileEntry {
                        path: f.get("path")?.as_str()?.to_string(),
                        size: f.get("size").and_then(Value::as_u64),
                        sha256: f.get("sha256").and_then(Value::as_str).map(str::to_string),
                    })
                })
                .collect()
        });
        Ok(Self {
            source: s("source").unwrap_or_default(),
            id: s("id").unwrap_or_default(),
            kind: s("kind").unwrap_or_default(),
            title: s("title"),
            description: s("description"),
            url: s("url"),
            licence: Licence {
                raw: lic.get("raw").and_then(Value::as_str).map(str::to_string),
                spdx: lic.get("spdx").and_then(Value::as_str).map(str::to_string),
                class: lic
                    .get("class")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_string(),
            },
            access: Access {
                gated: acc.get("gated").filter(|g| !g.is_null()).cloned(),
                auth_required: acc.get("auth_required").and_then(Value::as_bool),
                terms_acceptance: acc.get("terms_acceptance").and_then(Value::as_bool),
            },
            revision: s("revision"),
            size_bytes: v.get("size_bytes").and_then(Value::as_u64),
            files,
            formats: strs(v.get("formats")),
            modalities: strs(v.get("modalities")),
            languages: strs(v.get("languages")),
            tags: strs(v.get("tags")),
            downloads: v.get("downloads").and_then(Value::as_u64),
            likes: v.get("likes").and_then(Value::as_u64),
            updated_at: s("updated_at"),
            retrieved_at: s("retrieved_at"),
            discovered_via: s("discovered_via"),
            provenance: Provenance {
                query: prov
                    .get("query")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                endpoint: prov
                    .get("endpoint")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                http_status: prov
                    .get("http_status")
                    .and_then(Value::as_u64)
                    .and_then(|n| u16::try_from(n).ok()),
                response_sha256: prov
                    .get("response_sha256")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            },
        })
    }
}

/// Check the parts of schema v1 a consumer keys on: `schema == 1`, a known `source`, a non-empty
/// `id`, `kind` of `dataset` or `model`. Used on records read from the archive and on records
/// returned by an external provider, which are passed through untouched when they pass.
pub fn validate_v1(v: &Value) -> Result<(), String> {
    if v.get("schema").and_then(Value::as_u64) != Some(SCHEMA_VERSION) {
        return Err("schema must be 1".into());
    }
    match v.get("source").and_then(Value::as_str) {
        Some(s) if SOURCES.contains(&s) => {}
        other => return Err(format!("unknown source {other:?}")),
    }
    match v.get("id").and_then(Value::as_str) {
        Some(s) if !s.is_empty() => {}
        _ => return Err("id must be a non-empty string".into()),
    }
    match v.get("kind").and_then(Value::as_str) {
        Some("dataset" | "model") => Ok(()),
        other => Err(format!("kind must be dataset or model, got {other:?}")),
    }
}

/// Cut `s` to at most `max` characters on a character boundary.
pub fn truncate_chars(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => s[..i].to_string(),
        None => s.to_string(),
    }
}

/// Map a licence string or URL to `(spdx, class)`. Recognises the common open-data licences;
/// anything else is `(None, "unknown")` and the raw text is kept by the caller.
pub fn classify_licence(raw: &str) -> (Option<String>, &'static str) {
    let l = raw.trim().to_ascii_lowercase();
    let l = l
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.")
        .trim_end_matches('/');
    let has = |needle: &str| l.contains(needle);
    let ver = |default: &str| -> String {
        // "…/by/4.0", "cc-by-4.0", "cc by 4.0" -> "4.0"
        for v in ["4.0", "3.0", "2.5", "2.0", "1.0"] {
            if has(v) {
                return v.to_string();
            }
        }
        default.to_string()
    };
    if has("creativecommons.org/publicdomain/zero")
        || l == "cc0"
        || has("cc0-1.0")
        || l == "cc-zero"
    {
        return (Some("CC0-1.0".into()), "open");
    }
    let cc = has("creativecommons.org/licenses/") || l.starts_with("cc-") || l.starts_with("cc ");
    if cc {
        let nc = has("-nc") || has("/by-nc") || has(" nc") || has("by-nc");
        let nd = has("-nd") || has("by-nd") || has(" nd");
        let sa = has("-sa") || has("by-sa") || has(" sa");
        let mut spdx = String::from("CC-BY");
        if nc {
            spdx.push_str("-NC");
        }
        if nd {
            spdx.push_str("-ND");
        }
        if sa {
            spdx.push_str("-SA");
        }
        spdx.push('-');
        spdx.push_str(&ver("4.0"));
        let class = if nc {
            "noncommercial"
        } else if nd {
            "restricted"
        } else {
            "open"
        };
        return (Some(spdx), class);
    }
    if has("opendatacommons.org/licenses/by") || l.starts_with("odc-by") {
        return (Some("ODC-By-1.0".into()), "open");
    }
    if has("opendatacommons.org/licenses/odbl") || l.starts_with("odbl") {
        return (Some("ODbL-1.0".into()), "open");
    }
    if has("opendatacommons.org/licenses/pddl") || l.starts_with("pddl") {
        return (Some("PDDL-1.0".into()), "open");
    }
    if has("opensource.org/licenses/mit") || l == "mit" || l == "mit license" {
        return (Some("MIT".into()), "open");
    }
    if has("apache.org/licenses/license-2.0") || l == "apache-2.0" || l == "apache 2.0" {
        return (Some("Apache-2.0".into()), "open");
    }
    if has("usa.gov/publicdomain") || has("usa.gov/government-works") || l == "us-pd" {
        return (None, "open");
    }
    (None, "unknown")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> DatasetRecord {
        DatasetRecord {
            source: "schema-org".into(),
            id: "so:doi:10.5281/zenodo.1".into(),
            kind: "dataset".into(),
            title: Some("T".into()),
            description: None,
            url: Some("https://example.org/d".into()),
            licence: Licence {
                raw: Some("CC-BY-4.0".into()),
                spdx: Some("CC-BY-4.0".into()),
                class: "open".into(),
            },
            access: Access::default(),
            revision: None,
            size_bytes: Some(10),
            files: Some(vec![FileEntry {
                path: "https://example.org/a.csv".into(),
                size: Some(10),
                sha256: None,
            }]),
            formats: Some(vec!["text/csv".into()]),
            modalities: None,
            languages: None,
            tags: Some(vec!["a".into()]),
            downloads: None,
            likes: None,
            updated_at: Some("2024-01-01".into()),
            retrieved_at: Some("2025-01-01T00:00:00+00:00".into()),
            discovered_via: Some("webfold-capture page=https://example.org/p".into()),
            provenance: Provenance {
                query: None,
                endpoint: Some("https://example.org/p".into()),
                http_status: Some(200),
                response_sha256: Some("ab".repeat(32)),
            },
        }
    }

    #[test]
    fn record_round_trips_through_json() {
        let r = sample();
        let v = r.to_json();
        assert_eq!(v["schema"], 1);
        assert!(v["description"].is_null() && v["modalities"].is_null());
        assert_eq!(DatasetRecord::from_json(&v).unwrap(), r);
        // and through text
        let again: Value = serde_json::from_str(&v.to_string()).unwrap();
        assert_eq!(DatasetRecord::from_json(&again).unwrap(), r);
    }

    #[test]
    fn validation_rejects_bad_records() {
        assert!(validate_v1(&json!({"schema": 2})).is_err());
        let mut v = sample().to_json();
        v["source"] = json!("elsewhere");
        assert!(validate_v1(&v).is_err());
        let mut v = sample().to_json();
        v["id"] = json!("");
        assert!(validate_v1(&v).is_err());
    }

    #[test]
    fn truncation_respects_char_boundaries() {
        assert_eq!(truncate_chars("héllo", 2), "hé");
        assert_eq!(truncate_chars("abc", 10), "abc");
    }

    #[test]
    fn licences_classify() {
        let c = |s: &str| classify_licence(s);
        assert_eq!(
            c("https://creativecommons.org/licenses/by/4.0/"),
            (Some("CC-BY-4.0".into()), "open")
        );
        assert_eq!(
            c("https://creativecommons.org/licenses/by-nc-sa/4.0/"),
            (Some("CC-BY-NC-SA-4.0".into()), "noncommercial")
        );
        assert_eq!(
            c("https://creativecommons.org/licenses/by-nd/3.0/").1,
            "restricted"
        );
        assert_eq!(
            c("https://creativecommons.org/publicdomain/zero/1.0/"),
            (Some("CC0-1.0".into()), "open")
        );
        assert_eq!(
            c("https://opendatacommons.org/licenses/odbl/1.0/")
                .0
                .as_deref(),
            Some("ODbL-1.0")
        );
        assert_eq!(c("Some bespoke terms"), (None, "unknown"));
    }
}
