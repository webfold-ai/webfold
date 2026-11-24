//! Markdown tables from results/<label>.<site>.json. Quality groups are weighted by query count when sites are
//! combined, so the combined number is the mean over queries, not a mean of site means.
use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

#[derive(Default, Clone)]
struct Acc {
    n: f64,
    r1: f64,
    r5: f64,
    r10: f64,
    mrr: f64,
    ndcg: f64,
}

impl Acc {
    fn add(&mut self, v: &Value) {
        let n = v["n"].as_f64().unwrap_or(0.0);
        self.n += n;
        for (slot, key) in [(&mut self.r1, "recall@1"), (&mut self.r5, "recall@5"), (&mut self.r10, "recall@10"), (&mut self.mrr, "mrr"), (&mut self.ndcg, "ndcg@10")] {
            *slot += v[key].as_f64().unwrap_or(0.0) * n;
        }
    }
    fn row(&self) -> String {
        if self.n == 0.0 {
            return "n/a".into();
        }
        format!("{:.0} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3}", self.n, self.r1 / self.n, self.r5 / self.n, self.r10 / self.n, self.mrr / self.n, self.ndcg / self.n)
    }
}

type Results = BTreeMap<String, BTreeMap<String, Value>>; // label -> site -> json

fn load(dir: &Path) -> Results {
    let mut out: Results = BTreeMap::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if let Some(stem) = name.strip_suffix(".json") {
                if let Some((label, site)) = stem.rsplit_once('.') {
                    if let Ok(s) = std::fs::read_to_string(&p) {
                        if let Ok(v) = serde_json::from_str::<Value>(&s) {
                            out.entry(label.to_string()).or_default().insert(site.to_string(), v);
                        }
                    }
                }
            }
        }
    }
    out
}

/// kinds: "hand" or "synthetic" (= span + title); view: "all" | "non_error_subset" | "frame_level".
fn agg(by_site: &BTreeMap<String, Value>, sites: &[&str], kind: &str, view: &str) -> Acc {
    let mut a = Acc::default();
    for s in sites {
        if let Some(r) = by_site.get(*s) {
            let kinds: Vec<String> = if kind == "hand" { vec![format!("{s}/hand")] } else { vec![format!("{s}/synthetic-span"), format!("{s}/synthetic-title")] };
            for k in kinds {
                let v = &r["quality"][&k][view];
                if !v.is_null() {
                    a.add(v);
                }
            }
        }
    }
    a
}

fn table(res: &Results, title: &str, sites: &[&str], kind: &str, view: &str) -> String {
    let mut o = format!("\n### {title}\n\n| system | n | recall@1 | recall@5 | recall@10 | MRR | nDCG@10 |\n|---|---|---|---|---|---|---|\n");
    for (label, by_site) in res {
        let a = agg(by_site, sites, kind, view);
        if a.n > 0.0 {
            let name = by_site.values().next().and_then(|v| v["system"].as_str()).unwrap_or(label);
            o.push_str(&format!("| {name} [{label}] | {} |\n", a.row()));
        }
    }
    o
}

pub fn report(dir: &Path) -> String {
    let res = load(dir);
    let mut o = String::from("# memory-h2h stage-1 baseline tables (generated)\n");
    let all = ["rbe", "blog", "rfcs"];
    let held = ["blog", "rfcs"];
    o.push_str(&table(&res, "HAND-LABELLED, all sites (47 queries; errors count as zero recall)", &all, "hand", "all"));
    o.push_str(&table(&res, "HAND-LABELLED, held-out sites blog+rfcs", &held, "hand", "all"));
    o.push_str(&table(&res, "HAND-LABELLED, held-out, ONLY queries that did not error", &held, "hand", "non_error_subset"));
    o.push_str(&table(&res, "SYNTHETIC, held-out sites blog+rfcs (near-ceiling for lexical rankers)", &held, "synthetic", "all"));
    o.push_str(&table(&res, "SYNTHETIC, held-out, ONLY queries that did not error", &held, "synthetic", "non_error_subset"));
    o.push_str(&table(&res, "SYNTHETIC, dev site rbe", &["rbe"], "synthetic", "all"));
    o.push_str(&table(&res, "HAND-LABELLED, dev site rbe", &["rbe"], "hand", "all"));
    o.push_str(&table(&res, "FRAME-LEVEL (raw frame ranking, no per-document fold), HAND held-out", &held, "hand", "frame_level"));
    o.push_str(&table(&res, "FRAME-LEVEL, SYNTHETIC held-out", &held, "synthetic", "frame_level"));
    o.push_str("\n### Speed and size (per site)\n\n| system | site | build ms (median of N) | N | boot ms | first query ms | query p50 ms | query p95 ms | disk MB | errors | load before -> after |\n|---|---|---|---|---|---|---|---|---|---|---|\n");
    for (label, by_site) in &res {
        for (site, v) in by_site {
            o.push_str(&format!(
                "| {label} | {site} | {:.0} | {} | {:.1} | {:.2} | {:.3} | {:.3} | {:.1} | {} | {} -> {} |\n",
                v["build_ms_median"].as_f64().unwrap_or(0.0),
                v["build_runs"],
                v["boot_ms"].as_f64().unwrap_or(0.0),
                v["first_query_ms"].as_f64().unwrap_or(0.0),
                v["query_p50_ms"].as_f64().unwrap_or(0.0),
                v["query_p95_ms"].as_f64().unwrap_or(0.0),
                v["builds"][0]["disk_bytes"].as_f64().unwrap_or(0.0) / 1048576.0,
                v["errors"],
                v["loadavg_before"].as_str().unwrap_or(""),
                v["loadavg_after"].as_str().unwrap_or("")
            ));
        }
    }
    o
}
