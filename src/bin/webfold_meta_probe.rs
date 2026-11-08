//! Engine health harness: ask every engine a set of queries, spaced out, from THIS machine's egress, and print
//! what each one did. Which engines answer depends on the address the requests leave from, so the default
//! engine set of the metasearch is chosen from this table, not from a list.
//!
//!   webfold_meta_probe [--engines bing,google,...] [--queries FILE] [--spacing-ms 1500] [--save DIR] [--proxy URL]
//!
//! `--save DIR` writes every response body (`<engine>-<query#>.html|json`) so a parser can be written against
//! live fixtures. `--proxy` routes every request through one proxy to measure a different egress.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use webfold::search::fetch_policy::{Egress, Execution, Route};
use webfold::search::meta::{judge, outcome_label, request, Kind, Verdict};
use webfold::search::route::Executor;
use webfold::search::exec::NativeExecutor;

const QUERIES: &[&str] = &[
    "rust async runtime comparison",
    "how does tcp slow start work",
    "python dataclass vs pydantic",
    "australian government open data portal",
    "who won the 2018 world cup",
    "kubernetes pod stuck in crashloopbackoff",
    "postgres vacuum full vs vacuum",
    "capital of mongolia population",
];

fn arg(name: &str) -> Option<String> {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == name).and_then(|i| a.get(i + 1).cloned())
}

fn pct(v: &mut [u64], p: f64) -> u64 {
    if v.is_empty() {
        return 0;
    }
    v.sort_unstable();
    v[(((v.len() - 1) as f64) * p).round() as usize]
}

#[tokio::main]
async fn main() {
    let engines: Vec<String> = arg("--engines")
        .unwrap_or_else(|| "bing,google,duckduckgo,ecosia,yandex,baidu,wikipedia,arxiv,hn,crossref,openalex".into())
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let queries: Vec<String> = match arg("--queries") {
        Some(f) => std::fs::read_to_string(&f).unwrap_or_default().lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect(),
        None => QUERIES.iter().map(|s| s.to_string()).collect(),
    };
    let spacing = Duration::from_millis(arg("--spacing-ms").and_then(|s| s.parse().ok()).unwrap_or(1500));
    let save = arg("--save");
    let mut proxies = HashMap::new();
    if let Some(p) = arg("--proxy") {
        proxies.insert(Egress::Residential, p);
    }
    let route = if proxies.is_empty() { Route { exec: Execution::Http, egress: Egress::Direct } } else { Route { exec: Execution::Http, egress: Egress::Residential } };
    let exec = NativeExecutor::new(proxies, 10_000);
    if let Some(d) = &save {
        let _ = std::fs::create_dir_all(d);
    }

    println!("{:<11} {:>3} {:>4} {:>6} {:>6} {:>6} {:>7} {:>7}  failures", "engine", "n", "ok", "empty", "failed", "avgres", "p50ms", "p95ms");
    for engine in &engines {
        let (mut ok, mut empty, mut failed, mut res, mut lat) = (0usize, 0usize, 0usize, 0usize, Vec::<u64>::new());
        let mut why: HashMap<String, usize> = HashMap::new();
        for (qi, q) in queries.iter().enumerate() {
            let Some((url, kind)) = request(engine, q, 10) else {
                *why.entry("unknown_engine".into()).or_default() += 1;
                failed += 1;
                continue;
            };
            let t0 = Instant::now();
            match exec.run(&url, route).await {
                Err(e) => {
                    failed += 1;
                    *why.entry(format!("transport: {}", e.chars().take(40).collect::<String>())).or_default() += 1;
                }
                Ok(raw) => {
                    lat.push(t0.elapsed().as_millis() as u64);
                    if let Some(d) = &save {
                        let ext = if kind == Kind::Api { "json" } else { "html" };
                        let _ = std::fs::write(format!("{d}/{engine}-{qi}.{ext}"), &raw.body);
                    }
                    let j = judge(engine, &url, kind, &raw);
                    match j.verdict {
                        Verdict::Ok => {
                            ok += 1;
                            res += j.results;
                        }
                        Verdict::Empty => empty += 1,
                        Verdict::Failed => {
                            failed += 1;
                            *why.entry(outcome_label(j.outcome)).or_default() += 1;
                        }
                    }
                }
            }
            tokio::time::sleep(spacing).await;
        }
        let mut why: Vec<_> = why.into_iter().collect();
        why.sort();
        let why = why.iter().map(|(k, v)| format!("{k}x{v}")).collect::<Vec<_>>().join(", ");
        let avg = if ok > 0 { res as f64 / ok as f64 } else { 0.0 };
        println!("{:<11} {:>3} {:>4} {:>6} {:>6} {:>6.1} {:>7} {:>7}  {}", engine, queries.len(), ok, empty, failed, avg, pct(&mut lat.clone(), 0.5), pct(&mut lat, 0.95), why);
    }
}
