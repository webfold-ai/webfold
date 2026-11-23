//! The ArXivQA planner experiment: four planner arms over the same questions.
//!
//! What it is: the harness for the question the owner asked — *is the search core's query
//! planner better than the alternatives?* Four planners (stopword, RAKE, linguistic, LLM) plan
//! the same 191 alphaXiv questions, the plans are compiled for arXiv, and the compiled
//! expressions are either scored (plan only) or executed against the arXiv API (live).
//!
//! What it guarantees:
//!
//! * The arms are comparable: the same questions, the same budget, the same backend, the same
//!   request slot. The only variable is the planner.
//! * Nothing is scored here. The harness writes what each arm *did* — the plan, the compiled
//!   expressions, the ids that came back — and the scorer (fastCRW's own
//!   `bench/arxivqa/score.py`) reads that file. A number that is not produced by the published
//!   scorer is not produced here either.
//! * The live run is rate-limited by the arXiv client itself, so no arm can spend the budget
//!   the others did not.
//!
//! Usage:
//! ```text
//! cargo run --release --example arxivqa_planner_arms -- \
//!     --questions arxivqa_all_train.json --out results/arms \
//!     --planners stopword,rake,linguistic --limit 191
//! cargo run --release --example arxivqa_planner_arms -- \
//!     --questions arxivqa_all_train.json --out results/arms --live --budget 2
//! ```

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};

use webfold::arxiv::{ArxivClient, ClientConfig};
use webfold::fetch::native::NativeFetcher;
use webfold::search::plan::compile::ArxivCompiler;
use webfold::search::plan::deterministic::DeterministicPlanner;
use webfold::search::plan::llm_planner::LlmPlanner;
use std::io::Write;

use webfold::search::plan::types::{PlanRequest, PlannerId};
use webfold::search::plan::{BackendCompiler, Planner};

/// One arm's record of one question.
#[derive(Debug)]
struct Record {
    qid: String,
    question: String,
    plan: Value,
    compiled: Vec<String>,
    arxiv_ids: Vec<String>,
    error: Option<String>,
    ms: u64,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut questions_path = String::from("arxivqa_all_train.json");
    let mut out_dir = String::from("results/arms");
    let mut planners: Vec<String> = vec!["stopword".into(), "rake".into(), "linguistic".into()];
    let mut limit: Option<usize> = None;
    let mut live = false;
    let mut budget: u8 = 2;
    let mut max_results: u16 = 20;
    let mut delay_ms: u64 = 3_200;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--questions" => {
                questions_path = args.get(i + 1).cloned().unwrap_or_default();
                i += 2;
            }
            "--out" => {
                out_dir = args.get(i + 1).cloned().unwrap_or_default();
                i += 2;
            }
            "--planners" => {
                planners = args
                    .get(i + 1)
                    .map(|v| v.split(',').map(|s| s.trim().to_owned()).collect())
                    .unwrap_or_default();
                i += 2;
            }
            "--limit" => {
                limit = args.get(i + 1).and_then(|v| v.parse().ok());
                i += 2;
            }
            "--budget" => {
                budget = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(2);
                i += 2;
            }
            "--max-results" => {
                max_results = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(20);
                i += 2;
            }
            "--delay-ms" => {
                delay_ms = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(3_200);
                i += 2;
            }
            "--live" => {
                live = true;
                i += 1;
            }
            other => return Err(format!("unknown flag: {other}").into()),
        }
    }

    let questions: Vec<String> = read_questions(&questions_path)?;
    let questions: Vec<String> = match limit {
        Some(n) => questions.into_iter().take(n).collect(),
        None => questions,
    };
    std::fs::create_dir_all(&out_dir)?;
    println!("questions: {}", questions.len());

    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    for name in &planners {
        let mode = mode_of(name)?;
        let records = runtime.block_on(run_arm(&mode, &questions, budget, max_results, live, delay_ms));
        let path = std::path::Path::new(&out_dir).join(format!("{name}.jsonl"));
        let mut file = std::fs::File::create(&path)?;
        for record in &records {
            let line = serde_json::to_string(&json!({
                "qid": record.qid,
                // The published scorer reads "query" and "arxiv_ids"; it is the same
                // question, under the name the scorer expects.
                "query": record.question,
                "question": record.question,
                "planner": name,
                "plan": record.plan,
                "compiled": record.compiled,
                "arxiv_ids": record.arxiv_ids,
                "error": record.error,
                "ms": record.ms,
            }))?;
            writeln!(file, "{line}")?;
        }
        let answered = records.iter().filter(|r| !r.arxiv_ids.is_empty()).count();
        let failed = records.iter().filter(|r| r.error.is_some()).count();
        println!(
            "{name}: {} questions, {answered} answered, {failed} failed, {} queries",
            records.len(),
            records.iter().map(|r| r.compiled.len()).sum::<usize>()
        );
    }
    Ok(())
}

fn mode_of(name: &str) -> Result<PlannerId, Box<dyn std::error::Error>> {
    Ok(match name {
        "stopword" => PlannerId::Stopword,
        "rake" => PlannerId::Rake,
        "linguistic" => PlannerId::Linguistic,
        "llm" => PlannerId::Llm,
        other => return Err(format!("unknown planner: {other}").into()),
    })
}

/// The questions, from the alphaXiv file: a list of rows with a `query` field.
fn read_questions(path: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let raw = std::fs::read_to_string(path)?;
    let value: Value = serde_json::from_str(&raw)?;
    let rows = value
        .as_array()
        .ok_or("the questions file is not a list")?;
    Ok(rows
        .iter()
        .filter_map(|row| {
            row.get("query")
                .and_then(|q| q.as_str())
                .map(|q| q.to_owned())
                .or_else(|| row.as_str().map(|q| q.to_owned()))
        })
        .collect())
}

/// The planner for a mode.
fn planner_for(mode: &PlannerId) -> Box<dyn Planner> {
    match mode {
        PlannerId::Stopword => Box::new(DeterministicPlanner::stopword()),
        PlannerId::Rake => Box::new(DeterministicPlanner::rake()),
        PlannerId::Linguistic => Box::new(DeterministicPlanner::linguistic()),
        PlannerId::Llm => Box::new(LlmPlanner::default()),
        PlannerId::Verbatim => Box::new(DeterministicPlanner::stopword()),
    }
}

/// Run one arm over the questions.
async fn run_arm(
    mode: &PlannerId,
    questions: &[String],
    budget: u8,
    max_results: u16,
    live: bool,
    delay_ms: u64,
) -> Vec<Record> {
    let mut cfg = ClientConfig::default();
    cfg.min_interval = Duration::from_millis(delay_ms);
    let client = ArxivClient::new(Arc::new(NativeFetcher::new()), cfg);
    let planner = planner_for(mode);
    let compiler = ArxivCompiler;
    let mut records = Vec::with_capacity(questions.len());

    for (index, question) in questions.iter().enumerate() {
        let started = std::time::Instant::now();
        let mut request = PlanRequest::new(question.clone());
        request.budget = budget;
        request.max_results = max_results;
        let plan = match planner.plan(&request) {
            Ok(plan) => plan,
            Err(error) => {
                records.push(Record {
                    qid: format!("Q{}", index + 1),
                    question: question.clone(),
                    plan: json!({ "error": error.to_string() }),
                    compiled: Vec::new(),
                    arxiv_ids: Vec::new(),
                    error: Some(error.to_string()),
                    ms: started.elapsed().as_millis() as u64,
                });
                continue;
            }
        };
        let mut compiled = Vec::new();
        let mut arxiv_ids: Vec<String> = Vec::new();
        let mut error = None;
        for search in &plan.searches {
            let query = match compiler.compile(&plan, search) {
                Ok(query) => query,
                Err(e) => {
                    error = Some(e.to_string());
                    continue;
                }
            };
            compiled.push(query.text.clone());
            if !live {
                continue;
            }
            match client
                .search_compiled(
                    &query.text,
                    &[],
                    None,
                    None,
                    0,
                    max_results as u32,
                    webfold::arxiv::query::SortBy::Relevance,
                )
                .await
            {
                Ok(page) => {
                    for paper in page.papers {
                        if !arxiv_ids.contains(&paper.id) {
                            arxiv_ids.push(paper.id);
                        }
                    }
                }
                Err(e) => error = Some(e.to_string()),
            }
        }
        records.push(Record {
            qid: format!("Q{}", index + 1),
            question: question.clone(),
            plan: serde_json::to_value(&plan).unwrap_or(Value::Null),
            compiled,
            arxiv_ids,
            error,
            ms: started.elapsed().as_millis() as u64,
        });
    }
    records
}

/// The counts the scorer reads, written next to the arms.
#[allow(dead_code)]
fn summarise(records: &[Record]) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    out.insert("questions".to_owned(), records.len());
    out.insert(
        "answered".to_owned(),
        records.iter().filter(|r| !r.arxiv_ids.is_empty()).count(),
    );
    out.insert(
        "failed".to_owned(),
        records.iter().filter(|r| r.error.is_some()).count(),
    );
    out
}
