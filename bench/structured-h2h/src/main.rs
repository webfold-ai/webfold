//! One Rust binary, one corpus: hot in-process conversion and cold child-process conversion.
use html_extractor::{extract, ExtractOptions};
use serde_json::{json, Value};
use std::env;
use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;
use webfold::{render, to_blocks};

fn convert(tool: &str, html: &str, url: &str, options: &ExtractOptions) -> Result<String, String> {
    match tool {
        "webfold" => {
            let blocks = to_blocks(black_box(html), black_box(url));
            Ok(render(black_box(&blocks), None, 1).0)
        }
        "html-extractor" => {
            extract(black_box(html), black_box(options))
                .map(|result| result.markdown)
                .map_err(|error| error.to_string())
        }
        other => Err(format!("unknown tool: {other}")),
    }
}

fn normalized(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

fn quality(markdown: &str, expected: &str, forbidden: &[Value]) -> Value {
    let text = normalized(markdown);
    let lines: Vec<String> = expected.lines().filter(|line| !line.trim().is_empty()).map(normalized).collect();
    let found = lines.iter().filter(|line| text.contains(line.as_str())).count();
    let absent = forbidden.iter().filter_map(Value::as_str)
        .filter(|phrase| !text.contains(&normalized(phrase))).count();
    let total = lines.len() + forbidden.len();
    json!({
        "expected_found": found, "expected_total": lines.len(),
        "forbidden_absent": absent, "forbidden_total": forbidden.len(),
        "score": if total == 0 { None } else { Some((found + absent) as f64 / total as f64) },
    })
}

fn percentile(values: &[f64], numerator: usize, denominator: usize) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[(sorted.len() - 1) * numerator / denominator]
}

fn hot_samples(tool: &str, html: &str, url: &str, options: &ExtractOptions, warmup: usize, samples: usize, iterations: usize) -> Result<Vec<f64>, String> {
    for _ in 0..warmup {
        black_box(convert(tool, html, url, options)?);
    }
    let mut values = Vec::with_capacity(samples);
    for _ in 0..samples {
        let start = Instant::now();
        for _ in 0..iterations {
            black_box(convert(tool, html, url, options)?);
        }
        values.push(start.elapsed().as_secs_f64() * 1e6 / iterations as f64);
    }
    Ok(values)
}

fn cold_samples(exe: &Path, tool: &str, path: &Path, url: &str, warmup: usize, samples: usize) -> Result<Vec<f64>, String> {
    let mut values = Vec::with_capacity(samples);
    for index in 0..warmup + samples {
        let start = Instant::now();
        let child = Command::new(exe).args(["one", tool]).arg(path).arg(url)
            .output().map_err(|error| error.to_string())?;
        let elapsed = start.elapsed().as_secs_f64() * 1e3;
        if !child.status.success() {
            return Err(format!("cold child failed: {}", String::from_utf8_lossy(&child.stderr)));
        }
        if index >= warmup { values.push(elapsed); }
    }
    Ok(values)
}

fn files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    for category in fs::read_dir(root).map_err(|e| e.to_string())? {
        let category = category.map_err(|e| e.to_string())?.path();
        if !category.is_dir() { continue; }
        for entry in fs::read_dir(category).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().is_some_and(|ext| ext == "html") && path.with_extension("meta.json").exists() {
                paths.push(path);
            }
        }
    }
    paths.sort();
    Ok(paths)
}

fn arg(args: &[String], key: &str) -> Option<String> {
    args.windows(2).find(|part| part[0] == key).map(|part| part[1].clone())
}

fn run(args: &[String]) -> Result<(), String> {
    let corpus = PathBuf::from(arg(args, "--corpus").ok_or("--corpus required")?);
    let output = PathBuf::from(arg(args, "--out").ok_or("--out required")?);
    let samples = arg(args, "--samples").as_deref().unwrap_or("7").parse::<usize>().map_err(|e| e.to_string())?;
    let iterations = arg(args, "--iterations").as_deref().unwrap_or("50").parse::<usize>().map_err(|e| e.to_string())?;
    let warmup = arg(args, "--warmup").as_deref().unwrap_or("2").parse::<usize>().map_err(|e| e.to_string())?;
    let limit = arg(args, "--limit").as_deref().unwrap_or("0").parse::<usize>().map_err(|e| e.to_string())?;
    if samples == 0 || iterations == 0 { return Err("samples and iterations must be positive".into()); }
    let mut paths = files(&corpus)?;
    if limit > 0 { paths.truncate(limit); }
    if paths.is_empty() { return Err("no corpus fixtures found".into()); }
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    for (index, path) in paths.iter().enumerate() {
        let html = fs::read_to_string(path).map_err(|e| e.to_string())?;
        let metadata: Value = serde_json::from_str(&fs::read_to_string(path.with_extension("meta.json")).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let expected = fs::read_to_string(path.with_extension("expected.md")).unwrap_or_default();
        let empty = Vec::new();
        let forbidden = metadata.get("must_not_contain").and_then(Value::as_array).unwrap_or(&empty);
        let url = metadata.get("url").and_then(Value::as_str).unwrap_or("https://example.test/");
        let options = ExtractOptions { url: Some(url.into()), include_metadata: false, ..ExtractOptions::default() };
        let order = if index % 2 == 0 { ["webfold", "html-extractor"] } else { ["html-extractor", "webfold"] };
        for tool in order {
            let markdown = convert(tool, &html, url, &options)?;
            let hot = hot_samples(tool, &html, url, &options, warmup, samples, iterations)?;
            let cold = cold_samples(&exe, tool, path, url, warmup, samples)?;
            rows.push(json!({
                "fixture": path.strip_prefix(&corpus).unwrap_or(path).display().to_string(),
                "tool": tool, "input_bytes": html.len(), "output_bytes": markdown.len(),
                "quality": quality(&markdown, &expected, forbidden),
                "hot_us_per_conversion": hot, "hot_median_us": percentile(&hot, 1, 2),
                "cold_ms_per_process": cold, "cold_median_ms": percentile(&cold, 1, 2),
            }));
        }
    }
    let report = json!({
        "schema": 2, "corpus": corpus, "fixtures": paths.len(), "warmup": warmup,
        "samples": samples, "hot_iterations_per_sample": iterations,
        "hot_contract": "input loaded; Rust to_blocks+render vs Rust html_extractor::extract; output consumed by black_box; no Python or process start in timer",
        "cold_contract": "same Rust runner binary freshly launched; input read and one conversion; parent measures spawn-to-exit wall; OS page cache is warm, not dropped",
        "rows": rows,
    });
    if let Some(parent) = output.parent() { fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
    fs::write(&output, serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    for tool in ["webfold", "html-extractor"] {
        let selected: Vec<&Value> = rows.iter().filter(|row| row["tool"] == tool).collect();
        let hot: Vec<f64> = selected.iter().filter_map(|row| row["hot_median_us"].as_f64()).collect();
        let cold: Vec<f64> = selected.iter().filter_map(|row| row["cold_median_ms"].as_f64()).collect();
        let scored: Vec<f64> = selected.iter().filter_map(|row| row["quality"]["score"].as_f64()).collect();
        println!("{tool}: {} fixtures; hot median-of-fixture-medians {:.1} us; cold {:.2} ms; quality mean {:.3} on {} asserted",
            selected.len(), percentile(&hot, 1, 2), percentile(&cold, 1, 2), scored.iter().sum::<f64>() / scored.len() as f64, scored.len());
    }
    println!("{}", output.display());
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let result = if args.get(1).is_some_and(|mode| mode == "one") {
        (|| -> Result<(), String> {
            let tool = args.get(2).ok_or("tool missing")?;
            let path = args.get(3).ok_or("path missing")?;
            let url = args.get(4).ok_or("url missing")?;
            let html = fs::read_to_string(path).map_err(|e| e.to_string())?;
            let options = ExtractOptions { url: Some(url.into()), include_metadata: false, ..ExtractOptions::default() };
            let markdown = convert(tool, &html, url, &options)?;
            println!("{}", black_box(markdown).len());
            Ok(())
        })()
    } else { run(&args) };
    if let Err(error) = result { eprintln!("{error}"); std::process::exit(1); }
}
