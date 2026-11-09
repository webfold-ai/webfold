//! `webfold-bench` — batch extraction benchmark on Firecrawl's scrape-content-dataset-v1.
//!
//! Calls webfold's native `batch_scrape` directly (tokio-internal concurrency),
//! no Python subprocess harness. The report includes batch wall time and completion counts.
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

use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Instant;

use apeiron::map::hashtrinity::Table;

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

// Strict std-only CSV reader. Delimiters are parsed as bytes so non-ASCII UTF-8 data is
// preserved; each complete field is decoded once, with invalid UTF-8 rejected.
fn read_csv_records<R: std::io::Read>(reader: R) -> Result<Vec<DatasetRow>, String> {
    let mut bytes = Vec::new();
    const MAX_DATASET_BYTES: u64 = 256 * 1024 * 1024;
    reader
        .take(MAX_DATASET_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("CSV read error: {e}"))?;
    if bytes.len() as u64 > MAX_DATASET_BYTES {
        return Err(format!("CSV exceeds {MAX_DATASET_BYTES} byte limit"));
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        bytes.drain(..3);
    }
    let table = parse_csv_bytes(&bytes)?;
    let mut rows = Vec::new();
    for (idx, fields) in table.into_iter().enumerate() {
        if fields.iter().all(String::is_empty) {
            continue;
        }
        if idx == 0
            && fields.len() >= 3
            && fields[0].trim().eq_ignore_ascii_case("id")
            && fields[1].trim().eq_ignore_ascii_case("url")
        {
            continue;
        }
        rows.push(parse_dataset_fields(&fields).map_err(|e| format!("CSV row {}: {e}", idx + 1))?);
    }
    Ok(rows)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CsvState {
    FieldStart,
    Unquoted,
    Quoted,
    AfterQuote,
}

fn parse_csv_bytes(bytes: &[u8]) -> Result<Vec<Vec<String>>, String> {
    let mut rows = Vec::new();
    let mut fields = Vec::new();
    let mut field = Vec::new();
    let mut state = CsvState::FieldStart;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match state {
            CsvState::FieldStart => match b {
                b'"' => state = CsvState::Quoted,
                b',' => fields.push(String::new()),
                b'\n' => {
                    fields.push(String::new());
                    rows.push(std::mem::take(&mut fields));
                }
                b'\r' => {
                    if bytes.get(i + 1) != Some(&b'\n') {
                        return Err(format!("bare CR at byte {i}"));
                    }
                    fields.push(String::new());
                    rows.push(std::mem::take(&mut fields));
                    i += 1;
                }
                _ => {
                    field.push(b);
                    state = CsvState::Unquoted;
                }
            },
            CsvState::Unquoted => match b {
                b'"' => return Err(format!("quote in unquoted field at byte {i}")),
                b',' => {
                    fields.push(decode_csv_field(
                        std::mem::take(&mut field),
                        rows.len() + 1,
                    )?);
                    state = CsvState::FieldStart;
                }
                b'\n' => {
                    fields.push(decode_csv_field(
                        std::mem::take(&mut field),
                        rows.len() + 1,
                    )?);
                    rows.push(std::mem::take(&mut fields));
                    state = CsvState::FieldStart;
                }
                b'\r' => {
                    if bytes.get(i + 1) != Some(&b'\n') {
                        return Err(format!("bare CR at byte {i}"));
                    }
                    fields.push(decode_csv_field(
                        std::mem::take(&mut field),
                        rows.len() + 1,
                    )?);
                    rows.push(std::mem::take(&mut fields));
                    state = CsvState::FieldStart;
                    i += 1;
                }
                _ => field.push(b),
            },
            CsvState::Quoted => match b {
                b'"' if bytes.get(i + 1) == Some(&b'"') => {
                    field.push(b'"');
                    i += 1;
                }
                b'"' => state = CsvState::AfterQuote,
                b'\r' => {
                    if bytes.get(i + 1) != Some(&b'\n') {
                        return Err(format!("bare CR in quoted field at byte {i}"));
                    }
                    field.extend_from_slice(b"\r\n");
                    i += 1;
                }
                _ => field.push(b),
            },
            CsvState::AfterQuote => match b {
                b',' => {
                    fields.push(decode_csv_field(
                        std::mem::take(&mut field),
                        rows.len() + 1,
                    )?);
                    state = CsvState::FieldStart;
                }
                b'\n' => {
                    fields.push(decode_csv_field(
                        std::mem::take(&mut field),
                        rows.len() + 1,
                    )?);
                    rows.push(std::mem::take(&mut fields));
                    state = CsvState::FieldStart;
                }
                b'\r' => {
                    if bytes.get(i + 1) != Some(&b'\n') {
                        return Err(format!("bare CR after quoted field at byte {i}"));
                    }
                    fields.push(decode_csv_field(
                        std::mem::take(&mut field),
                        rows.len() + 1,
                    )?);
                    rows.push(std::mem::take(&mut fields));
                    state = CsvState::FieldStart;
                    i += 1;
                }
                _ => return Err(format!("unexpected byte after closing quote at byte {i}")),
            },
        }
        i += 1;
    }

    if state == CsvState::Quoted {
        return Err("unterminated quoted field at end of input".to_string());
    }
    if !field.is_empty() || !fields.is_empty() || state == CsvState::AfterQuote {
        fields.push(decode_csv_field(field, rows.len() + 1)?);
        rows.push(fields);
    }
    Ok(rows)
}

fn decode_csv_field(field: Vec<u8>, row: usize) -> Result<String, String> {
    String::from_utf8(field).map_err(|_| format!("row {row} contains a non-UTF-8 field"))
}

// Dataset shape: [id, url, truth_text, lie_text, error]. Four columns are
// accepted for older exports which omit the error field.
fn parse_dataset_fields(fields: &[String]) -> Result<DatasetRow, String> {
    if !(4..=5).contains(&fields.len()) {
        return Err(format!("expected 4 or 5 fields, got {}", fields.len()));
    }
    let url = fields[1].trim().to_string();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("URL field must use http or https".to_string());
    }
    let truth_text = fields[2].trim().to_string();
    let error = fields
        .get(4)
        .map(|e| e.trim())
        .filter(|e| !e.is_empty())
        .map(str::to_string);
    Ok(DatasetRow {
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
        return 0.0;
    }
    let intersection = truth_set
        .iter()
        .filter(|(ngram, _)| pred_set.has(ngram))
        .count();
    intersection as f64 / truth_set.len() as f64
}

const PASS_RECALL_THRESHOLD: f64 = 0.10;

fn passes_recall(recall: f64) -> bool {
    recall.is_finite() && recall >= PASS_RECALL_THRESHOLD
}

fn score_percent(passed: usize, eligible_attempts: usize) -> Option<f64> {
    (eligible_attempts != 0).then(|| passed as f64 / eligible_attempts as f64 * 100.0)
}

fn write_csv_row<W: Write>(writer: &mut W, fields: &[&str]) -> std::io::Result<()> {
    for (index, field) in fields.iter().enumerate() {
        if index > 0 {
            writer.write_all(b",")?;
        }
        if field
            .bytes()
            .any(|b| matches!(b, b',' | b'"' | b'\r' | b'\n'))
        {
            writer.write_all(b"\"")?;
            writer.write_all(field.replace('"', "\"\"").as_bytes())?;
            writer.write_all(b"\"")?;
        } else {
            writer.write_all(field.as_bytes())?;
        }
    }
    writer.write_all(b"\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn csv_keeps_delimiters_and_escaped_quotes_after_quoted_fields() {
        let csv = "id,url,truth,lie,error\r\n1,\"https://example.test/a,b\",\"A \"\"quoted\"\" truth\",lie,\r\n";
        let rows = read_csv_records(Cursor::new(csv.as_bytes())).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].url, "https://example.test/a,b");
        assert_eq!(rows[0].truth_text, "A \"quoted\" truth");
    }

    #[test]
    fn csv_decodes_utf8_without_reinterpreting_bytes_as_characters() {
        let csv = "id,url,truth,lie,error\n1,https://example.test/,café 東京,lie,\n";
        let rows = read_csv_records(Cursor::new(csv.as_bytes())).unwrap();
        assert_eq!(rows[0].truth_text, "café 東京");
    }

    #[test]
    fn csv_rejects_unterminated_quoted_field() {
        let csv = "id,url,truth,lie,error\n1,https://example.test/,\"unfinished,lie,\n";
        assert!(read_csv_records(Cursor::new(csv.as_bytes())).is_err());
    }

    #[test]
    fn short_truth_does_not_receive_vacuous_ngram_recall() {
        assert_eq!(ngram_recall("", "only four short words", 5), 0.0);
        assert!(!passes_recall(ngram_recall("", "only four short words", 5)));
    }

    #[test]
    fn acceptance_threshold_rejects_zero_and_non_finite_recall() {
        assert!(!passes_recall(0.0));
        assert!(!passes_recall(f64::NAN));
        assert!(passes_recall(0.10));
    }

    #[test]
    fn score_denominator_includes_every_eligible_attempt() {
        assert_eq!(score_percent(2, 4), Some(50.0));
        assert_eq!(score_percent(0, 0), None);
    }

    #[test]
    fn csv_rejects_invalid_utf8_fields() {
        let mut csv = b"id,url,truth,lie,error\n1,https://example.test/,".to_vec();
        csv.push(0xFF);
        csv.extend_from_slice(b",lie,\n");
        assert!(read_csv_records(Cursor::new(csv)).is_err());
    }

    #[test]
    fn csv_preserves_embedded_crlf_in_quoted_truth() {
        let csv = "id,url,truth,lie,error\r\n1,https://example.test/,\"first\r\nsecond\",lie,\r\n";
        let rows = read_csv_records(Cursor::new(csv.as_bytes())).unwrap();
        assert_eq!(rows[0].truth_text, "first\r\nsecond");
    }

    #[test]
    fn csv_rejects_characters_after_a_closing_quote() {
        let csv = "id,url,truth,lie,error\n1,https://example.test/,\"truth\"x,lie,\n";
        assert!(read_csv_records(Cursor::new(csv.as_bytes())).is_err());
    }

    #[test]
    fn csv_output_quotes_commas_quotes_and_line_breaks() {
        let mut out = Vec::new();
        write_csv_row(
            &mut out,
            &["https://x.test/a,b", "error", "", "say \"no\"\nnext"],
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\"https://x.test/a,b\",error,,\"say \"\"no\"\"\nnext\"\n"
        );
    }
}

// ── Main ──────────────────────────────────────────────────────────────────────

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse_args();

    // ── Load dataset ──────────────────────────────────────────────────────────
    let t0 = Instant::now();
    let mut urls = Vec::new();
    let mut truth_by_url: Table<String, String> = Table::new();
    let mut source_errors = 0usize;
    let mut empty_truth = 0usize;

    let contents = std::fs::File::open(&args.dataset)
        .map_err(|e| format!("Failed to open dataset {}: {}", args.dataset, e))?;
    let rows = read_csv_records(contents)
        .map_err(|e| format!("Failed to parse dataset {}: {}", args.dataset, e))?;

    for row in rows {
        // Skip rows that errored at dataset creation time
        if row.error.is_some() {
            source_errors += 1;
            continue;
        }
        if row.truth_text.is_empty() {
            empty_truth += 1;
            continue;
        }
        if truth_by_url.get(&row.url).is_some() {
            return Err(format!("dataset contains duplicate eligible URL: {}", row.url).into());
        }
        urls.push(row.url.clone());
        truth_by_url.put(row.url.clone(), row.truth_text);
    }
    if urls.is_empty() {
        return Err("dataset contains no eligible rows with non-empty truth text".into());
    }

    let load_ms = t0.elapsed().as_millis() as f64;
    println!(
        "[*] Dataset: {} eligible attempts ({} source errors skipped, {} empty truths skipped; loaded in {:.0}ms)",
        urls.len(),
        source_errors,
        empty_truth,
        load_ms
    );

    // ── Build backend + run batch ─────────────────────────────────────────────
    let backend: Arc<dyn FetchBackend> = Arc::new(webfold::fetch::native::NativeFetcher::new());
    let opts = batch::BatchOptions {
        concurrency: args.concurrency,
        timeout_ms: args.timeout_sec.saturating_mul(1000),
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
    let mut csv_rows = Vec::with_capacity(records.len() + errors.len());

    for rec in &records {
        let url = &rec.url;
        let md = &rec.text;

        let recall = truth_by_url
            .get(url)
            .map(|truth| ngram_recall(md, truth, 5))
            .unwrap_or(0.0);

        if passes_recall(recall) {
            passed += 1;
        }
        total_recall += recall;
        csv_rows.push((url.as_str(), "success", Some(recall), ""));
    }
    for error in &errors {
        csv_rows.push((error.url.as_str(), "error", None, error.error.as_str()));
    }
    let eligible_attempts = urls.len();
    let successes = records.len();
    let unreported = eligible_attempts.saturating_sub(successes + errors.len());
    let failures = errors.len() + unreported;
    for _ in 0..unreported {
        csv_rows.push(("<unreported>", "error", None, "batch result missing"));
    }
    let score_pct = score_percent(passed, eligible_attempts).unwrap_or(0.0);
    // Failed and unreported attempts contribute zero recall, so the average uses the same
    // eligible-attempt denominator as the pass score.
    let avg_recall = total_recall / eligible_attempts as f64 * 100.0;
    let completion_pct = successes as f64 / eligible_attempts as f64 * 100.0;
    let completion_per_sec = if wall_ms > 0.0 {
        1000.0 * successes as f64 / wall_ms
    } else {
        0.0
    };

    // Write CSV if requested. Every row represents one successful, failed, or unreported attempt.
    if let Some(csv_path) = &args.csv_output {
        let mut f = std::fs::File::create(csv_path)?;
        write_csv_row(&mut f, &["url", "outcome", "recall_5gram", "error"])?;
        for (url, outcome, recall, error) in &csv_rows {
            let recall_text = recall
                .map(|value| format!("{value:.6}"))
                .unwrap_or_default();
            write_csv_row(&mut f, &[*url, *outcome, &recall_text, *error])?;
        }
        println!(
            "[*] CSV written to {csv_path} ({} successes + {} errors)",
            successes, failures
        );
        println!();
    }

    // ── Summary ───────────────────────────────────────────────────────────────
    println!();
    println!("{}", "=".repeat(70));
    println!("  WEBFOLD BENCHMARK  —  Firecrawl scrape-content-dataset-v1");
    println!("{}", "=".repeat(70));
    println!();
    println!("  ELIGIBLE ATTEMPTS:        {}", eligible_attempts);
    println!("  SUCCESSES:                {}", successes);
    println!("  ERRORS:                   {}", failures);
    println!(
        "  SCORE (passed@10%recall): {:.1}%  ({}/{})",
        score_pct, passed, eligible_attempts
    );
    println!(
        "  AVG RECALL (5-gram):      {:.2}% (failures count as zero)",
        avg_recall
    );
    println!(
        "  COMPLETION RATE:          {:.1}% ({}/{})",
        completion_pct, successes, eligible_attempts
    );
    println!("  COMPLETIONS PER SECOND:   {:.2}", completion_per_sec);
    println!("  BATCH WALL TIME:          {:.1}s", wall_ms / 1000.0);
    println!("{}", "=".repeat(70));

    if failures > 0 {
        eprintln!();
        eprintln!("[*] {} errors (first 10):", failures);
        for e in errors.iter().take(10) {
            eprintln!("    {}  →  {}", e.url, e.error);
        }
    }

    Ok(())
}
