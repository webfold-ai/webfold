//! Flattens one page's JSON-LD into typed nodes and `@id` references, with depth and size bounds.
//! Every other schema rule reads the page through `Doc`, so malformed markup only adds findings.

use super::jsonld;
use super::micro;
use super::rdfa;
use crate::seo_audit::CrawledPage;
use serde_json::{Map, Value};

/// One JSON object from the markup.
pub type Obj = Map<String, Value>;

pub const ARTICLE: &[&str] = &["Article", "NewsArticle", "BlogPosting"];
pub const LOCAL: &[&str] = &[
    "LocalBusiness",
    "Restaurant",
    "Store",
    "Hotel",
    "Dentist",
    "MedicalBusiness",
    "LegalService",
    "AutomotiveBusiness",
];
pub const ORG: &[&str] = &["Organization", "Corporation", "NewsMediaOrganization"];
pub const PERSON: &[&str] = &["Person"];
pub const WEBSITE: &[&str] = &["WebSite"];

const MAX_DEPTH: usize = 24;
const MAX_ITEMS: usize = 4096;

/// One page's structured data after parsing and flattening: JSON-LD from the static HTML and the
/// rendered DOM, microdata and RDFa Lite from both. Rules read every source the same way.
#[derive(Default)]
pub struct Doc {
    pub url: String,
    /// JSON-LD blocks found, in the static HTML or the rendered DOM, skipped ones excluded.
    pub blocks: usize,
    /// JSON-LD blocks only the rendered DOM has (added by script after load).
    pub injected: usize,
    /// Microdata and RDFa items (nested included) from either source.
    pub items: usize,
    /// Microdata faults read from the static HTML.
    pub micro_faults: micro::Faults,
    /// Parse error for each block that is not JSON.
    pub bad_json: Vec<String>,
    /// Blocks whose root is neither an object nor an array.
    pub bad_root: usize,
    /// Parsed blocks with no schema.org `@context`.
    pub no_context: usize,
    /// Root objects and `@graph` members that have properties but no `@type`.
    pub untyped: usize,
    /// Every object with `@type` or `@id`, nested objects included.
    pub nodes: Vec<Obj>,
    /// The page's own entities: top-level objects and `@graph` members with `@type`. Nested
    /// helper objects (offers, list items, publishers) are left out.
    pub top: Vec<Obj>,
    /// `{"@id": ...}`-only references, as (property name, id).
    pub refs: Vec<(String, String)>,
    /// Every string value of the JSON-LD blocks, in document order, at most `MAX_ITEMS`.
    pub strings: Vec<String>,
}

impl Doc {
    /// The page's structured data. `rendered` is the DOM after scripts ran, when the engine
    /// produced one; blocks and items already in the static HTML are not counted twice.
    pub fn parse(page: &CrawledPage, rendered: Option<&str>) -> Doc {
        let mut doc = Doc {
            url: page.url.clone(),
            ..Doc::default()
        };
        let mut known = Known::default();
        let mut json = jsonld::blocks(&page.html);
        if json.blocks.is_empty() && json.skipped == 0 {
            json = jsonld::recorded(page);
        }
        doc.add_json(json, &mut known);
        let m = micro::read(&page.html);
        doc.micro_faults = m.faults.clone();
        for v in &m.items {
            doc.add_item(v, &mut known);
        }
        let r = rdfa::read(&page.html);
        for v in &r.items {
            doc.add_item(v, &mut known);
        }
        if let Some(rendered) = rendered {
            let before = doc.blocks;
            doc.add_json(jsonld::blocks(rendered), &mut known);
            doc.injected = doc.blocks - before;
            for v in micro::read(rendered)
                .items
                .iter()
                .chain(rdfa::read(rendered).items.iter())
            {
                doc.add_item(v, &mut known);
            }
        }
        doc
    }

    /// Adds JSON-LD blocks, skipping any the document already holds.
    fn add_json(&mut self, blocks: jsonld::Blocks, known: &mut Known) {
        for b in blocks.blocks {
            if known.raw.contains(&b.raw) {
                continue;
            }
            if let Ok(v) = &b.parsed {
                if known.values.contains(v) {
                    continue;
                }
                known.values.push(v.clone());
            }
            known.raw.push(b.raw.clone());
            self.blocks += 1;
            match b.parsed {
                Ok(v) => {
                    collect_strings(&v, &mut self.strings);
                    self.add_block(&v)
                }
                Err(e) => self.bad_json.push(e),
            }
        }
    }

    /// Adds one microdata or RDFa item, skipping an item the document already holds.
    fn add_item(&mut self, v: &Value, known: &mut Known) {
        if known.items.contains(v) {
            return;
        }
        known.items.push(v.clone());
        self.items += micro::count_objects(v);
        self.walk(v, "", 0);
        if let Value::Object(m) = v {
            self.add_top(m);
        }
    }

    fn add_block(&mut self, v: &Value) {
        let roots: Vec<&Value> = match v {
            Value::Object(_) => vec![v],
            Value::Array(items) => items.iter().collect(),
            _ => {
                self.bad_root += 1;
                return;
            }
        };
        if !roots.iter().any(|r| has_schema_context(r)) {
            self.no_context += 1;
        }
        for root in roots {
            if let Value::Object(map) = root {
                self.check_untyped(map);
                self.add_top(map);
                if let Some(Value::Array(graph)) = map.get("@graph") {
                    for member in graph.iter().filter_map(Value::as_object) {
                        self.check_untyped(member);
                        self.add_top(member);
                    }
                }
            }
            self.walk(root, "", 0);
        }
    }

    fn add_top(&mut self, map: &Obj) {
        if map.contains_key("@type") && self.top.len() < MAX_ITEMS {
            self.top.push(map.clone());
        }
    }

    fn check_untyped(&mut self, map: &Obj) {
        let has_props = map
            .keys()
            .any(|k| !matches!(k.as_str(), "@context" | "@graph" | "@id"));
        if has_props && !map.contains_key("@type") {
            self.untyped += 1;
        }
    }

    fn walk(&mut self, v: &Value, key: &str, depth: usize) {
        if depth > MAX_DEPTH || self.nodes.len() + self.refs.len() >= MAX_ITEMS {
            return;
        }
        match v {
            Value::Array(items) => {
                for item in items {
                    self.walk(item, key, depth + 1);
                }
            }
            Value::Object(map) => {
                if map.len() == 1 {
                    if let Some(Value::String(id)) = map.get("@id") {
                        self.refs.push((key.to_string(), id.trim().to_string()));
                        return;
                    }
                }
                if map.contains_key("@type") || map.contains_key("@id") {
                    self.nodes.push(map.clone());
                }
                for (k, child) in map {
                    if k.as_str() != "@context" {
                        self.walk(child, k, depth + 1);
                    }
                }
            }
            _ => {}
        }
    }
}

/// What a document has already been given, so the rendered DOM only adds what is new.
#[derive(Default)]
struct Known {
    raw: Vec<String>,
    values: Vec<Value>,
    items: Vec<Value>,
}

fn has_schema_context(v: &Value) -> bool {
    v.get("@context").is_some_and(mentions_schema)
}

fn mentions_schema(c: &Value) -> bool {
    match c {
        Value::String(s) => s.contains("schema.org"),
        Value::Array(a) => a.iter().any(mentions_schema),
        Value::Object(o) => o.get("@vocab").is_some_and(mentions_schema),
        _ => false,
    }
}

/// The local name of a type: `https://schema.org/Product` and `schema:Product` both give `Product`.
fn local(t: &str) -> &str {
    let t = t.trim();
    t.rsplit(['/', '#', ':']).next().unwrap_or(t)
}

/// The `@type` values of an object, local names only.
/// Every string value in a parsed JSON-LD block, in document order, bounded by `MAX_ITEMS`.
fn collect_strings(v: &Value, out: &mut Vec<String>) {
    if out.len() >= MAX_ITEMS {
        return;
    }
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(items) => items.iter().for_each(|item| collect_strings(item, out)),
        Value::Object(map) => map.values().for_each(|item| collect_strings(item, out)),
        _ => {}
    }
}

pub fn types(m: &Obj) -> Vec<&str> {
    match m.get("@type") {
        Some(Value::String(s)) => vec![local(s)],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).map(local).collect(),
        _ => Vec::new(),
    }
}

/// Whether the object's `@type` is one of `names`.
pub fn is_type(m: &Obj, names: &[&str]) -> bool {
    types(m).iter().any(|t| names.contains(t))
}

/// Whether the object is an entity the identity rules track.
pub fn is_entity(m: &Obj) -> bool {
    is_type(m, ORG) || is_type(m, LOCAL) || is_type(m, PERSON) || is_type(m, WEBSITE)
}

/// The entity family an object belongs to, for drift checks.
pub fn family(m: &Obj) -> &'static str {
    if is_type(m, ORG) {
        "organization"
    } else if is_type(m, LOCAL) {
        "local business"
    } else if is_type(m, PERSON) {
        "person"
    } else if is_type(m, WEBSITE) {
        "website"
    } else {
        "other"
    }
}

/// A non-empty trimmed string property.
pub fn text<'a>(m: &'a Obj, key: &str) -> Option<&'a str> {
    m.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Whether a value is present and not empty.
pub fn filled(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::String(s) => !s.trim().is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        _ => true,
    }
}

/// Whether a property is present and not empty.
pub fn present(m: &Obj, key: &str) -> bool {
    m.get(key).is_some_and(filled)
}

/// The fields of `keys` the object lacks.
pub fn missing(m: &Obj, keys: &[&'static str]) -> Vec<&'static str> {
    keys.iter().copied().filter(|k| !present(m, k)).collect()
}

/// A value as a list: an array's items, or the single value.
pub fn list(v: Option<&Value>) -> Vec<&Value> {
    match v {
        Some(Value::Array(a)) => a.iter().collect(),
        Some(x) => vec![x],
        None => Vec::new(),
    }
}

/// The objects in a value's list.
pub fn objects(v: Option<&Value>) -> Vec<&Obj> {
    list(v).into_iter().filter_map(Value::as_object).collect()
}

/// A property as one string: the text, a number, or the `@id`, `url` or `name` of an object.
pub fn scalar(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        Value::Object(m) => ["@id", "url", "name"]
            .iter()
            .find_map(|k| text(m, k))
            .map(str::to_string),
        Value::Array(a) => scalar(a.first()),
        _ => None,
    }
}

/// Whether an `@id` is absolute (`https://...#organization`), not relative (`#organization`).
pub fn is_absolute(id: &str) -> bool {
    let lower = id.as_bytes();
    lower.starts_with(b"https://") || lower.starts_with(b"http://")
}

/// The path of a URL, without query or fragment. `/` when empty.
pub fn path_of(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path = rest.find('/').map_or("/", |i| &rest[i..]);
    path.split(['?', '#'])
        .next()
        .filter(|p| !p.is_empty())
        .unwrap_or("/")
}

/// Whether a URL is the site's homepage.
pub fn is_home(url: &str) -> bool {
    matches!(path_of(url), "/" | "/index.html")
}

/// The first path segment, used to group sibling pages. Empty for the homepage.
pub fn first_segment(url: &str) -> &str {
    path_of(url)
        .trim_matches('/')
        .split('/')
        .next()
        .unwrap_or("")
}

/// A short copy of a value for a message.
pub fn clip(s: &str) -> String {
    s.chars().take(60).collect()
}

fn digits(b: &[u8]) -> bool {
    !b.is_empty() && b.iter().all(u8::is_ascii_digit)
}

/// `YYYY-MM-DD`, optionally followed by a time, as ISO 8601 allows.
pub fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 10
        || !digits(&b[0..4])
        || b[4] != b'-'
        || !digits(&b[5..7])
        || b[7] != b'-'
        || !digits(&b[8..10])
    {
        return false;
    }
    match &b[10..] {
        [] => true,
        [b'T', time @ ..] => is_iso_time(time),
        _ => false,
    }
}

/// `HH:MM[:SS[.fraction]][Z|+HH:MM|-HH:MM]`.
fn is_iso_time(b: &[u8]) -> bool {
    if b.len() < 5 || !digits(&b[0..2]) || b[2] != b':' || !digits(&b[3..5]) {
        return false;
    }
    let mut i = 5;
    if b.get(i) == Some(&b':') {
        if !b.get(i + 1..i + 3).is_some_and(digits) {
            return false;
        }
        i += 3;
    }
    if b.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            return false;
        }
    }
    let tz = b.get(i..).unwrap_or_default();
    tz.is_empty()
        || tz == b"Z"
        || (tz.len() == 6
            && (tz[0] == b'+' || tz[0] == b'-')
            && digits(&tz[1..3])
            && tz[3] == b':'
            && digits(&tz[4..6]))
}

/// An ISO 8601 duration such as `PT1H30M` or `P1DT2S`.
pub fn is_iso_duration(s: &str) -> bool {
    let Some(body) = s.strip_prefix('P') else {
        return false;
    };
    let (date, time) = match body.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (body, None),
    };
    let mut parts = 0;
    if !duration_units(date, b"YMWD", &mut parts) {
        return false;
    }
    if let Some(t) = time {
        if t.is_empty() || !duration_units(t, b"HMS", &mut parts) {
            return false;
        }
    }
    parts > 0
}

fn duration_units(s: &str, allowed: &[u8], parts: &mut usize) -> bool {
    let mut number = false;
    for c in s.bytes() {
        match c {
            b'0'..=b'9' | b'.' => number = true,
            u if number && allowed.contains(&u) => {
                number = false;
                *parts += 1;
            }
            _ => return false,
        }
    }
    !number
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_dates_and_durations() {
        assert!(is_iso_date("2026-03-01"));
        assert!(is_iso_date("2026-03-01T09:30:00+10:00"));
        assert!(is_iso_date("2026-03-01T09:30Z"));
        assert!(!is_iso_date("1 March 2026"));
        assert!(!is_iso_date("2026-03-01T"));
        assert!(is_iso_duration("PT1H30M"));
        assert!(is_iso_duration("P1DT2S"));
        assert!(!is_iso_duration("PT"));
        assert!(!is_iso_duration("90 minutes"));
        assert!(!is_iso_duration("P"));
    }

    #[test]
    fn walk_separates_nodes_refs_and_roots() {
        let raw = r#"{"@context":"https://schema.org","@graph":[
            {"@type":"Organization","@id":"https://e.test/#org","publisher":{"@id":"https://e.test/#org"}},
            {"name":"untyped"}]}"#;
        let v: Value = serde_json::from_str(raw).unwrap_or_default();
        let mut doc = Doc::default();
        doc.add_block(&v);
        assert_eq!(doc.nodes.len(), 1);
        assert_eq!(
            doc.refs,
            vec![("publisher".to_string(), "https://e.test/#org".to_string())]
        );
        assert_eq!(doc.untyped, 1);
    }

    #[test]
    fn paths_and_scalars() {
        assert_eq!(path_of("https://e.test"), "/");
        assert_eq!(path_of("https://e.test/a/b?x=1#y"), "/a/b");
        assert_eq!(first_segment("https://e.test/blog/post"), "blog");
        assert!(is_home("https://e.test/index.html"));
        assert_eq!(
            scalar(Some(&serde_json::json!({"url": "https://x"}))).as_deref(),
            Some("https://x")
        );
    }
}
