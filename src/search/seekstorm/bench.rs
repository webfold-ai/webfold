//! The measurement half: the driver that runs the protocol, and the results file.
//!
//! The reference's client (`src/client.py`) starts an engine, warms it up for 20 seconds,
//! then runs the query set ten times and records the **wall time of the round trip** — the
//! write of the query line and the read of the answer line, over a pipe. The harness does
//! the same, and it drives its own `serve` process the same way, so the number it reports
//! is the number the reference's client would report for the same engine.
//!
//! The results file has the reference's shape, so the two can be compared with the same
//! reader:
//!
//! ```json
//! {"details": {"<arm>": {...}}, "results": {"<COMMAND>": {"<arm>": [{"query": ..., "tags": [...], "count": 3, "duration": [12, 13, ...]}]}}}
//! ```

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

use crate::search::seekstorm::index::{Arm, CorpusIndex};
use crate::search::seekstorm::protocol::Command as ProtocolCommand;
use crate::search::seekstorm::query;

/// The reference's warm-up: seconds of queries before the measurement starts. The
/// reference fork shortened it from 60 to 20 and states that next to its results.
pub const WARMUP_SECONDS: u64 = 20;

/// The reference's measured iterations.
pub const NUM_ITER: u32 = 10;

/// The seed of the harness's shuffle. The reference shuffles with Python's `random.seed(2)`;
/// the harness shuffles with its own generator, so the *order* differs and the per-query
/// statistics do not (the reference keeps the ten durations of every query and reports
/// their median).
pub const SHUFFLE_SEED: u64 = 0x5EED_1234_ABCD_0001;

/// One query of the reference's query set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuerySpec {
    /// The query string, as the protocol carries it.
    pub query: String,
    /// The reference's tags for it (`intersection`, `union`, `phrase`, ...).
    pub tags: Vec<String>,
}

/// One query's result: the answer and the ten measured durations, in microseconds.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryResult {
    /// The query string.
    pub query: String,
    /// The reference's tags for it.
    pub tags: Vec<String>,
    /// The answer, or `-1` when the query was unsupported.
    pub count: i64,
    /// The measured durations, in microseconds, one per iteration.
    pub durations: Vec<u64>,
    /// The arm's top ten, by document id.
    pub ranking: Vec<u64>,
    /// The top one's score: the incumbent's BM25 score, or the cell path's ranking key.
    pub top_score: f64,
    /// The bounds on the top one's score cell (the cell arms only).
    pub bounds: Option<(i64, i64)>,
}

/// Read the reference's query file: one JSON document per line, with `query` and `tags`.
pub fn read_queries(path: &Path) -> io::Result<Vec<QuerySpec>> {
    let file = std::fs::File::open(path)?;
    let reader = BufReader::new(file);
    let mut out = Vec::new();
    for (n, line) in reader.lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(&line).map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}:{}: not a query: {e}", path.display(), n + 1),
            )
        })?;
        let query = value
            .get("query")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("{}:{}: no query field", path.display(), n + 1),
                )
            })?
            .to_string();
        let tags = value
            .get("tags")
            .and_then(serde_json::Value::as_array)
            .map(|tags| {
                tags.iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        out.push(QuerySpec { query, tags });
    }
    Ok(out)
}

/// The `serve` child the driver talks to.
struct Server {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Server {
    /// Start a `serve` process over the corpus.
    fn spawn(corpus: &Path, arm: Arm) -> io::Result<Self> {
        let exe = std::env::current_exe()?;
        let mut child = Command::new(exe)
            .arg("serve")
            .arg("--corpus")
            .arg(corpus)
            .arg("--arm")
            .arg(arm.name())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| io::Error::new(io::ErrorKind::Other, "serve: no stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::new(io::ErrorKind::Other, "serve: no stdout"))?;
        Ok(Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
        })
    }

    /// Ask one question and time the round trip. Returns the answer and the microseconds.
    fn ask(&mut self, command: ProtocolCommand, query: &str) -> io::Result<(i64, u64)> {
        let start = Instant::now();
        writeln!(self.stdin, "{}\t{}", command.name(), query)?;
        self.stdin.flush()?;
        let mut line = String::new();
        let read = self.stdout.read_line(&mut line)?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "serve: no answer",
            ));
        }
        let elapsed = start.elapsed().as_micros() as u64;
        let answer = line.trim();
        if answer == "UNSUPPORTED" {
            return Ok((-1, elapsed));
        }
        let count = answer.parse::<i64>().map_err(|e| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("serve: not an answer: {answer:?} ({e})"),
            )
        })?;
        Ok((count, elapsed))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Run the protocol over the query set, for every command, and collect the durations.
///
/// The shape of the run is the reference's: a warm-up of at least one full pass over the
/// query set (and until the warm-up time is up), then `iterations` measured passes. Every
/// query's ten durations are kept, sorted, exactly as the reference keeps them.
pub fn run(
    corpus: &Path,
    queries: &[QuerySpec],
    arm: Arm,
    commands: &[ProtocolCommand],
    warmup: Duration,
    iterations: u32,
    index: &CorpusIndex,
) -> io::Result<BTreeMap<String, Vec<QueryResult>>> {
    let order = shuffled_order(queries.len());
    let mut results: BTreeMap<String, Vec<QueryResult>> = BTreeMap::new();
    // One `serve` process for every command: the index does not change between the
    // commands, and the warm-up of each command covers the state it needs.
    let mut server = Server::spawn(corpus, arm)?;
    for command in commands {
        // Warm-up: keep asking until the warm-up time is up. The first pass also covers
        // the index build, which happens inside the `serve` process.
        let warmup_start = Instant::now();
        loop {
            for index in &order {
                let _ = server.ask(*command, &queries[*index].query)?;
            }
            if warmup_start.elapsed() >= warmup {
                break;
            }
        }
        // Measure.
        let mut per_query: Vec<QueryResult> = queries
            .iter()
            .map(|q| QueryResult {
                query: q.query.clone(),
                tags: q.tags.clone(),
                count: 0,
                durations: Vec::new(),
                ranking: Vec::new(),
                top_score: 0.0,
                bounds: None,
            })
            .collect();
        for _ in 0..iterations {
            for index in &order {
                let (count, micros) = server.ask(*command, &queries[*index].query)?;
                let entry = &mut per_query[*index];
                if count < 0 {
                    // The reference records an unsupported query as `-1` with no durations.
                    entry.count = -1;
                    entry.durations.clear();
                } else {
                    entry.count = count;
                    entry.durations.push(micros);
                }
            }
        }
        for entry in &mut per_query {
            entry.durations.sort_unstable();
            // The ranking is not part of the wire protocol: it is computed here, over the
            // same index, so the results file carries what each arm ranked.
            if let Some(parsed) = query::parse(&entry.query) {
                let (hits, bounds) = index.rank_with_bounds(&parsed, arm, 10);
                entry.top_score = hits.first().map(|hit| hit.score).unwrap_or(0.0);
                entry.ranking = hits.into_iter().map(|hit| hit.doc_id).collect();
                entry.bounds = bounds;
            }
        }
        results.insert(command.name().to_string(), per_query);
    }
    Ok(results)
}

/// The order the queries are asked in: the reference's shuffle, with the harness's
/// generator. The order does not change a query's own statistics; it only keeps the
/// warm-up from following the file's shape (all the phrases, then all the intersections,
/// then all the unions).
fn shuffled_order(len: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..len).collect();
    let mut state = SHUFFLE_SEED;
    for i in (1..len).rev() {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let j = (state % (i as u64 + 1)) as usize;
        order.swap(i, j);
    }
    order
}

/// Write the results file in the reference's shape.
pub fn write_results(
    path: &Path,
    arm: Arm,
    results: &BTreeMap<String, Vec<QueryResult>>,
    details: &serde_json::Value,
) -> io::Result<()> {
    let mut by_command = serde_json::Map::new();
    for (command, entries) in results {
        let rows: Vec<serde_json::Value> = entries
            .iter()
            .map(|entry| {
                serde_json::json!({
                    "query": entry.query,
                    "tags": entry.tags,
                    "count": entry.count,
                    "duration": entry.durations,
                    "ranking": entry.ranking,
                    "top_score": entry.top_score,
                    "bounds": entry.bounds.map(|(lower, upper)| serde_json::json!([lower, upper])),
                })
            })
            .collect();
        by_command.insert(command.clone(), serde_json::json!({ arm.name(): rows }));
    }
    let mut by_arm = serde_json::Map::new();
    by_arm.insert(arm.name().to_string(), details.clone());
    let document = serde_json::json!({ "details": by_arm, "results": by_command });
    let text = serde_json::to_string_pretty(&document)?;
    std::fs::write(path, text)
}
