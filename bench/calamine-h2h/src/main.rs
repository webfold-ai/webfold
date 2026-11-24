use serde_json::json;
use sha2::{Digest, Sha256};
use std::env;
use std::fs;
use std::hint::black_box;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

const FIXTURES: &[&str] = &[
    "issues.xlsx", "issues.xlsb", "issues.xls", "issues.ods",
    "any_sheets.xlsx", "any_sheets.xlsb", "any_sheets.xls", "any_sheets.ods",
    "capitalized_wbook_stream.xls", "nonstandard-xml-ns-prefix.xlsx",
    "hyperlinks.xlsx", "date_1904.xlsb", "issue_174.xlsx",
    "issue_530.xlsx", "pivots.xlsx", "strict_iso_paths.xlsx",
    "shared_formula_bench.xlsx", "issue127.xlsb",
];

#[derive(Debug, PartialEq, Eq)]
struct Reading {
    sheets: usize,
    cells: usize,
    digest: String,
}

// The same source expands against two distinct Calamine crate instances.
macro_rules! read_with {
    ($library:ident, $kind:ident, $bytes:expr) => {{
        use $library::Reader;
        let mut workbook = $library::$kind::new(Cursor::new($bytes))
            .map_err(|e| format!("open: {e:?}"))?;
        let names = workbook.sheet_names();
        let mut hash = Sha256::new();
        let mut cells = 0usize;
        for name in &names {
            hash.update((name.len() as u64).to_le_bytes());
            hash.update(name.as_bytes());
            let range = workbook.worksheet_range(name)
                .map_err(|e| format!("sheet {name}: {e:?}"))?;
            hash.update(format!("{:?}", range.start()).as_bytes());
            hash.update(format!("{:?}", range.end()).as_bytes());
            for row in range.rows() {
                for value in row {
                    let repr = format!("{value:?}");
                    hash.update((repr.len() as u64).to_le_bytes());
                    hash.update(repr.as_bytes());
                    cells += 1;
                }
            }
        }
        Ok::<Reading, String>(Reading { sheets: names.len(), cells, digest: format!("{:x}", hash.finalize()) })
    }};
}

fn read(tool: &str, extension: &str, bytes: &[u8]) -> Result<Reading, String> {
    match (tool, extension) {
        ("upstream", "xlsx") => read_with!(baseline, Xlsx, bytes),
        ("upstream", "xlsb") => read_with!(baseline, Xlsb, bytes),
        ("upstream", "xls") => read_with!(baseline, Xls, bytes),
        ("upstream", "ods") => read_with!(baseline, Ods, bytes),
        ("apeiron", "xlsx") => read_with!(apeiron_reader, Xlsx, bytes),
        ("apeiron", "xlsb") => read_with!(apeiron_reader, Xlsb, bytes),
        ("apeiron", "xls") => read_with!(apeiron_reader, Xls, bytes),
        ("apeiron", "ods") => read_with!(apeiron_reader, Ods, bytes),
        _ => Err(format!("unsupported tool/extension: {tool}/{extension}")),
    }
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[sorted.len() / 2]
}

fn hot_pair(extension: &str, bytes: &[u8], warmup: usize, count: usize, iterations: usize) -> Result<[Vec<f64>; 2], String> {
    let tools = ["upstream", "apeiron"];
    let mut out = [Vec::new(), Vec::new()];
    for round in 0..warmup + count {
        let order = if round % 2 == 0 { [0, 1] } else { [1, 0] };
        for index in order {
            let start = Instant::now();
            for _ in 0..iterations { black_box(read(tools[index], extension, black_box(bytes))?); }
            if round >= warmup { out[index].push(start.elapsed().as_secs_f64() * 1e6 / iterations as f64); }
        }
    }
    Ok(out)
}

fn cold_pair(exe: &Path, path: &Path, expected: &str, warmup: usize, count: usize) -> Result<[Vec<f64>; 2], String> {
    let tools = ["upstream", "apeiron"];
    let mut out = [Vec::new(), Vec::new()];
    for round in 0..warmup + count {
        let order = if round % 2 == 0 { [0, 1] } else { [1, 0] };
        for index in order {
            let start = Instant::now();
            let process = Command::new(exe).arg("one").arg(tools[index]).arg(path).output().map_err(|e| e.to_string())?;
            let elapsed = start.elapsed().as_secs_f64() * 1e3;
            if !process.status.success() { return Err(format!("cold {}: {}", tools[index], String::from_utf8_lossy(&process.stderr))); }
            if String::from_utf8_lossy(&process.stdout).trim() != expected {
                return Err(format!("cold digest mismatch for {} on {}", tools[index], path.display()));
            }
            if round >= warmup { out[index].push(elapsed); }
        }
    }
    Ok(out)
}

fn option(args: &[String], name: &str, fallback: &str) -> String {
    args.windows(2).find(|pair| pair[0] == name).map_or_else(|| fallback.to_owned(), |pair| pair[1].clone())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().collect();
    if args.get(1).is_some_and(|arg| arg == "one") {
        let tool = args.get(2).ok_or("missing tool")?;
        let path = Path::new(args.get(3).ok_or("missing path")?);
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let ext = path.extension().and_then(|e| e.to_str()).ok_or("missing extension")?;
        let reading = read(tool, ext, &bytes)?;
        println!("{}", reading.digest);
        return Ok(());
    }
    let root = PathBuf::from(option(&args, "--fixtures", "/tmp/webfold-upstreams/calamine/tests"));
    let out = PathBuf::from(option(&args, "--out", "calamine-h2h.json"));
    let warmup: usize = option(&args, "--warmup", "2").parse().map_err(|e| format!("warmup: {e}"))?;
    let count: usize = option(&args, "--samples", "7").parse().map_err(|e| format!("samples: {e}"))?;
    let iterations: usize = option(&args, "--iterations", "20").parse().map_err(|e| format!("iterations: {e}"))?;
    if count == 0 || iterations == 0 { return Err("samples and iterations must be positive".into()); }
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let mut rows = Vec::new();
    let mut excluded = Vec::new();
    for fixture in FIXTURES {
        let path = root.join(fixture);
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let input_sha256 = format!("{:x}", Sha256::digest(&bytes));
        let ext = path.extension().and_then(|e| e.to_str()).ok_or("missing extension")?;
        let upstream = read("upstream", ext, &bytes);
        let apeiron = read("apeiron", ext, &bytes);
        let upstream = match (upstream, apeiron) {
            (Ok(left), Ok(right)) if left == right => left,
            (Err(left), Err(right)) if left == right => {
                eprintln!("excluded {fixture}: both readers: {left}");
                excluded.push(json!({"fixture":fixture,"input_sha256":input_sha256,"reason":left}));
                continue;
            }
            (left, right) => return Err(format!("output mismatch {fixture}: {left:?} vs {right:?}")),
        };
        let hot_pair = hot_pair(ext, &bytes, warmup, count, iterations)?;
        let cold_pair = cold_pair(&exe, &path, &upstream.digest, warmup, count)?;
        for (index, tool) in ["upstream", "apeiron"].into_iter().enumerate() {
            let hot = &hot_pair[index];
            let cold = &cold_pair[index];
            rows.push(json!({"fixture":fixture,"tool":tool,"input_sha256":input_sha256,
                "sheets":upstream.sheets,"cells":upstream.cells,"output_sha256":upstream.digest,
                "hot_us_samples":hot,"hot_us_median":median(&hot),
                "cold_ms_samples":cold,"cold_ms_median":median(&cold)}));
        }
        eprintln!("matched {fixture}: {} sheets, {} cells", upstream.sheets, upstream.cells);
    }
    let report = json!({"corpus":root,"warmup":warmup,"samples":count,"iterations":iterations,
        "cold_definition":"fresh runner process including input read and workbook parse",
        "hot_definition":"in-process workbook parse and all-sheet cell digest; file bytes preloaded",
        "rows":rows,"excluded":excluded});
    fs::write(&out, serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    println!("{}", out.display());
    Ok(())
}

fn main() { if let Err(err) = run() { eprintln!("{err}"); std::process::exit(1); } }
