//! Matched in-process and fresh-process document conversion over public fixtures.
use serde_json::{json, Value};
use std::collections::HashSet;
use std::env;
use std::fs;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

fn convert(tool: &str, extension: &str, bytes: &[u8]) -> Result<String, String> {
    match tool {
        "webfold" => webfold::document::convert_bytes(extension, black_box(bytes)),
        "anydoc" => {
            let format =
                anydoc::Format::from_extension(extension).ok_or("anydoc unsupported extension")?;
            anydoc::to_markdown_bytes(black_box(bytes), format).map_err(|e| e.to_string())
        }
        _ => Err(format!("unknown tool: {tool}")),
    }
}

fn fixtures(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    for format in [
        "docx", "pptx", "xlsx", "xls", "xlsb", "ods", "odt", "epub", "rtf", "csv",
    ] {
        let dir = root.join(format);
        if !dir.exists() {
            continue;
        }
        for item in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let path = item.map_err(|e| e.to_string())?.path();
            if path.extension().and_then(|e| e.to_str()) == Some(format) {
                paths.push(path);
            }
        }
    }
    paths.sort();
    Ok(paths)
}

fn median(values: &[f64]) -> f64 {
    let mut values = values.to_vec();
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn hot(
    tool: &str,
    extension: &str,
    bytes: &[u8],
    warmup: usize,
    samples: usize,
    iterations: usize,
) -> Result<Vec<f64>, String> {
    for _ in 0..warmup {
        black_box(convert(tool, extension, bytes)?);
    }
    let mut values = Vec::new();
    for _ in 0..samples {
        let start = Instant::now();
        for _ in 0..iterations {
            black_box(convert(tool, extension, bytes)?);
        }
        values.push(start.elapsed().as_secs_f64() * 1e6 / iterations as f64);
    }
    Ok(values)
}

fn cold(
    exe: &Path,
    tool: &str,
    path: &Path,
    warmup: usize,
    samples: usize,
) -> Result<Vec<f64>, String> {
    let mut values = Vec::new();
    for index in 0..warmup + samples {
        let start = Instant::now();
        let child = Command::new(exe)
            .arg("one")
            .arg(tool)
            .arg(path)
            .output()
            .map_err(|e| e.to_string())?;
        let elapsed = start.elapsed().as_secs_f64() * 1e3;
        if !child.status.success() {
            return Err(String::from_utf8_lossy(&child.stderr).into_owned());
        }
        if index >= warmup {
            values.push(elapsed);
        }
    }
    Ok(values)
}

fn arg(args: &[String], key: &str, default: &str) -> String {
    args.windows(2)
        .find(|pair| pair[0] == key)
        .map_or(default.to_string(), |pair| pair[1].clone())
}

fn run(args: &[String]) -> Result<(), String> {
    let root = PathBuf::from(arg(args, "--fixtures", ""));
    let output = PathBuf::from(arg(args, "--out", "document-results.json"));
    let warmup: usize = arg(args, "--warmup", "2")
        .parse()
        .map_err(|e: std::num::ParseIntError| e.to_string())?;
    let samples: usize = arg(args, "--samples", "7")
        .parse()
        .map_err(|e: std::num::ParseIntError| e.to_string())?;
    let iterations: usize = arg(args, "--iterations", "20")
        .parse()
        .map_err(|e: std::num::ParseIntError| e.to_string())?;
    if samples == 0 || iterations == 0 {
        return Err("samples and iterations must be positive".into());
    }
    let paths = fixtures(&root)?;
    if paths.is_empty() {
        return Err("no supported fixtures found".into());
    }
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let mut rows = Vec::<Value>::new();
    for (index, path) in paths.iter().enumerate() {
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let order = if index % 2 == 0 {
            ["webfold", "anydoc"]
        } else {
            ["anydoc", "webfold"]
        };
        for tool in order {
            let fixture = path
                .strip_prefix(&root)
                .unwrap_or(path)
                .display()
                .to_string();
            let row = match convert(tool, extension, &bytes) {
                Ok(markdown) => match (
                    hot(tool, extension, &bytes, warmup, samples, iterations),
                    cold(&exe, tool, path, warmup, samples),
                ) {
                    (Ok(hot), Ok(cold)) => {
                        json!({"fixture":fixture,"tool":tool,"input_bytes":bytes.len(),"output_bytes":markdown.len(),"status":"ok","hot_median_us":median(&hot),"cold_median_ms":median(&cold),"hot_us":hot,"cold_ms":cold})
                    }
                    (hot, cold) => {
                        json!({"fixture":fixture,"tool":tool,"status":"error","error":format!("hot={hot:?}; cold={cold:?}")})
                    }
                },
                Err(error) => json!({"fixture":fixture,"tool":tool,"status":"error","error":error}),
            };
            rows.push(row);
        }
    }
    let report = json!({"schema":1,"fixtures":paths.len(),"warmup":warmup,"samples":samples,"hot_iterations":iterations,
        "hot_contract":"same bytes, direct Rust conversion, output consumed by black_box",
        "cold_contract":"same runner binary launched fresh, reads file and converts once; OS page cache warm",
        "quality_contract":"conversion success and output size only; no independent gold quality score",
        "rows":rows});
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(
        &output,
        serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let webfold_ok: HashSet<String> = rows
        .iter()
        .filter(|row| row["tool"] == "webfold" && row["status"] == "ok")
        .filter_map(|row| row["fixture"].as_str().map(str::to_string))
        .collect();
    let anydoc_ok: HashSet<String> = rows
        .iter()
        .filter(|row| row["tool"] == "anydoc" && row["status"] == "ok")
        .filter_map(|row| row["fixture"].as_str().map(str::to_string))
        .collect();
    let matched: HashSet<_> = webfold_ok.intersection(&anydoc_ok).cloned().collect();
    for tool in ["webfold", "anydoc"] {
        let successes = if tool == "webfold" {
            webfold_ok.len()
        } else {
            anydoc_ok.len()
        };
        let selected: Vec<&Value> = rows
            .iter()
            .filter(|row| {
                row["tool"] == tool
                    && row["fixture"]
                        .as_str()
                        .is_some_and(|fixture| matched.contains(fixture))
            })
            .collect();
        let hot: Vec<f64> = selected
            .iter()
            .filter_map(|row| row["hot_median_us"].as_f64())
            .collect();
        let cold: Vec<f64> = selected
            .iter()
            .filter_map(|row| row["cold_median_ms"].as_f64())
            .collect();
        println!(
            "{tool}: {successes}/{} success; {} matched successes; hot {:.1} us, cold {:.2} ms",
            paths.len(),
            selected.len(),
            if hot.is_empty() {
                f64::NAN
            } else {
                median(&hot)
            },
            if cold.is_empty() {
                f64::NAN
            } else {
                median(&cold)
            }
        );
    }
    println!("{}", output.display());
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let result = if args.get(1).is_some_and(|mode| mode == "one") {
        (|| -> Result<(), String> {
            let tool = args.get(2).ok_or("missing tool")?;
            let path = Path::new(args.get(3).ok_or("missing path")?);
            let extension = path
                .extension()
                .and_then(|e| e.to_str())
                .ok_or("missing extension")?;
            let bytes = fs::read(path).map_err(|e| e.to_string())?;
            println!("{}", black_box(convert(tool, extension, &bytes)?).len());
            Ok(())
        })()
    } else {
        run(&args)
    };
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
