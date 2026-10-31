//! schema.org `Dataset` extraction: a page in, schema v1 records out.
//!
//! Google Dataset Search has no API; what it indexes is the schema.org/Dataset markup publishers
//! embed in their pages. This module reads that same markup from a page webfold has captured:
//! JSON-LD (`@graph`, arrays, `DataCatalog.dataset`, `@id` references) and microdata. RDFa is not
//! read (webfold has no RDFa parser).
//!
//! Property names are matched on their local name, case-insensitively, so DCAT-flavoured JSON-LD
//! (`dct:title`, `dcat:distribution`, `dcat:downloadURL`, `dcat:keyword`) lands in the same fields
//! as the schema.org spelling. Nothing is invented: a property the page does not state is `null`.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use super::markup;
use super::record::{
    classify_licence, truncate_chars, Access, DatasetRecord, FileEntry, Licence, Provenance,
    DESCRIPTION_MAX_CHARS,
};

/// Hard bounds so one hostile page cannot make extraction unbounded.
const MAX_DATASETS_PER_PAGE: usize = 500;
const MAX_FILES_PER_DATASET: usize = 1000;
const MAX_DEPTH: usize = 64;

/// Where a page came from, and (when it was written to a WARC) which record holds it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageCapture {
    pub page_url: String,
    pub retrieved_at: Option<String>,
    pub http_status: Option<u16>,
    /// Lowercase hex SHA-256 of the response body.
    pub response_sha256: Option<String>,
    pub record_id: Option<String>,
    /// WARC path relative to the archive root.
    pub warc_file: Option<String>,
    pub offset: Option<u64>,
    pub length: Option<u64>,
    pub payload_digest: Option<String>,
}

impl PageCapture {
    /// The `discovered_via` string: `webfold-capture page=<url> record=<id> warc=<rel> offset=<n>
    /// length=<n> digest=<d>` (space-separated `key=value`, spaces inside a value as `%20`), or
    /// `webfold-page page=<url>` when the page was not archived.
    pub fn discovered_via(&self) -> String {
        let enc = |s: &str| s.replace('%', "%25").replace(' ', "%20");
        let mut out = String::from(if self.record_id.is_some() {
            "webfold-capture"
        } else {
            "webfold-page"
        });
        out.push_str(&format!(" page={}", enc(&self.page_url)));
        if let Some(v) = &self.record_id {
            out.push_str(&format!(" record={}", enc(v)));
        }
        if let Some(v) = &self.warc_file {
            out.push_str(&format!(" warc={}", enc(v)));
        }
        if let Some(v) = self.offset {
            out.push_str(&format!(" offset={v}"));
        }
        if let Some(v) = self.length {
            out.push_str(&format!(" length={v}"));
        }
        if let Some(v) = &self.payload_digest {
            out.push_str(&format!(" digest={}", enc(v)));
        }
        out
    }

    /// Inverse of [`discovered_via`](Self::discovered_via). `None` for any other string.
    pub fn parse_discovered_via(s: &str) -> Option<Self> {
        let mut parts = s.split_whitespace();
        let head = parts.next()?;
        if head != "webfold-capture" && head != "webfold-page" {
            return None;
        }
        let dec = |v: &str| v.replace("%20", " ").replace("%25", "%");
        let mut c = Self::default();
        for p in parts {
            let (k, v) = p.split_once('=')?;
            match k {
                "page" => c.page_url = dec(v),
                "record" => c.record_id = Some(dec(v)),
                "warc" => c.warc_file = Some(dec(v)),
                "offset" => c.offset = v.parse().ok(),
                "length" => c.length = v.parse().ok(),
                "digest" => c.payload_digest = Some(dec(v)),
                _ => {}
            }
        }
        (!c.page_url.is_empty()).then_some(c)
    }
}

/// What the extractor saw on one page, including what it could not read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExtractReport {
    pub jsonld_blocks: usize,
    pub jsonld_malformed: usize,
    pub microdata_items: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Extraction {
    pub records: Vec<DatasetRecord>,
    pub report: ExtractReport,
}

/// Extract every schema.org Dataset from `html`. JSON-LD datasets come first, then microdata ones;
/// a dataset the page states twice (same record id) is kept once. Never panics on bad input.
pub fn extract_datasets(html: &str, page: &PageCapture) -> Extraction {
    let mut out = Extraction::default();
    let mut nodes: Vec<Value> = Vec::new();
    for block in markup::jsonld_blocks(html) {
        out.report.jsonld_blocks += 1;
        match block.and_then(|b| {
            serde_json::from_str::<Value>(&b).map_err(|e| format!("malformed JSON-LD: {e}"))
        }) {
            Ok(v) => nodes.push(v),
            Err(e) => {
                out.report.jsonld_malformed += 1;
                out.report.errors.push(e);
            }
        }
    }
    let micro = markup::microdata_items(html);
    out.report.microdata_items = micro.len();
    nodes.extend(micro);

    let mut seen: HashSet<String> = HashSet::new();
    for root in &nodes {
        let graph = Graph::new(root);
        let mut found: Vec<&Map<String, Value>> = Vec::new();
        collect(root, 0, &mut found);
        for m in found {
            if out.records.len() >= MAX_DATASETS_PER_PAGE {
                out.report
                    .errors
                    .push(format!("stopped at {MAX_DATASETS_PER_PAGE} datasets"));
                return out;
            }
            let rec = to_record(m, &graph, page, out.records.len());
            if seen.insert(rec.id.clone()) {
                out.records.push(rec);
            }
        }
    }
    out
}

fn local_name(s: &str) -> &str {
    s.rsplit([':', '#', '/']).next().unwrap_or(s)
}

fn is_dataset(m: &Map<String, Value>) -> bool {
    let ty = |v: &Value| {
        v.as_str()
            .is_some_and(|s| local_name(s).eq_ignore_ascii_case("Dataset"))
    };
    m.get("@type").is_some_and(|t| match t {
        Value::Array(a) => a.iter().any(ty),
        other => ty(other),
    })
}

/// Collect every Dataset object under `v`, however nested (`@graph`, arrays, `DataCatalog.dataset`).
fn collect<'a>(v: &'a Value, depth: usize, out: &mut Vec<&'a Map<String, Value>>) {
    if depth > MAX_DEPTH || out.len() > MAX_DATASETS_PER_PAGE {
        return;
    }
    match v {
        Value::Array(a) => a.iter().for_each(|x| collect(x, depth + 1, out)),
        Value::Object(m) => {
            if is_dataset(m) {
                out.push(m);
            }
            m.values().for_each(|x| collect(x, depth + 1, out));
        }
        _ => {}
    }
}

/// `@id` -> node, so `{"@id": "#dist1"}` references inside one JSON-LD document resolve.
struct Graph<'a> {
    by_id: HashMap<&'a str, &'a Value>,
}

impl<'a> Graph<'a> {
    fn new(root: &'a Value) -> Self {
        let mut g = Graph {
            by_id: HashMap::new(),
        };
        g.index(root, 0);
        g
    }

    fn index(&mut self, v: &'a Value, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        match v {
            Value::Array(a) => a.iter().for_each(|x| self.index(x, depth + 1)),
            Value::Object(m) => {
                if let (Some(id), true) = (m.get("@id").and_then(Value::as_str), m.len() > 1) {
                    self.by_id.entry(id).or_insert(v);
                }
                m.values().for_each(|x| self.index(x, depth + 1));
            }
            _ => {}
        }
    }

    /// A bare `{"@id": ...}` reference replaced by the node it names, when the document has it.
    fn deref(&self, v: &'a Value) -> &'a Value {
        match v {
            Value::Object(m) if m.len() == 1 => m
                .get("@id")
                .and_then(Value::as_str)
                .and_then(|id| self.by_id.get(id).copied())
                .unwrap_or(v),
            _ => v,
        }
    }
}

/// Values of every property of `m` whose local name matches one of `names` (case-insensitive),
/// arrays flattened and `@id` references resolved.
fn prop<'a>(m: &'a Map<String, Value>, g: &Graph<'a>, names: &[&str]) -> Vec<&'a Value> {
    let mut out = Vec::new();
    for (k, v) in m {
        if k.starts_with('@') || !names.iter().any(|n| local_name(k).eq_ignore_ascii_case(n)) {
            continue;
        }
        match v {
            Value::Array(a) => out.extend(a.iter().map(|x| g.deref(x))),
            other => out.push(g.deref(other)),
        }
    }
    out
}

/// A scalar rendering of `v`: strings, numbers, booleans, `{"@value"}`, or an object's
/// `name`/`url`/`@id`.
fn scalar(v: &Value, g: &Graph<'_>) -> Option<String> {
    match v {
        Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Object(m) => {
            if let Some(x) = m.get("@value") {
                return scalar(x, g);
            }
            for key in ["name", "url", "label", "@id"] {
                let vals = prop(m, g, &[key]);
                if let Some(s) = vals.iter().find_map(|x| match x {
                    Value::Object(_) => None,
                    other => scalar(other, g),
                }) {
                    return Some(s);
                }
                if key == "@id" {
                    if let Some(s) = m.get("@id").and_then(Value::as_str) {
                        return Some(s.to_string());
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn scalars(vals: &[&Value], g: &Graph<'_>) -> Vec<String> {
    vals.iter().filter_map(|v| scalar(v, g)).collect()
}

fn first(m: &Map<String, Value>, g: &Graph<'_>, names: &[&str]) -> Option<String> {
    scalars(&prop(m, g, names), g).into_iter().next()
}

fn unique(items: Vec<String>) -> Option<Vec<String>> {
    let mut seen = HashSet::new();
    let v: Vec<String> = items
        .into_iter()
        .filter(|s| seen.insert(s.clone()))
        .collect();
    (!v.is_empty()).then_some(v)
}

/// `"1.5 GB"`, `"12345"`, `"12 KiB"`, `"3MB"` -> bytes. Decimal units for KB/MB/GB/TB, binary for
/// KiB/MiB/GiB/TiB. `None` when the text is not a size.
pub fn parse_size(s: &str) -> Option<u64> {
    let s = s.trim().replace(',', "");
    let split = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let n: f64 = num.parse().ok()?;
    let mult: f64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" | "byte" | "bytes" => 1.0,
        "kb" | "k" => 1e3,
        "mb" | "m" => 1e6,
        "gb" | "g" => 1e9,
        "tb" | "t" => 1e12,
        "kib" => 1024.0,
        "mib" => 1024.0 * 1024.0,
        "gib" => 1024.0 * 1024.0 * 1024.0,
        "tib" => 1024.0_f64.powi(4),
        _ => return None,
    };
    let bytes = n * mult;
    (bytes.is_finite() && bytes >= 0.0 && bytes < 1.8e19).then(|| bytes.round() as u64)
}

/// A DOI in any of its URL spellings -> `doi:10.x/y` (lowercased: DOIs are case-insensitive).
fn normalise_identifier(raw: &str) -> String {
    let r = raw.trim();
    let lower = r.to_ascii_lowercase();
    for p in [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "doi:",
    ] {
        if let Some(rest) = lower.strip_prefix(p) {
            return format!("doi:{rest}");
        }
    }
    r.to_string()
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_alphanumeric() {
            out.extend(c.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    truncate_chars(out.trim_end_matches('-'), 80)
}

fn to_record(
    m: &Map<String, Value>,
    g: &Graph<'_>,
    page: &PageCapture,
    ordinal: usize,
) -> DatasetRecord {
    let title = first(m, g, &["name", "title", "headline"]);
    let description = first(m, g, &["description", "abstract"])
        .map(|d| truncate_chars(&d, DESCRIPTION_MAX_CHARS));
    let own_url = first(m, g, &["url"]).filter(|u| u.starts_with("http"));
    let at_id_url = m
        .get("@id")
        .and_then(Value::as_str)
        .filter(|u| u.starts_with("http"));

    // Identity: a stated identifier (DOI first), else the dataset's own URL, else page + name.
    // Only a DOI or an absolute URL is globally unique; a bare `12345` identifier is not.
    let mut identifiers = scalars(&prop(m, g, &["identifier"]), g);
    identifiers.extend(scalars(&prop(m, g, &["sameAs"]), g));
    let identifiers: Vec<String> = identifiers
        .iter()
        .map(|s| normalise_identifier(s))
        .collect();
    let ident = identifiers
        .iter()
        .find(|s| s.starts_with("doi:"))
        .or_else(|| identifiers.iter().find(|s| s.starts_with("http")))
        .cloned();
    let base = ident
        .or_else(|| own_url.clone())
        .or_else(|| at_id_url.map(str::to_string))
        .unwrap_or_else(
            || match title.as_deref().map(slug).filter(|s| !s.is_empty()) {
                Some(s) => format!("{}#{s}", page.page_url),
                None => format!("{}#dataset-{ordinal}", page.page_url),
            },
        );

    let licence_raw = {
        // A licence object is read by its URL first (a name like "CC BY 4.0" classifies less
        // reliably), then its name. Prefer a URL overall.
        let all: Vec<String> = prop(m, g, &["license", "licence"])
            .into_iter()
            .filter_map(|v| match v {
                Value::Object(o) => first(o, g, &["url"])
                    .or_else(|| o.get("@id").and_then(Value::as_str).map(str::to_string))
                    .or_else(|| first(o, g, &["name"])),
                other => scalar(other, g),
            })
            .collect();
        all.iter()
            .find(|s| s.starts_with("http"))
            .or_else(|| all.first())
            .cloned()
    };
    let (spdx, class) = licence_raw
        .as_deref()
        .map_or((None, "unknown"), classify_licence);

    let mut files: Vec<FileEntry> = Vec::new();
    let mut formats: Vec<String> = scalars(&prop(m, g, &["encodingFormat", "fileFormat"]), g);
    let mut all_sized = true;
    for d in prop(m, g, &["distribution"])
        .into_iter()
        .take(MAX_FILES_PER_DATASET)
    {
        match d {
            Value::Object(dm) => {
                formats.extend(scalars(
                    &prop(
                        dm,
                        g,
                        &["encodingFormat", "format", "mediaType", "fileFormat"],
                    ),
                    g,
                ));
                let path = first(dm, g, &["contentUrl", "downloadURL", "accessURL", "url"])
                    .or_else(|| dm.get("@id").and_then(Value::as_str).map(str::to_string));
                let Some(path) = path else { continue };
                let size = first(dm, g, &["contentSize", "byteSize", "fileSize"])
                    .and_then(|s| parse_size(&s));
                all_sized &= size.is_some();
                files.push(FileEntry {
                    path,
                    size,
                    sha256: first(dm, g, &["sha256"]),
                });
            }
            other => {
                if let Some(path) = scalar(other, g).filter(|s| s.starts_with("http")) {
                    all_sized = false;
                    files.push(FileEntry {
                        path,
                        size: None,
                        sha256: None,
                    });
                }
            }
        }
    }
    let size_bytes = if !files.is_empty() && all_sized {
        files
            .iter()
            .try_fold(0u64, |acc, f| acc.checked_add(f.size?))
    } else {
        None
    };

    // keywords, plus the schema.org properties v1 has no field for, as prefixed tags.
    let mut tags: Vec<String> = Vec::new();
    for kw in scalars(&prop(m, g, &["keywords", "keyword"]), g) {
        tags.extend(
            kw.split(',')
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty()),
        );
    }
    for (label, names) in [
        ("creator", &["creator", "author"][..]),
        ("temporal", &["temporalCoverage"][..]),
        ("variable", &["variableMeasured"][..]),
    ] {
        tags.extend(
            scalars(&prop(m, g, names), g)
                .into_iter()
                .map(|v| format!("{label}:{v}")),
        );
    }

    DatasetRecord {
        source: "schema-org".into(),
        id: format!("so:{base}"),
        kind: "dataset".into(),
        title,
        description,
        url: own_url
            .or_else(|| at_id_url.map(str::to_string))
            .or_else(|| Some(page.page_url.clone())),
        licence: Licence {
            raw: licence_raw,
            spdx,
            class: class.into(),
        },
        access: Access::default(),
        revision: None,
        size_bytes,
        files: (!files.is_empty()).then_some(files),
        formats: unique(formats),
        modalities: None,
        languages: unique(scalars(&prop(m, g, &["inLanguage", "language"]), g)),
        tags: unique(tags),
        downloads: None,
        likes: None,
        updated_at: first(m, g, &["dateModified", "modified"]),
        retrieved_at: page.retrieved_at.clone(),
        discovered_via: Some(page.discovered_via()),
        provenance: Provenance {
            query: None,
            endpoint: Some(page.page_url.clone()),
            http_status: page.http_status,
            response_sha256: page.response_sha256.clone(),
        },
    }
}

#[cfg(test)]
mod tests;
