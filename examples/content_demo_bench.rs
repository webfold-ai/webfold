//! Matched HTML conversion benchmark. JSONL paths in; measured rows out.
//! Uses the existing extraction primitive; file reads and output serialization are untimed.
use std::{
    hint::black_box,
    io::{self, BufRead},
    time::Instant,
};

fn main() {
    for line in io::stdin().lock().lines() {
        let line = line.expect("input line");
        let row: serde_json::Value = serde_json::from_str(&line).expect("JSON input");
        let html = std::fs::read_to_string(row["path"].as_str().expect("path")).expect("HTML");
        let base = row["url"].as_str().unwrap_or("");
        let repeats = row["repeats"].as_u64().unwrap_or(10).max(1);
        let convert = || {
            let blocks = webfold::to_blocks(black_box(&html), base);
            webfold::render(&blocks, None, 1).0
        };
        black_box(convert());
        let mut times = Vec::new();
        let mut markdown = String::new();
        // LOOP-EXEMPT: repeated measurements of the existing primitive, not a data fold.
        for _ in 0..repeats {
            let start = Instant::now();
            markdown = black_box(convert());
            times.push(start.elapsed().as_nanos() as u64);
        }
        println!(
            "{}",
            serde_json::json!({"id":row["id"],"ns":times,"markdown":markdown})
        );
    }
}
