use std::path::PathBuf;
use std::time::Instant;

use crate::backend::{Backend, BuildReport};
use crate::corpus::{Doc, Query};
use crate::metrics::{median_p95, ndcg_at, recall_at, rr};
use crate::proc::self_peak_rss_kb;

#[derive(Debug, Clone)]
pub struct Quality {
    pub n: usize,
    pub recall1: f64,
    pub recall5: f64,
    pub recall10: f64,
    pub mrr: f64,
    pub ndcg10: f64,
}

#[derive(Debug)]
pub struct RunResult {
    pub system: String,
    pub builds: Vec<BuildReport>,
    pub boot_ms: f64,
    pub first_query_ms: f64,
    /// group label -> (all queries counting errors as zero recall, only queries that did not error, frame-level)
    pub quality: Vec<(String, Quality, Quality, Option<Quality>)>,
    pub q_p50_ms: f64,
    pub q_p95_ms: f64,
    pub q_runs_p50: Vec<f64>,
    pub rss_peak_kb: u64,
    pub errors: usize,
    pub error_samples: Vec<String>,
    pub load_before: String,
    pub load_after: String,
    pub extra_notes: Vec<String>,
    pub leak: Option<serde_json::Value>,
}

fn loadavg() -> String {
    std::fs::read_to_string("/proc/loadavg").map(|s| s.split_whitespace().take(3).collect::<Vec<_>>().join(" ")).unwrap_or_default()
}

fn quality(group: &[&Query], ranked: &std::collections::HashMap<String, Vec<String>>, only_ok: bool) -> Quality {
    let g: Vec<&&Query> = group.iter().filter(|q| !only_ok || ranked.contains_key(&q.qid)).collect();
    let n = g.len().max(1) as f64;
    let mut q = Quality { n: g.len(), recall1: 0.0, recall5: 0.0, recall10: 0.0, mrr: 0.0, ndcg10: 0.0 };
    for x in g {
        let r = ranked.get(&x.qid).cloned().unwrap_or_default();
        q.recall1 += recall_at(&r, &x.relevant, 1);
        q.recall5 += recall_at(&r, &x.relevant, 5);
        q.recall10 += recall_at(&r, &x.relevant, 10);
        q.mrr += rr(&r, &x.relevant);
        q.ndcg10 += ndcg_at(&r, &x.relevant, 10);
    }
    q.recall1 /= n;
    q.recall5 /= n;
    q.recall10 /= n;
    q.mrr /= n;
    q.ndcg10 /= n;
    q
}

/// Build `build_runs` times (fresh dir each), boot, time the first query apart, score every query once (errors count as
/// zero recall, and the non-error subset is scored too), then time the (sampled) query set `timing_runs` times.
/// Groups are `site/kind` so held-out sites are never averaged with dev sites.
pub fn run(
    b: &mut dyn Backend,
    docs: &[Doc],
    queries: &[Query],
    workdir: &PathBuf,
    build_runs: usize,
    timing_runs: usize,
) -> Result<RunResult, String> {
    let load_before = loadavg();
    let mut builds = Vec::new();
    for _ in 0..build_runs.max(1) {
        let _ = std::fs::remove_dir_all(workdir);
        std::fs::create_dir_all(workdir).map_err(|e| e.to_string())?;
        builds.push(b.index(docs, workdir)?);
    }
    let boot_ms = b.open(workdir)?;
    let mut ranked = std::collections::HashMap::new();
    let mut frames = std::collections::HashMap::new();
    let mut errors = 0;
    let mut error_samples: Vec<String> = Vec::new();
    let mut first_query_ms = 0.0;
    for (i, q) in queries.iter().enumerate() {
        let t = Instant::now();
        match b.query(&q.text, 10) {
            Ok(h) => {
                ranked.insert(q.qid.clone(), h.into_iter().map(|h| h.doc_id).collect::<Vec<_>>());
            }
            Err(e) => {
                errors += 1;
                if error_samples.len() < 4 {
                    error_samples.push(format!("{:?} -> {}", q.text, e));
                }
            }
        }
        if i == 0 {
            first_query_ms = t.elapsed().as_secs_f64() * 1000.0;
        }
        if let Some(Ok(f)) = b.query_frames(&q.text, 10) {
            frames.insert(q.qid.clone(), f.into_iter().map(|h| h.doc_id).collect::<Vec<_>>());
        }
    }
    let mut groups: std::collections::BTreeMap<String, Vec<&Query>> = Default::default();
    for q in queries {
        groups.entry(format!("{}/{}", q.site, q.kind)).or_default().push(q);
        groups.entry(format!("{}/ALL", q.site)).or_default().push(q);
        groups.entry(if q.kind == "hand" { "HAND".into() } else { "SYNTHETIC".into() }).or_default().push(q);
    }
    let quality = groups
        .iter()
        .map(|(k, g)| (k.clone(), quality(g, &ranked, false), quality(g, &ranked, true), if frames.is_empty() { None } else { Some(quality(g, &frames, false)) }))
        .collect();
    let sample: usize = std::env::var("MH2H_TIMING_SAMPLE").ok().and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
    let mut lat = Vec::new();
    let mut runs_p50 = Vec::new();
    for _ in 0..timing_runs.max(3) {
        let mut one = Vec::new();
        for q in queries.iter().take(sample) {
            let t = Instant::now();
            let _ = b.query(&q.text, 10);
            one.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        runs_p50.push(median_p95(one.clone()).0);
        lat.extend(one);
    }
    let leak = match std::env::var("MH2H_PII_FILE") {
        Ok(p) => Some(crate::screens::leak_check(b, workdir, std::path::Path::new(&p))?),
        Err(_) => None,
    };
    let (p50, p95) = median_p95(lat);
    Ok(RunResult {
        system: b.name(),
        builds,
        boot_ms,
        first_query_ms,
        quality,
        q_p50_ms: p50,
        q_p95_ms: p95,
        q_runs_p50: runs_p50,
        rss_peak_kb: self_peak_rss_kb(),
        errors,
        error_samples,
        load_before,
        load_after: loadavg(),
        extra_notes: b.extra_notes(),
        leak,
    })
}

fn qj(v: &Quality) -> serde_json::Value {
    serde_json::json!({"n": v.n, "recall@1": v.recall1, "recall@5": v.recall5, "recall@10": v.recall10, "mrr": v.mrr, "ndcg@10": v.ndcg10})
}

pub fn to_json(r: &RunResult) -> serde_json::Value {
    let q: serde_json::Map<String, serde_json::Value> = r
        .quality
        .iter()
        .map(|(k, all, ok, fr)| (k.clone(), serde_json::json!({"all": qj(all), "non_error_subset": qj(ok), "frame_level": fr.as_ref().map(qj)})))
        .collect();
    let b: Vec<serde_json::Value> = r
        .builds
        .iter()
        .map(|b| serde_json::json!({"build_ms": b.build_ms, "disk_bytes": b.disk_bytes, "docs_indexed": b.docs_indexed, "notes": b.notes}))
        .collect();
    let mut bms: Vec<f64> = r.builds.iter().map(|b| b.build_ms).collect();
    bms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    serde_json::json!({
        "system": r.system, "builds": b, "build_ms_median": bms.get(bms.len() / 2), "build_runs": bms.len(),
        "boot_ms": r.boot_ms, "first_query_ms": r.first_query_ms,
        "quality": q,
        "query_p50_ms": r.q_p50_ms, "query_p95_ms": r.q_p95_ms, "query_p50_ms_per_run": r.q_runs_p50,
        "rss_peak_kb_in_process": r.rss_peak_kb, "errors": r.errors, "error_samples": r.error_samples, "extra_notes": r.extra_notes, "leak_check": r.leak,
        "loadavg_before": r.load_before, "loadavg_after": r.load_after
    })
}
