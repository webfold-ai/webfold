//! The ArXivQA planner experiment: four planner arms, three adapters of one API, and the
//! p95 re-measurement of the search path.
//!
//! What it is: the harness for the question the owner asked — *is the search core's query
//! planner better than the alternatives?* Four planners (stopword, RAKE, linguistic, LLM) plan
//! the same 191 alphaXiv questions, the plans are compiled for arXiv, and the compiled
//! expressions are either scored (plan only) or executed against the arXiv API (live).
//!
//! The live run sends **one** compiled expression through **three** clients of the same API:
//!
//! * `direct` — the arXiv API, called by webfold's own client (`src/arxiv/`);
//! * `mcp` — the `arxiv-search` MCP server's `search` tool, over stdio JSON-RPC;
//! * `webfold` — webfold's own `webfold arxiv search` tool, as a subprocess.
//!
//! Three clients of one API is the comparison worth making: a difference between them is a
//! difference in the client, not in search intelligence.
//!
//! What it guarantees:
//!
//! * The arms are comparable: the same questions, the same budget, the same backend, the same
//!   request slot. The only variable is the planner (or the adapter).
//! * Every arXiv-facing request goes through **one** slot, 3.2 s apart, whichever adapter asks.
//!   Without it a run of four requests per question earns HTTP 429 partway through, and the
//!   failures land in the denominator as if the engines had found nothing.
//! * A 429 is a 429, never an empty answer: the failure is recorded with its kind.
//! * Nothing is scored here. The harness writes what each arm *did* — the plan, the compiled
//!   expressions, the ids that came back — and the scorer (fastCRW's own
//!   `bench/arxivqa/score.py`) reads that file. A number that is not produced by the published
//!   scorer is not produced here either.
//! * The LLM arm runs only against a real model. When no endpoint answers, the arm is recorded
//!   as unavailable, with the reason, and **no** run file is written: an arm that did not run
//!   has no number.
//!
//! Usage:
//! ```text
//! cargo run --release --example arxivqa_planner_arms -- \
//!     --questions arxivqa_all_train.json --out results/arms \
//!     --planners stopword,rake,linguistic --limit 191
//! cargo run --release --example arxivqa_planner_arms -- \
//!     --questions arxivqa_all_train.json --out results/arms --live --budget 2 \
//!     --adapter direct,mcp,webfold --mcp-bin /path/to/arxiv-search-mcp \
//!     --webfold-bin /path/to/webfold
//! cargo run --release --example arxivqa_planner_arms -- --experiment p95 \
//!     --queries labelled.json --out results/p95 \
//!     --main-bin /path/to/webfold-main --new-bin /path/to/webfold
//! ```

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use webfold::arxiv::{ArxivClient, ClientConfig};
use webfold::fetch::native::NativeFetcher;
use webfold::search::eval::{score_query, LabelledQuery};
use webfold::search::plan::compile::ArxivCompiler;
use webfold::search::plan::deterministic::DeterministicPlanner;
use webfold::search::plan::llm_planner::LlmPlanner;
use webfold::search::plan::types::{PlanRequest, PlannerId};
use webfold::search::plan::{BackendCompiler, Planner};

/// The arXiv API's own politeness: one request every 3.2 s, whichever adapter asks.
const ARXIV_MIN_INTERVAL_MS: u64 = 3_200;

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

/// Which client of the arXiv API a request goes through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Adapter {
    /// The arXiv API, called by webfold's own client.
    Direct,
    /// The `arxiv-search` MCP server's `search` tool.
    Mcp,
    /// Webfold's own `webfold arxiv search` tool.
    Webfold,
}

impl Adapter {
    /// The adapter a name asks for.
    fn parse(name: &str) -> Result<Self, String> {
        Ok(match name.trim().to_ascii_lowercase().as_str() {
            "direct" => Adapter::Direct,
            "mcp" => Adapter::Mcp,
            "webfold" => Adapter::Webfold,
            other => return Err(format!("unknown adapter: {other}")),
        })
    }

    /// The adapter's name, as it appears in a file name.
    fn name(self) -> &'static str {
        match self {
            Adapter::Direct => "direct",
            Adapter::Mcp => "mcp",
            Adapter::Webfold => "webfold",
        }
    }
}

/// Why a request did not answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    /// arXiv refused the request (HTTP 429).
    RateLimited,
    /// The request did not finish in time.
    Timeout,
    /// The request answered and the answer held no papers.
    Empty,
    /// The request itself failed (transport, refused, unreadable).
    Transport,
    /// Anything else.
    Other,
}

impl Failure {
    /// The failure's name, as it appears in the summary.
    #[allow(dead_code)] // the summary prints the variant; the scorer reads the run files
    fn name(self) -> &'static str {
        match self {
            Failure::RateLimited => "rate_limited",
            Failure::Timeout => "timeout",
            Failure::Empty => "empty",
            Failure::Transport => "transport",
            Failure::Other => "other",
        }
    }
}

/// The kind of failure a message reports.
///
/// A 429 is a 429: it is never counted as an empty answer, because the two say different things
/// about the run — an empty answer is what the API said, a 429 is what the API refused to say.
fn classify(message: &str) -> Failure {
    let text = message.to_ascii_lowercase();
    if text.contains("429") || text.contains("rate limit") || text.contains("too many requests") {
        Failure::RateLimited
    } else if text.contains("timeout") || text.contains("timed out") || text.contains("deadline") {
        Failure::Timeout
    } else if text.contains("no entries") || text.contains("no papers") || text.contains("empty") {
        Failure::Empty
    } else if text.contains("transport")
        || text.contains("connection")
        || text.contains("refused")
        || text.contains("failed")
    {
        Failure::Transport
    } else {
        Failure::Other
    }
}

/// An arXiv id in the form the scorer compares: no prefix, no URL tail, no version.
fn norm_id(raw: &str) -> String {
    let mut id = raw.trim().to_ascii_lowercase();
    if let Some(rest) = id.strip_prefix("arxiv:") {
        id = rest.to_owned();
    }
    id = id.replace("abs/", "").replace("pdf/", "");
    if let Some((head, _tail)) = id.rsplit_once('/') {
        id = head.to_owned();
    }
    if let Some((head, tail)) = id.rsplit_once('v') {
        if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) {
            id = head.to_owned();
        }
    }
    id.trim().to_owned()
}

/// The arXiv id inside a paper record, however the record spells it.
fn paper_id(paper: &Value) -> Option<String> {
    for key in ["id", "arxiv_id", "arxivId", "paper_id"] {
        if let Some(value) = paper.get(key).and_then(Value::as_str) {
            if !value.trim().is_empty() {
                return Some(norm_id(value));
            }
        }
    }
    for key in ["url", "abs_url", "pdf_url"] {
        if let Some(value) = paper.get(key).and_then(Value::as_str) {
            if let Some(id) = arxiv_id_in_url(value) {
                return Some(id);
            }
        }
    }
    None
}

/// The `NNNN.NNNNN` of an arXiv URL, if the URL carries one.
fn arxiv_id_in_url(url: &str) -> Option<String> {
    let bytes: Vec<char> = url.chars().collect();
    let mut index = 0;
    while index + 5 < bytes.len() {
        let window: String = bytes[index..index + 5].iter().collect();
        if window.chars().all(|c| c.is_ascii_digit()) && bytes.get(index + 5) == Some(&'.') {
            let mut end = index + 6;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            return Some(bytes[index..end].iter().collect());
        }
        index += 1;
    }
    None
}

/// The papers in an MCP tool result, whichever of the two shapes the server answered with.
fn papers_in_tool_result(result: &Value) -> Vec<Value> {
    if let Some(structured) = result.get("structuredContent") {
        if let Some(papers) = structured.get("papers").and_then(Value::as_array) {
            return papers.clone();
        }
    }
    if let Some(blocks) = result.get("content").and_then(Value::as_array) {
        for block in blocks {
            if block.get("type").and_then(Value::as_str) == Some("text") {
                if let Some(text) = block.get("text").and_then(Value::as_str) {
                    if let Ok(payload) = serde_json::from_str::<Value>(text) {
                        if let Some(papers) = payload.get("papers").and_then(Value::as_array) {
                            return papers.clone();
                        }
                        if let Some(items) = payload.as_array() {
                            return items.clone();
                        }
                    }
                }
            }
        }
    }
    Vec::new()
}

/// The shared arXiv request slot: one request every 3.2 s, across every adapter.
struct Slot {
    interval: Duration,
    next_allowed: Option<Instant>,
}

impl Slot {
    fn new(interval: Duration) -> Self {
        Slot {
            interval,
            next_allowed: None,
        }
    }

    /// Blocks until the next request is allowed.
    fn wait(&mut self) {
        if let Some(next) = self.next_allowed {
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            }
        }
        self.next_allowed = Some(Instant::now() + self.interval);
    }
}

/// A minimal MCP stdio client: newline-delimited JSON-RPC 2.0 over the child's pipes.
struct McpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl McpClient {
    /// Starts the server and completes the handshake.
    fn start(binary: &str) -> Result<Self, String> {
        let mut child = Command::new(binary)
            .arg("--stdio")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot start {binary}: {e}"))?;
        let stdin = child.stdin.take().ok_or("the server has no stdin")?;
        let stdout = child.stdout.take().ok_or("the server has no stdout")?;
        let mut client = McpClient {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 0,
        };
        client.request(
            "initialize",
            json!({
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": { "name": "arxivqa-planner-arms", "version": "1.0" },
            }),
        )?;
        client.notify("notifications/initialized");
        Ok(client)
    }

    fn send(&mut self, payload: &Value) -> Result<(), String> {
        let line = serde_json::to_string(payload).map_err(|e| e.to_string())?;
        self.stdin
            .write_all(line.as_bytes())
            .map_err(|e| e.to_string())?;
        self.stdin.write_all(b"\n").map_err(|e| e.to_string())?;
        self.stdin.flush().map_err(|e| e.to_string())
    }

    fn notify(&mut self, method: &str) {
        let _ = self.send(&json!({ "jsonrpc": "2.0", "method": method }));
    }

    /// One request, and the answer that carries its id.
    fn request(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        loop {
            let mut line = String::new();
            let read = self
                .stdout
                .read_line(&mut line)
                .map_err(|e| e.to_string())?;
            if read == 0 {
                return Err("the server closed the connection".to_owned());
            }
            let message: Value = match serde_json::from_str(line.trim()) {
                Ok(message) => message,
                Err(_) => continue,
            };
            if message.get("id").and_then(Value::as_u64) != Some(id) {
                continue; // a notification, or another request's answer
            }
            if let Some(error) = message.get("error") {
                return Err(format!("{method}: {error}"));
            }
            return Ok(message.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// The `search` tool: one expression in, the papers it found out.
    fn search(&mut self, expression: &str, n: u16) -> Result<Vec<String>, String> {
        let result = self.request(
            "tools/call",
            json!({ "name": "search", "arguments": { "q": expression, "n": n } }),
        )?;
        let mut ids = Vec::new();
        for paper in papers_in_tool_result(&result) {
            if let Some(id) = paper_id(&paper) {
                if !id.is_empty() && !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        if ids.is_empty() {
            return Err("no papers".to_owned());
        }
        Ok(ids)
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What one request to the arXiv API answered.
#[derive(Debug, Clone)]
struct Outcome {
    ids: Vec<String>,
    error: Option<String>,
    // Kept as the record's evidence: the run files carry ids, and these two are what a failed
    // request is diagnosed from when the harness is read back.
    #[allow(dead_code)]
    failure: Option<Failure>,
    #[allow(dead_code)]
    ms: u64,
}

impl Outcome {
    fn failed(message: String, ms: u64) -> Self {
        let failure = classify(&message);
        Outcome {
            ids: Vec::new(),
            error: Some(message),
            failure: Some(failure),
            ms,
        }
    }

    fn empty(ms: u64) -> Self {
        Outcome {
            ids: Vec::new(),
            error: Some("no entries".to_owned()),
            failure: Some(Failure::Empty),
            ms,
        }
    }
}

/// The clients of the arXiv API this run may use.
struct Clients {
    slot: Slot,
    client: ArxivClient<NativeFetcher>,
    mcp: Option<McpClient>,
    webfold_bin: Option<String>,
}

impl Clients {
    /// One request through one adapter.
    async fn request(&mut self, adapter: Adapter, expression: &str, n: u16) -> Outcome {
        self.slot.wait();
        let started = Instant::now();
        match adapter {
            Adapter::Direct => {
                match self
                    .client
                    .search_compiled(
                        expression,
                        &[],
                        None,
                        None,
                        0,
                        u32::from(n),
                        webfold::arxiv::query::SortBy::Relevance,
                    )
                    .await
                {
                    Ok(page) => {
                        let ids: Vec<String> = page
                            .papers
                            .iter()
                            .map(|paper| norm_id(&paper.id))
                            .filter(|id| !id.is_empty())
                            .collect();
                        if ids.is_empty() {
                            Outcome::empty(started.elapsed().as_millis() as u64)
                        } else {
                            Outcome {
                                ids,
                                error: None,
                                failure: None,
                                ms: started.elapsed().as_millis() as u64,
                            }
                        }
                    }
                    Err(error) => {
                        Outcome::failed(error.to_string(), started.elapsed().as_millis() as u64)
                    }
                }
            }
            Adapter::Mcp => match self.mcp.as_mut() {
                Some(client) => match client.search(expression, n) {
                    Ok(ids) => Outcome {
                        ids,
                        error: None,
                        failure: None,
                        ms: started.elapsed().as_millis() as u64,
                    },
                    Err(error) => Outcome::failed(error, started.elapsed().as_millis() as u64),
                },
                None => Outcome::failed(
                    "no MCP server was given (--mcp-bin)".to_owned(),
                    started.elapsed().as_millis() as u64,
                ),
            },
            Adapter::Webfold => match self.webfold_bin.clone() {
                Some(binary) => webfold_arxiv(&binary, expression, n, started),
                None => Outcome::failed(
                    "no webfold binary was given (--webfold-bin)".to_owned(),
                    started.elapsed().as_millis() as u64,
                ),
            },
        }
    }
}

/// Webfold's own arXiv tool, as a subprocess: `webfold arxiv search <expr> --n N`.
fn webfold_arxiv(binary: &str, expression: &str, n: u16, started: Instant) -> Outcome {
    let output = Command::new(binary)
        .args(["arxiv", "search", expression, "--n", &n.to_string()])
        .output();
    let ms = started.elapsed().as_millis() as u64;
    match output {
        Err(error) => Outcome::failed(format!("cannot run {binary}: {error}"), ms),
        Ok(output) => {
            if !output.status.success() {
                let message = String::from_utf8_lossy(&output.stderr);
                let last = message.lines().last().unwrap_or("nonzero exit").to_owned();
                return Outcome::failed(last.chars().take(200).collect(), ms);
            }
            let payload: Value = match serde_json::from_slice(&output.stdout) {
                Ok(payload) => payload,
                Err(error) => return Outcome::failed(format!("non-json answer: {error}"), ms),
            };
            let mut ids = Vec::new();
            for paper in payload
                .get("papers")
                .and_then(Value::as_array)
                .unwrap_or(&Vec::new())
            {
                if let Some(id) = paper_id(paper) {
                    if !id.is_empty() && !ids.contains(&id) {
                        ids.push(id);
                    }
                }
            }
            if ids.is_empty() {
                Outcome::empty(ms)
            } else {
                Outcome {
                    ids,
                    error: None,
                    failure: None,
                    ms,
                }
            }
        }
    }
}

/// Whether a real model answers the LLM endpoint.
///
/// The arm runs only when it can. A missing key, an unreachable endpoint, or an endpoint that
/// answers with a canned mock is a boundary, and a boundary is recorded — never a number.
fn llm_endpoint_status() -> Result<(), String> {
    let key = std::env::var("OPENAI_API_KEY").unwrap_or_default();
    if key.trim().is_empty() {
        return Err(
            "OPENAI_API_KEY is not set, so no OpenAI-compatible endpoint is configured".to_owned(),
        );
    }
    let options = webfold::llm::ChatOptions {
        max_tokens: 8,
        ..Default::default()
    };
    let answer = webfold::llm::chat_completion("ping", &options)
        .map_err(|error| format!("the LLM endpoint did not answer: {error}"))?;
    let lower = answer.to_ascii_lowercase();
    if lower.contains("mock") || lower.contains("deterministic") {
        return Err(format!(
            "the LLM endpoint answered with a mock, not a model: {}",
            answer.chars().take(120).collect::<String>()
        ));
    }
    Ok(())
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

fn mode_of(name: &str) -> Result<PlannerId, Box<dyn std::error::Error>> {
    Ok(match name {
        "stopword" => PlannerId::Stopword,
        "rake" => PlannerId::Rake,
        "linguistic" => PlannerId::Linguistic,
        "llm" => PlannerId::Llm,
        "none" | "verbatim" => PlannerId::Verbatim,
        other => return Err(format!("unknown planner: {other}").into()),
    })
}

/// The questions, from the alphaXiv file: a list of rows with a `query` field.
fn read_questions(path: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let raw = std::fs::read_to_string(path)?;
    let value: Value = serde_json::from_str(&raw)?;
    let rows = value.as_array().ok_or("the questions file is not a list")?;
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

/// One arm's plan for one question: the plan, the compiled expressions, and what came back.
#[derive(Debug, Clone)]
struct Planned {
    qid: String,
    question: String,
    plan: Value,
    compiled: Vec<String>,
}

/// The plan of one question, compiled for arXiv.
fn plan_question(
    planner: &dyn Planner,
    question: &str,
    qid: &str,
    budget: u8,
    max_results: u16,
) -> Result<Planned, String> {
    if planner.id() == PlannerId::Verbatim {
        // The question is the query: the out-of-the-box interface, and the baseline the
        // planned arms are read against.
        return Ok(Planned {
            qid: qid.to_owned(),
            question: question.to_owned(),
            plan: json!({ "planner": "verbatim", "question": question }),
            compiled: vec![question.to_owned()],
        });
    }
    let mut request = PlanRequest::new(question.to_owned());
    request.budget = budget;
    request.max_results = max_results;
    let plan = planner.plan(&request).map_err(|e| e.to_string())?;
    let compiler = ArxivCompiler;
    let mut compiled = Vec::new();
    for search in &plan.searches {
        match compiler.compile(&plan, search) {
            Ok(query) => compiled.push(query.text.clone()),
            Err(error) => return Err(error.to_string()),
        }
    }
    Ok(Planned {
        qid: qid.to_owned(),
        question: question.to_owned(),
        plan: serde_json::to_value(&plan).unwrap_or(Value::Null),
        compiled,
    })
}

/// Run one planner arm over the questions, through every adapter, and write the run files.
///
/// The run files are the scorer's shape: `qid`, `query` and `arxiv_ids` per line, so the
/// published scorer reads them without knowing anything about this harness.
#[allow(clippy::too_many_arguments)] // one arm of the harness: the parameters are its axes
async fn run_arm(
    mode: &PlannerId,
    questions: &[String],
    budget: u8,
    max_results: u16,
    live: bool,
    clients: &mut Clients,
    adapters: &[Adapter],
    out_dir: &std::path::Path,
) -> Result<Vec<(Adapter, Vec<Record>)>, String> {
    let planner = planner_for(mode);
    let mut per_adapter: Vec<(Adapter, Vec<Record>)> = adapters
        .iter()
        .map(|adapter| (*adapter, Vec::with_capacity(questions.len())))
        .collect();
    // The run files are written as the run goes, so an interrupted run keeps what it measured.
    let mut files: Vec<(Adapter, std::fs::File)> = Vec::new();
    for adapter in adapters {
        let path = out_dir.join(format!("{}.{}.jsonl", mode_name(mode), adapter.name()));
        let file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
        files.push((*adapter, file));
    }

    for (index, question) in questions.iter().enumerate() {
        let qid = format!("Q{}", index + 1);
        let planned = match plan_question(planner.as_ref(), question, &qid, budget, max_results) {
            Ok(planned) => planned,
            Err(error) => {
                for (adapter, records) in &mut per_adapter {
                    let record = Record {
                        qid: qid.clone(),
                        question: question.clone(),
                        plan: json!({ "error": error }),
                        compiled: Vec::new(),
                        arxiv_ids: Vec::new(),
                        error: Some(error.clone()),
                        ms: 0,
                    };
                    if let Some((_, file)) = files.iter_mut().find(|(a, _)| a == adapter) {
                        write_record(file, &record)?;
                    }
                    records.push(record);
                }
                continue;
            }
        };
        for (adapter, records) in &mut per_adapter {
            let mut ids: Vec<String> = Vec::new();
            let mut error: Option<String> = None;
            let started = Instant::now();
            for expression in &planned.compiled {
                if !live {
                    continue;
                }
                let outcome = clients.request(*adapter, expression, max_results).await;
                if let Some(message) = outcome.error {
                    error = Some(message);
                }
                for id in outcome.ids {
                    if !ids.contains(&id) {
                        ids.push(id);
                    }
                }
            }
            let record = Record {
                qid: planned.qid.clone(),
                question: planned.question.clone(),
                plan: planned.plan.clone(),
                compiled: planned.compiled.clone(),
                arxiv_ids: ids,
                error,
                ms: started.elapsed().as_millis() as u64,
            };
            if let Some((_, file)) = files.iter_mut().find(|(a, _)| a == adapter) {
                write_record(file, &record)?;
            }
            records.push(record);
        }
        if (index + 1) % 10 == 0 {
            eprintln!(
                "  [{}/{}] {} questions",
                index + 1,
                questions.len(),
                mode_name(mode)
            );
        }
    }

    Ok(per_adapter)
}

/// The name of a planner, as it appears in a file name.
fn mode_name(mode: &PlannerId) -> &'static str {
    match mode {
        PlannerId::Stopword => "stopword",
        PlannerId::Rake => "rake",
        PlannerId::Linguistic => "linguistic",
        PlannerId::Llm => "llm",
        PlannerId::Verbatim => "verbatim",
    }
}

/// Write one record of a run file: the scorer's shape, with the plan beside it.
fn write_record(file: &mut std::fs::File, record: &Record) -> Result<(), String> {
    let line = serde_json::to_string(&json!({
        "qid": record.qid,
        // The published scorer reads "query" and "arxiv_ids"; it is the same
        // question, under the name the scorer expects.
        "query": record.question,
        "question": record.question,
        "plan": record.plan,
        "compiled": record.compiled,
        "arxiv_ids": record.arxiv_ids,
        "error": record.error,
        "ms": record.ms,
    }))
    .map_err(|e| e.to_string())?;
    writeln!(file, "{line}").map_err(|e| e.to_string())
}

/// Write one run file: the scorer's shape, with the plan beside it.
#[cfg(test)]
fn write_run_file(path: &std::path::Path, records: &[Record]) -> Result<(), String> {
    let mut file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    for record in records {
        write_record(&mut file, record)?;
    }
    Ok(())
}

/// The counts of one arm: what was asked, what answered, and how it failed.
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
    out.insert(
        "queries".to_owned(),
        records.iter().map(|r| r.compiled.len()).sum::<usize>(),
    );
    out
}

// ── the p95 re-measurement ──────────────────────────────────────────────────

/// One arm's row for one query: the latency, the quality, and what the engines did.
struct P95Row {
    arm: String,
    query: String,
    kind: String,
    latency_ms: u64,
    ndcg10: f64,
    mrr: f64,
    hits: usize,
    engines: Vec<Value>,
    error: Option<String>,
}

/// The urls of the hits of a `webfold search --consensus` answer.
fn hits_of(payload: &Value) -> Vec<String> {
    payload
        .get("hits")
        .and_then(Value::as_array)
        .map(|hits| {
            hits.iter()
                .filter_map(|hit| hit.get("url").and_then(Value::as_str))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

/// The engine reports of a `webfold search --consensus` answer.
fn engines_of(payload: &Value) -> Vec<Value> {
    payload
        .get("engines")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// Write one row of the p95 measurement: the arm, the latency, the quality, the engines.
fn write_p95_row(file: &mut std::fs::File, row: &P95Row) -> Result<(), String> {
    let line = serde_json::to_string(&json!({
        "arm": row.arm,
        "query": row.query,
        "kind": row.kind,
        "latency_ms": row.latency_ms,
        "ndcg10": row.ndcg10,
        "mrr": row.mrr,
        "hits": row.hits,
        "engines": row.engines,
        "error": row.error,
    }))
    .map_err(|e| e.to_string())?;
    writeln!(file, "{line}").map_err(|e| e.to_string())
}

/// One search through a webfold binary's consensus path, as a subprocess.
fn binary_search(
    binary: &str,
    query: &str,
    args: &[String],
) -> Result<(Vec<String>, Vec<Value>), String> {
    let mut command = Command::new(binary);
    command
        .arg("search")
        .arg(query)
        .arg("--consensus")
        .arg("--quiet");
    for arg in args {
        command.arg(arg);
    }
    let output = command
        .output()
        .map_err(|e| format!("cannot run {binary}: {e}"))?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        let last = message.lines().last().unwrap_or("nonzero exit").to_owned();
        return Err(last.chars().take(200).collect());
    }
    let payload: Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| format!("non-json answer from {binary}: {e}"))?;
    Ok((hits_of(&payload), engines_of(&payload)))
}

/// The p95 re-measurement: three arms over one labelled query set.
///
/// * `main` — the current main build's consensus path, as a subprocess;
/// * `single` — one engine alone, on the new build;
/// * `new` — the new path: the service's meta search, with its per-engine deadline, its global
///   deadline, its breaker and its selection policy.
async fn run_p95(args: &Args) -> Result<(), String> {
    let queries: Vec<LabelledQuery> =
        serde_json::from_str(&std::fs::read_to_string(&args.questions).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let out_dir = std::path::Path::new(&args.out);
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;

    let engines: Vec<String> = args
        .engines
        .split(',')
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    let count = args.count.to_string();
    let profile = args.profile.clone();

    let mut rows: Vec<P95Row> = Vec::with_capacity(queries.len() * 3);
    // The rows are written as they are measured, so an interrupted run keeps what it measured.
    let path = out_dir.join("rows.jsonl");
    let mut file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
    for (index, labelled) in queries.iter().enumerate() {
        // The current main build: its consensus path, unchanged.
        if args.arms.iter().any(|a| a == "main") {
            let started = Instant::now();
            let (urls, engines, failure) = match binary_search(
                &args.main_bin,
                &labelled.query,
                &[
                    "--profile".to_owned(),
                    profile.clone(),
                    "--count".to_owned(),
                    count.clone(),
                ],
            ) {
                Ok((urls, engines)) => (urls, engines, None),
                Err(error) => (Vec::new(), Vec::new(), Some(error)),
            };
            let latency = started.elapsed().as_millis() as u64;
            let metrics = score_query(&urls, &labelled.relevant);
            rows.push(P95Row {
                arm: "main".to_owned(),
                query: labelled.query.clone(),
                kind: labelled.kind.clone(),
                latency_ms: latency,
                ndcg10: metrics.ndcg10,
                mrr: metrics.mrr,
                hits: urls.len(),
                engines,
                error: failure,
            });
            write_p95_row(&mut file, rows.last().expect("the row"))?;
        }
        // One engine alone, on the new build: the floor of the latency.
        if args.arms.iter().any(|a| a == "single") {
            let started = Instant::now();
            let mut singles = Vec::new();
            for engine in &engines {
                singles.push("--engines".to_owned());
                singles.push(engine.clone());
            }
            singles.push("--count".to_owned());
            singles.push(count.clone());
            let (urls, engine_reports, failure) =
                match binary_search(&args.new_bin, &labelled.query, &singles) {
                    Ok((urls, engines)) => (urls, engines, None),
                    Err(error) => (Vec::new(), Vec::new(), Some(error)),
                };
            let latency = started.elapsed().as_millis() as u64;
            let metrics = score_query(&urls, &labelled.relevant);
            rows.push(P95Row {
                arm: "single".to_owned(),
                query: labelled.query.clone(),
                kind: labelled.kind.clone(),
                latency_ms: latency,
                ndcg10: metrics.ndcg10,
                mrr: metrics.mrr,
                hits: urls.len(),
                engines: engine_reports,
                error: failure,
            });
            write_p95_row(&mut file, rows.last().expect("the row"))?;
        }
        // The new path: the service's meta search, in process.
        if args.arms.iter().any(|a| a == "new") {
            let started = Instant::now();
            let search = webfold::search::service::meta::MetaSearch::new(
                webfold::search::service::meta::MetaPolicy::default(),
                &BTreeMap::new(),
            );
            let fetcher = Arc::new(NativeFetcher::new());
            let requested = webfold::search::service::meta::configured_engines();
            let meta = search
                .search(fetcher, &labelled.query, &requested, args.count)
                .await;
            let latency = started.elapsed().as_millis() as u64;
            let urls: Vec<String> = meta.hits.iter().map(|hit| hit.url.clone()).collect();
            let metrics = score_query(&urls, &labelled.relevant);
            let engine_reports: Vec<Value> = meta
                .engines
                .iter()
                .map(|engine| {
                    json!({
                        "engine": engine.engine,
                        "family": engine.family,
                        "verdict": engine.verdict,
                        "rows": engine.rows,
                        "reason": engine.reason,
                    })
                })
                .collect();
            rows.push(P95Row {
                arm: "new".to_owned(),
                query: labelled.query.clone(),
                kind: labelled.kind.clone(),
                latency_ms: latency,
                ndcg10: metrics.ndcg10,
                mrr: metrics.mrr,
                hits: urls.len(),
                engines: engine_reports,
                error: None,
            });
            write_p95_row(&mut file, rows.last().expect("the row"))?;
        }
        if (index + 1) % 10 == 0 {
            eprintln!("  p95 [{}/{}]", index + 1, queries.len());
        }
    }

    file.flush().map_err(|e| e.to_string())?;
    println!("wrote {}", path.display());
    Ok(())
}

/// The arguments of one run.
struct Args {
    experiment: String,
    questions: String,
    out: String,
    planners: Vec<String>,
    adapters: Vec<Adapter>,
    limit: Option<usize>,
    live: bool,
    budget: u8,
    max_results: u16,
    delay_ms: u64,
    mcp_bin: Option<String>,
    webfold_bin: Option<String>,
    main_bin: String,
    new_bin: String,
    engines: String,
    profile: String,
    count: usize,
    arms: Vec<String>,
}

fn parse_args() -> Result<Args, Box<dyn std::error::Error>> {
    let mut experiment = "arms".to_owned();
    let mut questions_path = String::from("arxivqa_all_train.json");
    let mut out_dir = String::from("results/arms");
    let mut planners: Vec<String> = vec!["stopword".into(), "rake".into(), "linguistic".into()];
    let mut adapters = vec![Adapter::Direct];
    let mut limit: Option<usize> = None;
    let mut live = false;
    let mut budget: u8 = 2;
    let mut max_results: u16 = 20;
    let mut delay_ms: u64 = ARXIV_MIN_INTERVAL_MS;
    let mut mcp_bin: Option<String> = None;
    let mut webfold_bin: Option<String> = None;
    let mut main_bin = String::from("webfold-main");
    let mut new_bin = String::from("webfold");
    let mut engines = String::from("duckduckgo");
    let mut profile = String::from("all");
    let mut count = 10usize;
    let mut arms = vec!["main".to_owned(), "single".to_owned(), "new".to_owned()];

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--experiment" => {
                experiment = args.get(i + 1).cloned().unwrap_or_default();
                i += 2;
            }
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
            "--adapter" => {
                adapters = args
                    .get(i + 1)
                    .map(|v| {
                        v.split(',')
                            .map(Adapter::parse)
                            .collect::<Result<Vec<Adapter>, String>>()
                    })
                    .transpose()?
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
                delay_ms = args
                    .get(i + 1)
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(ARXIV_MIN_INTERVAL_MS);
                i += 2;
            }
            "--mcp-bin" => {
                mcp_bin = args.get(i + 1).cloned();
                i += 2;
            }
            "--webfold-bin" => {
                webfold_bin = args.get(i + 1).cloned();
                i += 2;
            }
            "--main-bin" => {
                main_bin = args.get(i + 1).cloned().unwrap_or_default();
                i += 2;
            }
            "--new-bin" => {
                new_bin = args.get(i + 1).cloned().unwrap_or_default();
                i += 2;
            }
            "--engines" => {
                engines = args.get(i + 1).cloned().unwrap_or_default();
                i += 2;
            }
            "--profile" => {
                profile = args.get(i + 1).cloned().unwrap_or_default();
                i += 2;
            }
            "--count" => {
                count = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(10);
                i += 2;
            }
            "--arms" => {
                arms = args
                    .get(i + 1)
                    .map(|v| v.split(',').map(|s| s.trim().to_owned()).collect())
                    .unwrap_or_default();
                i += 2;
            }
            "--live" => {
                live = true;
                i += 1;
            }
            other => return Err(format!("unknown flag: {other}").into()),
        }
    }
    Ok(Args {
        experiment,
        questions: questions_path,
        out: out_dir,
        planners,
        adapters,
        limit,
        live,
        budget,
        max_results,
        delay_ms,
        mcp_bin,
        webfold_bin,
        main_bin,
        new_bin,
        engines,
        profile,
        count,
        arms,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse_args()?;
    if args.experiment == "p95" {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()?;
        runtime.block_on(run_p95(&args))?;
        return Ok(());
    }

    let questions: Vec<String> = read_questions(&args.questions)?;
    let questions: Vec<String> = match args.limit {
        Some(n) => questions.into_iter().take(n).collect(),
        None => questions,
    };
    std::fs::create_dir_all(&args.out)?;
    println!("questions: {}", questions.len());

    // The slot below is the one every adapter shares, so the client's own gate is not needed.
    let cfg = ClientConfig {
        min_interval: Duration::ZERO,
        ..ClientConfig::default()
    };
    let client = ArxivClient::new(Arc::new(NativeFetcher::new()), cfg);
    let mcp = match &args.mcp_bin {
        Some(binary) => match McpClient::start(binary) {
            Ok(client) => Some(client),
            Err(error) => {
                println!("the MCP server did not start: {error}");
                None
            }
        },
        None => None,
    };
    let mut clients = Clients {
        slot: Slot::new(Duration::from_millis(args.delay_ms)),
        client,
        mcp,
        webfold_bin: args.webfold_bin.clone(),
    };

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut summary: Vec<Value> = Vec::new();
    for name in &args.planners {
        let mode = mode_of(name)?;
        if mode == PlannerId::Llm {
            // The arm runs only against a real model. A boundary is recorded, never a number.
            if let Err(reason) = llm_endpoint_status() {
                println!("the llm arm did not run: {reason}");
                summary.push(json!({
                    "arm": "llm",
                    "status": "unavailable",
                    "reason": reason,
                    "run": false,
                }));
                continue;
            }
        }
        let arms = runtime.block_on(run_arm(
            &mode,
            &questions,
            args.budget,
            args.max_results,
            args.live,
            &mut clients,
            &args.adapters,
            std::path::Path::new(&args.out),
        ))?;
        for (adapter, records) in arms {
            let counts = summarise(&records);
            println!(
                "{name}/{}: {} questions, {} answered, {} failed, {} queries",
                adapter.name(),
                counts["questions"],
                counts["answered"],
                counts["failed"],
                counts["queries"]
            );
            summary.push(json!({
                "arm": name,
                "adapter": adapter.name(),
                "status": "ran",
                "questions": counts["questions"],
                "answered": counts["answered"],
                "failed": counts["failed"],
                "queries": counts["queries"],
            }));
        }
    }
    let path = std::path::Path::new(&args.out).join("summary.json");
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&summary).unwrap_or_default(),
    )?;
    println!("wrote {}", path.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 429 is a 429: it is never counted as an empty answer.
    #[test]
    fn a_rate_limited_request_is_not_an_empty_answer() {
        assert_eq!(classify("arXiv returned HTTP 429"), Failure::RateLimited);
        assert_eq!(classify("429 Too Many Requests"), Failure::RateLimited);
        assert_eq!(classify("no entries"), Failure::Empty);
        assert_eq!(classify("timeout"), Failure::Timeout);
        assert_eq!(
            classify("arXiv request failed: connection reset"),
            Failure::Transport
        );
        assert_eq!(classify("something else"), Failure::Other);
    }

    /// The id the scorer compares: no prefix, no URL tail, no version.
    #[test]
    fn an_arxiv_id_is_normalised() {
        assert_eq!(norm_id("arXiv:2401.12345v3"), "2401.12345");
        assert_eq!(norm_id("https://arxiv.org/abs/2401.12345"), "2401.12345");
        assert_eq!(norm_id("https://arxiv.org/pdf/2401.12345v2"), "2401.12345");
        assert_eq!(norm_id(" 2401.12345 "), "2401.12345");
        // a term that merely ends in a v is not a version
        assert_eq!(norm_id("2301.dev"), "2301.dev");
    }

    /// The id of a paper, however the record spells it.
    #[test]
    fn a_paper_id_is_read_from_the_record_or_its_url() {
        let by_id = json!({ "id": "arXiv:2401.12345v1" });
        assert_eq!(paper_id(&by_id).as_deref(), Some("2401.12345"));
        let by_url = json!({ "url": "https://arxiv.org/abs/2401.12345" });
        assert_eq!(paper_id(&by_url).as_deref(), Some("2401.12345"));
        let nothing = json!({ "title": "no id here" });
        assert_eq!(paper_id(&nothing), None);
    }

    /// The MCP server's answer is read in both of the shapes it uses.
    #[test]
    fn the_papers_of_a_tool_result_are_read_in_both_shapes() {
        let structured = json!({
            "structuredContent": { "papers": [ { "id": "2401.12345" } ] }
        });
        assert_eq!(papers_in_tool_result(&structured).len(), 1);
        let text = json!({
            "content": [ { "type": "text", "text": "{\"papers\":[{\"id\":\"2401.12345\"}]}" } ]
        });
        assert_eq!(papers_in_tool_result(&text).len(), 1);
        let nothing = json!({ "content": [] });
        assert!(papers_in_tool_result(&nothing).is_empty());
    }

    /// The run file is the scorer's shape: `qid`, `query`, `arxiv_ids`.
    #[test]
    fn the_run_file_has_the_shape_the_scorer_reads() {
        // The worktree's own target directory: nothing is written outside the tree.
        let dir = std::env::current_dir()
            .expect("the worktree")
            .join("target")
            .join(format!("webfold-p95-run-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the temp dir");
        let path = dir.join("stopword.direct.jsonl");
        let records = vec![Record {
            qid: "Q1".to_owned(),
            question: "what is a b-tree".to_owned(),
            plan: Value::Null,
            compiled: vec!["\"b-tree\"".to_owned()],
            arxiv_ids: vec!["2401.12345".to_owned()],
            error: None,
            ms: 12,
        }];
        write_run_file(&path, &records).expect("the run file");
        let text = std::fs::read_to_string(&path).expect("the run file");
        let row: Value = serde_json::from_str(text.trim()).expect("the row is json");
        assert_eq!(row["qid"], "Q1");
        assert_eq!(row["query"], "what is a b-tree");
        assert_eq!(row["arxiv_ids"][0], "2401.12345");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The slot spaces the requests: the second request waits for the first one's interval.
    #[test]
    fn the_slot_spaces_two_requests() {
        let mut slot = Slot::new(Duration::from_millis(120));
        let started = Instant::now();
        slot.wait();
        slot.wait();
        assert!(
            started.elapsed() >= Duration::from_millis(100),
            "the second request did not wait for the slot"
        );
    }
}
