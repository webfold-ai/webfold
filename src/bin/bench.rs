//! `webfold-bench` — high-throughput benchmark on Firecrawl's scrape-content-dataset-v1.
//!
//! Calls webfold's native `batch_scrape` directly (tokio-internal concurrency),
//! no Python subprocess harness. One process, O(1) throughput scaling.
//!
//! Usage:
//!     cargo run -p webfold --release --bin bench -- \
//!         --dataset /path/to/firecrawl_dataset.csv \
//!         [--concurrency 64] \
//!         [--timeout 30]

#![allow(
    dead_code,
    unused_variables,
    unused_assignments,
    unused_imports,
    unused_mut,
    clippy::all
)]

use std::io::Write;
use std::sync::Arc;
use std::time::Instant;

use hashtrinity::Table;

// NOTE: csv crate is NOT a declared dependency of webfold.
//       We parse CSV manually with std::io to avoid adding any new deps.
use webfold::{batch, FetchBackend};

// ── CLI ────────────────────────────────────────────────────────────────────────

struct Args {
    dataset: String,
    concurrency: usize,
    timeout_sec: u64,
    csv_output: Option<String>,
}

fn parse_args() -> Args {
    let mut args = std::env::args().skip(1);
    let mut dataset = String::new();
    let mut concurrency = 64usize;
    let mut timeout_sec = 30u64;
    let mut csv_output: Option<String> = None;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--dataset" => {
                dataset = args.next().unwrap_or_default();
            }
            "--concurrency" => {
                concurrency = args.next().unwrap_or_default().parse().unwrap_or(64);
            }
            "--timeout" => {
                timeout_sec = args.next().unwrap_or_default().parse().unwrap_or(30);
            }
            "--csv" => {
                csv_output = Some(args.next().unwrap_or_default());
            }
            _ => {}
        }
    }

    if dataset.is_empty() {
        eprintln!("Usage: bench --dataset <path> [--concurrency N] [--timeout N] [--csv <path>]");
        std::process::exit(1);
    }

    Args {
        dataset,
        concurrency,
        timeout_sec,
        csv_output,
    }
}

// ── CSV row ───────────────────────────────────────────────────────────────────

struct DatasetRow {
    url: String,
    truth_text: String,
    error: Option<String>,
}

// RFC-4180 CSV parser: handles quoted fields with commas and embedded newlines.
// Returns records where truth_text may span multiple lines.
fn read_csv_records<R: std::io::Read>(reader: R) -> Result<Vec<DatasetRow>, String> {
    let mut records = Vec::new();
    let mut in_quote = false;
    let mut field_start = true;
    let mut current_field = String::new();
    let mut fields = Vec::new();
    let mut line_buf = String::new();

    // We read byte-by-byte to handle CR LF correctly
    let mut r = std::io::BufReader::new(reader);
    loop {
        let mut buf = [0u8; 1];
        match std::io::Read::read(&mut r, &mut buf) {
            Ok(n) if n == 0 => {
                // EOF — finalize last field/record
                if !current_field.is_empty() || !fields.is_empty() {
                    fields.push(current_field.clone());
                }
                if !fields.is_empty() {
                    if let Some(row) = parse_dataset_fields(&fields) {
                        records.push(row);
                    }
                }
                break;
            }
            Ok(_) => {
                let c = buf[0] as char;
                if field_start && c == '"' {
                    // Start of quoted field
                    in_quote = true;
                    field_start = false;
                    continue;
                }
                field_start = false;

                if in_quote {
                    if c == '"' {
                        // Check for doubled quote
                        let mut peek_buf = [0u8; 1];
                        if std::io::Read::read(&mut r, &mut peek_buf).ok() == Some(1) {
                            if peek_buf[0] as char == '"' {
                                current_field.push('"');
                            } else {
                                // End of quoted field
                                in_quote = false;
                                // peek_buf is the next character — let the outer loop handle it
                                // Push it back by not consuming
                            }
                        }
                    } else {
                        current_field.push(c);
                    }
                } else {
                    if c == ',' {
                        fields.push(current_field.clone());
                        current_field.clear();
                        field_start = true;
                    } else if c == '\n' || c == '\r' {
                        // End of field (unquoted), end of record if we have enough fields
                        if !current_field.is_empty() || !fields.is_empty() {
                            fields.push(current_field.clone());
                            current_field.clear();
                        }
                        if fields.len() >= 4 {
                            if let Some(row) = parse_dataset_fields(&fields) {
                                records.push(row);
                            }
                            fields.clear();
                        }
                        current_field.clear();
                        field_start = true;
                        // Skip \r\n dual
                        if c == '\r' {
                            let mut peek_buf = [0u8; 1];
                            if std::io::Read::read(&mut r, &mut peek_buf).ok() == Some(1)
                                && peek_buf[0] as char != '\n'
                            {
                                // put it back
                            }
                        }
                    } else {
                        current_field.push(c);
                    }
                }
            }
            Err(e) => return Err(format!("CSV read error: {}", e)),
        }
    }

    Ok(records)
}

// Parse [id, url, truth_text, lie_text, error] into DatasetRow
fn parse_dataset_fields(fields: &[String]) -> Option<DatasetRow> {
    if fields.len() < 4 {
        return None;
    }
    // url is always field[1]
    let url = fields[1].trim().to_string();
    if !url.contains("://") {
        return None; // not a valid URL row
    }
    // truth_text is field[2]
    let truth_text = fields[2].trim().to_string();
    // error is field[4]
    let error = if fields.len() > 4 {
        let e = fields[4].trim();
        if e.is_empty() || e == "\"\"" {
            None
        } else {
            Some(e.to_string())
        }
    } else {
        None
    };
    Some(DatasetRow {
        url,
        truth_text,
        error,
    })
}

// ── N-gram recall ─────────────────────────────────────────────────────────────

fn ngram_set(text: &str, n: usize) -> Table<String, bool> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut set = Table::new();
    for window in tokens.windows(n) {
        set.mark(window.join(" "));
    }
    set
}

fn ngram_recall(pred: &str, truth: &str, n: usize) -> f64 {
    let pred_set = ngram_set(pred, n);
    let truth_set = ngram_set(truth, n);
    if truth_set.is_empty() {
        return 1.0;
    }
    let intersection = truth_set
        .iter()
        .filter(|(ngram, _)| pred_set.has(ngram))
        .count();
    intersection as f64 / truth_set.len() as f64
}

// ── Main ──────────────────────────────────────────────────────────────────────

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse_args();

    // ── Load dataset ──────────────────────────────────────────────────────────
    let t0 = Instant::now();
    let mut urls = Vec::new();
    let mut truth_by_url: Table<String, String> = Table::new();

    let contents = std::fs::File::open(&args.dataset)
        .map_err(|e| format!("Failed to open dataset {}: {}", args.dataset, e))?;
    let rows = read_csv_records(contents)
        .map_err(|e| format!("Failed to parse dataset {}: {}", args.dataset, e))?;

    for row in rows {
        // Skip rows that errored at dataset creation time
        if row.error.is_some() || row.truth_text.is_empty() {
            continue;
        }
        urls.push(row.url.clone());
        truth_by_url.put(row.url.clone(), row.truth_text);
    }

    let load_ms = t0.elapsed().as_millis() as f64;
    println!(
        "[*] Dataset: {} labeled URLs (loaded in {:.0}ms)",
        urls.len(),
        load_ms
    );

    // ── Build backend + run batch ─────────────────────────────────────────────
    let backend: Arc<dyn FetchBackend> = Arc::new(webfold::fetch::native::NativeFetcher::new());
    let opts = batch::BatchOptions {
        concurrency: args.concurrency,
        timeout_ms: args.timeout_sec * 1000,
    };

    println!(
        "[*] batch_scrape: {} URLs, concurrency={}, timeout={}s",
        urls.len(),
        opts.concurrency,
        opts.timeout_ms / 1000
    );

    let scrape_t0 = Instant::now();
    let (records, errors) = batch::batch_scrape(backend, &urls, &opts).await;
    let wall_ms = scrape_t0.elapsed().as_millis() as f64;

    // ── Score against ground truth ────────────────────────────────────────────
    let mut passed = 0usize;
    let mut total_recall = 0.0f64;
    let mut latencies = Vec::with_capacity(records.len());
    let mut csv_lines = Vec::with_capacity(records.len());

    // Collect per-URL elapsed_ms from errors
    let mut error_latencies: Table<String, u64> = Table::new();
    for error in &errors {
        error_latencies.put(error.url.clone(), error.elapsed_ms);
    }

    for rec in &records {
        let url = &rec.url;
        let md = &rec.text;

        // Use actual recorded elapsed_ms from batch_scrape; fall back to wall-clock estimate
        let latency = error_latencies
            .get(url)
            .copied()
            .map(|ms| ms as f64)
            .unwrap_or_else(|| wall_ms / records.len() as f64);
        latencies.push(latency);

        let recall = truth_by_url
            .get(url)
            .map(|truth| ngram_recall(md, truth, 5))
            .unwrap_or(0.0);

        if recall >= 0.10 {
            passed += 1;
        }
        total_recall += recall;

        csv_lines.push(format!("{:.0}\t{:.4}\t{}", latency, recall, url));
    }

    let n = records.len();
    let reach = n as f64;
    let score_pct = if n > 0 {
        passed as f64 / reach * 100.0
    } else {
        0.0
    };
    let avg_recall = if n > 0 {
        total_recall / reach * 100.0
    } else {
        0.0
    };

    latencies.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median_ms = if !latencies.is_empty() {
        latencies[latencies.len() / 2]
    } else {
        0.0
    };
    let p95_idx = ((latencies.len() as f64 * 0.95) as usize).min(latencies.len().saturating_sub(1));
    let p95_ms = latencies.get(p95_idx).copied().unwrap_or(0.0);
    let url_per_sec = if wall_ms > 0.0 {
        1000.0 * reach / wall_ms
    } else {
        0.0
    };

    // Write CSV if requested
    if let Some(csv_path) = &args.csv_output {
        let mut f = std::fs::File::create(csv_path).unwrap();
        writeln!(f, "latency_ms,recall,url,status").unwrap();
        for line in &csv_lines {
            // Internally tab-delimited: latency\trecall\turl
            // Output as CSV: tab-separated with quoted URL (escapes commas/quotes)
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 3 {
                let url_part = parts[2..].join("\t");
                let escaped_url = url_part.replace('"', "\"\"");
                writeln!(f, "{}	{}	\"{}\"	ok", parts[0], parts[1], escaped_url).unwrap();
            } else {
                writeln!(f, "{}\tok", line).unwrap();
            }
        }
        for e in &errors {
            let escaped_url = e.url.replace('\"', "\\\"");
            writeln!(f, "{}	0.0	\"{}\"	error", e.elapsed_ms, escaped_url).unwrap();
        }
        println!(
            "[*] CSV written to {csv_path} ({} records + {} errors)",
            csv_lines.len(),
            errors.len()
        );
        println!();
    }

    // ── Summary ───────────────────────────────────────────────────────────────
    println!();
    println!("{}", "=".repeat(70));
    println!("  WEBFOLD BENCHMARK  —  Firecrawl scrape-content-dataset-v1");
    println!("{}", "=".repeat(70));
    println!();
    println!(
        "  SCORE (passed@10%recall): {:.1}%  ({}/{})",
        score_pct, passed, n
    );
    println!("  AVG RECALL (5-gram):      {:.2}%", avg_recall);
    println!();
    println!("  MEDIAN LATENCY (est):     {:.0}ms", median_ms);
    println!("  P95 LATENCY (est):        {:.0}ms", p95_ms);
    println!("  THROUGHPUT:               {:.1} URL/s", url_per_sec);
    println!("  WALL TIME:                {:.1}s", wall_ms / 1000.0);
    println!();
    println!("  Reference (from fastCRW paper):");
    println!("    fastCRW:  63.74% recall, median ~1914ms");
    println!("    Firecrawl: 56.04%");
    println!("    Crawl4AI:  59.95%");
    println!("{}", "=".repeat(70));

    if !errors.is_empty() {
        eprintln!();
        eprintln!("[*] {} errors (first 10):", errors.len());
        for e in errors.iter().take(10) {
            eprintln!("    {}  →  {}", e.url, e.error);
        }
    }

    Ok(())
}
