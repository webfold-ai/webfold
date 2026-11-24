//! `webfold-seekstorm` — the seekstorm reference protocol, against webfold's own index.
//!
//! The harness that runs `webfold-dag/planning/query-side-instruments.md`'s Q4: the
//! English Wikipedia corpus, the AOL query set, three query shapes and three modes, the
//! same protocol the reference engines speak.
//!
//! ```text
//! webfold-seekstorm index --corpus corpus.json
//! webfold-seekstorm serve --corpus corpus.json [--arm postings-bm25]
//! webfold-seekstorm bench --corpus corpus.json --queries queries.txt --out results.json [--arm rrf-exact]
//! ```
//!
//! `serve` speaks the reference's wire protocol (`<COMMAND>\t<query>` in, one integer
//! line out), so the reference's own client can drive it.
//!
//! The harness lives with the search core, which is behind the `native` feature; the
//! binary is registered without a `required-features` entry (the crate's `Cargo.toml` does
//! not change for this work), so it says so plainly when it is built without the feature.

#[cfg(feature = "native")]
fn main() -> std::process::ExitCode {
    harness::main()
}

#[cfg(not(feature = "native"))]
fn main() -> std::process::ExitCode {
    eprintln!("webfold-seekstorm: the seekstorm protocol harness needs the `native` feature");
    std::process::ExitCode::FAILURE
}

#[cfg(feature = "native")]
mod harness {
    use std::path::PathBuf;
    use std::process::ExitCode;
    use std::time::Instant;

    use webfold::search::seekstorm::index::Arm;
    use webfold::search::seekstorm::protocol::Command;
    use webfold::search::seekstorm::{bench, corpus, index, protocol};

    /// The usage, printed on a bad invocation.
    const USAGE: &str = "usage:
  webfold-seekstorm index --corpus <corpus.json>
  webfold-seekstorm serve --corpus <corpus.json> [--arm <postings-bm25|postings-bm25-alt|rrf-exact>]
  webfold-seekstorm bench --corpus <corpus.json> --queries <queries.txt> --out <results.json>
                           [--arm <name>] [--warmup <seconds>] [--iterations <n>]";

    pub fn main() -> ExitCode {
        let args: Vec<String> = std::env::args().skip(1).collect();
        match run(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("webfold-seekstorm: {message}");
                ExitCode::FAILURE
            }
        }
    }

    fn run(args: &[String]) -> Result<(), String> {
        let Some(mode) = args.first() else {
            return Err(format!("no mode\n{USAGE}"));
        };
        let flags = Flags::parse(&args[1..])?;
        match mode.as_str() {
            "index" => index_command(&flags),
            "serve" => serve_command(&flags),
            "bench" => bench_command(&flags),
            other => Err(format!("unknown mode {other:?}\n{USAGE}")),
        }
    }

    /// The parsed flags.
    struct Flags {
        corpus: Option<PathBuf>,
        queries: Option<PathBuf>,
        out: Option<PathBuf>,
        arm: Arm,
        warmup: u64,
        iterations: u32,
    }

    impl Flags {
        fn parse(args: &[String]) -> Result<Self, String> {
            let mut flags = Self {
                corpus: None,
                queries: None,
                out: None,
                arm: Arm::CellMeet,
                warmup: bench::WARMUP_SECONDS,
                iterations: bench::NUM_ITER,
            };
            let mut i = 0usize;
            while i < args.len() {
                let flag = args[i].clone();
                let mut value = |i: &mut usize| -> Result<String, String> {
                    *i += 1;
                    args.get(*i)
                        .cloned()
                        .ok_or_else(|| format!("{flag} needs a value"))
                };
                match flag.as_str() {
                    "--corpus" => flags.corpus = Some(PathBuf::from(value(&mut i)?)),
                    "--queries" => flags.queries = Some(PathBuf::from(value(&mut i)?)),
                    "--out" => flags.out = Some(PathBuf::from(value(&mut i)?)),
                    "--arm" => {
                        let name = value(&mut i)?;
                        flags.arm =
                            Arm::from_name(&name).ok_or_else(|| format!("unknown arm {name:?}"))?;
                    }
                    "--warmup" => {
                        let raw = value(&mut i)?;
                        flags.warmup = raw.parse().map_err(|e| format!("--warmup: {e}"))?;
                    }
                    "--iterations" => {
                        let raw = value(&mut i)?;
                        flags.iterations = raw.parse().map_err(|e| format!("--iterations: {e}"))?;
                    }
                    other => return Err(format!("unknown flag {other:?}\n{USAGE}")),
                }
                i += 1;
            }
            Ok(flags)
        }

        fn corpus(&self) -> Result<&PathBuf, String> {
            self.corpus
                .as_ref()
                .ok_or_else(|| "--corpus is required".to_string())
        }
    }

    /// Build the index and report what it is.
    fn index_command(flags: &Flags) -> Result<(), String> {
        let corpus = flags.corpus()?;
        let docs = corpus::read_corpus(corpus).map_err(|e| format!("{}: {e}", corpus.display()))?;
        let start = Instant::now();
        let index = index::CorpusIndex::build(&docs);
        let elapsed = start.elapsed().as_secs_f64();
        let stats = serde_json::json!({
            "corpus": corpus.display().to_string(),
            "n_docs": index.n_docs(),
            "n_terms": index.n_terms(),
            "n_postings": index.n_postings(),
            "total_tokens": index.total_len(),
            "avgdl": index.avgdl(),
            "build_seconds": elapsed,
        });
        println!(
            "{}",
            serde_json::to_string_pretty(&stats).map_err(|e| e.to_string())?
        );
        Ok(())
    }

    /// Serve the reference's wire protocol on stdin/stdout.
    fn serve_command(flags: &Flags) -> Result<(), String> {
        let corpus = flags.corpus()?;
        let docs = corpus::read_corpus(corpus).map_err(|e| format!("{}: {e}", corpus.display()))?;
        let index = index::CorpusIndex::build(&docs);
        let stdin = std::io::stdin();
        let mut stdout = std::io::stdout();
        protocol::serve(&index, flags.arm, stdin.lock(), &mut stdout).map_err(|e| e.to_string())
    }

    /// Run the protocol and write the results file.
    fn bench_command(flags: &Flags) -> Result<(), String> {
        let corpus = flags.corpus()?;
        let queries_path = flags
            .queries
            .as_ref()
            .ok_or_else(|| "--queries is required".to_string())?;
        let queries = bench::read_queries(queries_path)
            .map_err(|e| format!("{}: {e}", queries_path.display()))?;
        let docs = corpus::read_corpus(corpus).map_err(|e| format!("{}: {e}", corpus.display()))?;
        let start = Instant::now();
        let index = index::CorpusIndex::build(&docs);
        let build_seconds = start.elapsed().as_secs_f64();
        let details = serde_json::json!({
            "arm": flags.arm.name(),
            "corpus": corpus.display().to_string(),
            "queries": queries_path.display().to_string(),
            "n_queries": queries.len(),
            "n_docs": index.n_docs(),
            "n_terms": index.n_terms(),
            "n_postings": index.n_postings(),
            "n_cell_postings": index.n_cell_postings(),
            "total_tokens": index.total_len(),
            "avgdl": index.avgdl(),
            "build_seconds": build_seconds,
            "warmup_seconds": flags.warmup,
            "iterations": flags.iterations,
        });
        let results = bench::run(
            corpus,
            &queries,
            flags.arm,
            &Command::all(),
            std::time::Duration::from_secs(flags.warmup),
            flags.iterations,
            &index,
        )
        .map_err(|e| e.to_string())?;
        if let Some(out) = flags.out.as_ref() {
            bench::write_results(out, flags.arm, &results, &details).map_err(|e| e.to_string())?;
        }
        for (command, entries) in &results {
            let answered = entries.iter().filter(|e| e.count >= 0).count();
            let durations: Vec<u64> = entries.iter().flat_map(|e| e.durations.clone()).collect();
            let median = median(&durations);
            let p95 = percentile(&durations, 95);
            println!(
                "{command}: {answered}/{} answered, median {median} us, p95 {p95} us (n={})",
                entries.len(),
                durations.len()
            );
        }
        Ok(())
    }

    /// The median of a sample, in microseconds. The reference's own page reports the
    /// median, the mean, the minimum and the maximum of the ten durations of every query.
    fn median(samples: &[u64]) -> u64 {
        if samples.is_empty() {
            return 0;
        }
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        sorted[sorted.len() / 2]
    }

    /// The `p`-th percentile of a sample, by the nearest-rank rule. The number is a
    /// quantile **of this sample**, never a bound on the world's latency.
    fn percentile(samples: &[u64], p: usize) -> u64 {
        if samples.is_empty() {
            return 0;
        }
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        let rank = (p * sorted.len()).div_ceil(100).max(1) - 1;
        sorted[rank.min(sorted.len() - 1)]
    }
}
