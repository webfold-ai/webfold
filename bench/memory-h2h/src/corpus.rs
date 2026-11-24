use std::fs;
use std::path::Path;

#[derive(Clone, Debug)]
pub struct Doc {
    pub id: String,
    pub site: String,
    pub url: String,
    pub title: String,
    pub text: String,
}

#[derive(Clone, Debug)]
pub struct Query {
    pub qid: String,
    pub site: String,
    pub text: String,
    pub relevant: Vec<String>,
    /// "synthetic-title" | "synthetic-span" | "hand". Synthetic queries are labelled SYNTHETIC in every report.
    pub kind: String,
}

fn s(v: &serde_json::Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

pub fn load_docs(path: &Path) -> Result<Vec<Doc>, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = Vec::new();
    for (i, line) in raw.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
        let v: serde_json::Value =
            serde_json::from_str(line).map_err(|e| format!("{}:{}: {e}", path.display(), i + 1))?;
        out.push(Doc { id: s(&v, "id"), site: s(&v, "site"), url: s(&v, "url"), title: s(&v, "title"), text: s(&v, "text") });
    }
    Ok(out)
}

pub fn load_queries(path: &Path) -> Result<Vec<Query>, String> {
    let raw = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut out = Vec::new();
    for (i, line) in raw.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
        let v: serde_json::Value =
            serde_json::from_str(line).map_err(|e| format!("{}:{}: {e}", path.display(), i + 1))?;
        let relevant = v
            .get("relevant")
            .and_then(|x| x.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        out.push(Query { qid: s(&v, "qid"), site: s(&v, "site"), text: s(&v, "query"), relevant, kind: s(&v, "kind") });
    }
    Ok(out)
}

pub fn write_jsonl(path: &Path, rows: &[serde_json::Value]) -> Result<(), String> {
    let mut o = String::new();
    for r in rows {
        o.push_str(&r.to_string());
        o.push('\n');
    }
    fs::write(path, o).map_err(|e| format!("{}: {e}", path.display()))
}
