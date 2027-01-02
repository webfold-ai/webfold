//! Labelled JSONL interchange for frozen extraction and visual evaluations.
//! The caller supplies gold separately. We never accept an oracle from a prediction.
use super::*;
use std::collections::BTreeMap;

fn index(data: &str) -> Result<BTreeMap<String, Value>, String> {
    let mut rows = BTreeMap::new();
    for line in data.lines() {
        let row: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let id = row["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("missing identifier")?
            .to_owned();
        if rows.insert(id, row).is_some() {
            return Err("duplicate identifier".into());
        }
    }
    Ok(rows)
}

fn region(v: &Value) -> Option<[f64; 4]> {
    let [x, y, r, b]: [f64; 4] = serde_json::from_value(v.clone()).ok()?;
    (0.0 <= x && x < r && r <= 1.0 && 0.0 <= y && y < b && b <= 1.0).then_some([x, y, r, b])
}

fn overlap(a: [f64; 4], b: [f64; 4]) -> f64 {
    let area = |r: [f64; 4]| (r[2] - r[0]).max(0.0) * (r[3] - r[1]).max(0.0);
    let common = area([
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]);
    common / (area(a) + area(b) - common)
}

fn normalized(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn check(g: &Value, p: &Value) -> Result<&'static str, String> {
    if p.is_null() {
        return Ok("missing");
    }
    match g["case"].as_str().ok_or("missing case")? {
        "WF-026" => {
            for key in ["series", "year", "unit"] {
                if g[key].is_null() {
                    return Err(format!("missing {key}"));
                }
                if g[key] != p[key] {
                    return Ok("grounding");
                }
            }
            let value = g["value"].as_f64().ok_or("missing chart value")?;
            let tolerance = g["absolute_tolerance"]
                .as_f64()
                .filter(|x| *x >= 0.0)
                .ok_or("declare absolute tolerance")?;
            if !p["value"]
                .as_f64()
                .is_some_and(|v| (value - v).abs() <= tolerance)
            {
                return Ok("extraction");
            }
        }
        "WF-028" | "WF-032" => {
            let page = g["page"]
                .as_u64()
                .filter(|x| *x > 0)
                .ok_or("missing page")?;
            let rect = region(&g["region"]).ok_or("invalid normalized region")?;
            let aliases = g["aliases"]
                .as_array()
                .filter(|a| !a.is_empty())
                .ok_or("missing aliases")?;
            if !p["answer"].as_str().is_some_and(|s| {
                !s.trim().is_empty()
                    && aliases
                        .iter()
                        .any(|a| a.as_str().is_some_and(|v| normalized(s) == normalized(v)))
            }) {
                return Ok("extraction");
            }
            if p["page"].as_u64() != Some(page)
                || !region(&p["region"]).is_some_and(|r| overlap(r, rect) >= 0.5)
            {
                return Ok("citation");
            }
            if g["case"] == "WF-032" {
                for key in ["row", "header", "zoom"] {
                    if g[key].is_null() {
                        return Err(format!("missing {key}"));
                    }
                    if g[key] != p[key] {
                        return Ok("grounding");
                    }
                }
            }
        }
        "WF-005" | "WF-020" | "WF-021" | "WF-023" | "WF-024" | "WF-025" | "WF-027" | "WF-031" => {
            let expected = g.get("expected").ok_or("missing expected projection")?;
            if p.get("actual") != Some(expected) {
                return Ok(match g["case"].as_str() {
                    Some("WF-005") => "rendering",
                    Some("WF-020" | "WF-021") => "readability",
                    _ => "extraction",
                });
            }
        }
        _ => return Err("unsupported scoring case".into()),
    }
    Ok("pass")
}

pub fn score(gold: &str, predictions: &str) -> Result<Vec<Value>, String> {
    let labels = index(gold)?;
    let mut actual = index(predictions)?;
    if labels.is_empty() {
        return Err("empty labels".into());
    }
    let lock = digest(gold.as_bytes());
    let mut output = vec![];
    for (id, g) in labels {
        let p = actual.remove(&id).unwrap_or(Value::Null);
        let status = check(&g, &p)?;
        output.push(json!({"schema":"webfold.score.v1","labels":lock,"case":g["case"],"id":id,"status":status,"pass":status=="pass"}));
    }
    if !actual.is_empty() {
        return Err("unlabelled prediction".into());
    }
    Ok(output)
}

pub fn diff(base: &str, candidate: &str) -> Result<Vec<Value>, String> {
    let left = index(base)?;
    let mut right = index(candidate)?;
    if left.is_empty() || left.len() != right.len() {
        return Err("unmatched runs".into());
    }
    let mut output = Vec::new();
    for (id, a) in left {
        let b = right.remove(&id).ok_or("mismatched identifiers")?;
        if a["schema"] != "webfold.score.v1"
            || b["schema"] != a["schema"]
            || a["labels"].is_null()
            || a["labels"] != b["labels"]
            || a["case"] != b["case"]
            || !a["status"].is_string()
            || !b["status"].is_string()
        {
            return Err("incomparable scores".into());
        }
        if a["status"] != b["status"] {
            output.push(json!({"id":id,"case":a["case"],"before":a["status"],"after":b["status"],"regression":a["status"]=="pass"}))
        }
    }
    Ok(output)
}
