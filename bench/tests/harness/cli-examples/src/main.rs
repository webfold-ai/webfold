//! Run every worked example in webfold's bench/docs/cli-examples.md and report which still run.
//!
//!   cargo run --release -p webfold-cli-examples -- --webfold-repo /path/to/webfold --bin /path/to/webfold/target/release/webfold [--json out.json]
//!
//! Each `$ ...` command (with `\` continuations) is run from the crate root through `bash -o pipefail -c`, with `webfold` resolved to --bin,
//! a 60 s timeout, and counts as passing when its whole pipeline exits 0. Examples the doc marks as needing the network are run too and
//! reported under "live" so a network failure is not read as a bug. Exit code and the first line of output are recorded; the output is NOT
//! compared with the doc's captured output (it contains timings), so an example that exits 0 with the wrong output still passes here.
use serde_json::json;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

struct Example {
    line: usize,
    cmd: String,
    live: bool,
}

fn examples(text: &str) -> Vec<Example> {
    let lines: Vec<&str> = text.lines().collect();
    let (mut out, mut i) = (vec![], 0);
    while i < lines.len() {
        if let Some(rest) = lines[i].strip_prefix("$ ") {
            let mut cmd = rest.to_string();
            let start = i + 1;
            while cmd.ends_with('\\') && i + 1 < lines.len() {
                i += 1;
                cmd.pop();
                cmd = format!("{cmd} {}", lines[i].trim());
            }
            let ctx = lines[start.saturating_sub(6)..start].join(" ").to_lowercase();
            let live = ctx.contains("network required") || ctx.contains("live network") || cmd.contains("example.com");
            out.push(Example { line: start, cmd, live });
        }
        i += 1;
    }
    out
}

fn run(cmd: &str, cwd: &str, path: &str) -> (i32, String) {
    let mut c = match Command::new("bash").args(["-o", "pipefail", "-c", cmd]).current_dir(cwd).env("PATH", path).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).spawn() {
        Ok(c) => c,
        Err(e) => return (127, format!("spawn: {e}")),
    };
    let drain = |mut r: Box<dyn Read + Send>| std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = r.read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    });
    let (so, se) = (drain(Box::new(c.stdout.take().unwrap())), drain(Box::new(c.stderr.take().unwrap())));
    let t = Instant::now();
    let rc = loop {
        if let Some(s) = c.try_wait().unwrap() {
            break s.code().unwrap_or(128 + 9);
        }
        if t.elapsed() > Duration::from_secs(60) {
            let _ = Command::new("kill").args(["-9", "--", &format!("-{}", c.id())]).status();
            let _ = c.wait();
            let _ = (so.join(), se.join());
            return (124, "timeout".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let (so, se) = (so.join().unwrap_or_default(), se.join().unwrap_or_default());
    let first = [so.trim(), se.trim()].iter().find(|s| !s.is_empty()).and_then(|s| s.lines().next()).unwrap_or("").chars().take(100).collect();
    (rc, first)
}

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    let flag = |k: &str| argv.iter().position(|a| a == k).and_then(|i| argv.get(i + 1)).cloned();
    let (Some(repo), Some(bin)) = (flag("--webfold-repo"), flag("--bin")) else {
        eprintln!("usage: webfold-cli-examples --webfold-repo DIR --bin WEBFOLD [--json OUT]");
        std::process::exit(2);
    };
    let repo = std::fs::canonicalize(&repo).expect("--webfold-repo").to_string_lossy().into_owned();
    let bin = std::fs::canonicalize(&bin).expect("--bin");
    let text = std::fs::read_to_string(format!("{repo}/docs/cli-examples.md")).expect("bench/docs/cli-examples.md");
    let bindir = std::env::temp_dir().join(format!("cli-examples-{}", std::process::id()));
    std::fs::create_dir_all(&bindir).unwrap();
    std::os::unix::fs::symlink(&bin, bindir.join("webfold")).unwrap();
    let mcp = bin.with_file_name("webfold-mcp");
    if mcp.exists() {
        std::os::unix::fs::symlink(&mcp, bindir.join("webfold-mcp")).unwrap();
    }
    let path = format!("{}:{}", bindir.display(), std::env::var("PATH").unwrap_or_default());
    let mut rows = vec![];
    for e in examples(&text) {
        let (rc, first) = run(&e.cmd, &repo, &path);
        rows.push((e, rc, first));
    }
    println!("| line | kind | exit | command |\n|---:|---|---:|---|");
    for (e, rc, _) in &rows {
        println!("| {} | {} | {} | `{}` |", e.line, if e.live { "live" } else { "offline" }, rc, e.cmd.chars().take(110).collect::<String>());
    }
    let pass = |live: bool| (rows.iter().filter(|r| r.0.live == live && r.1 == 0).count(), rows.iter().filter(|r| r.0.live == live).count());
    let (off, live) = (pass(false), pass(true));
    println!("\noffline: {}/{} pass; live-network: {}/{} pass", off.0, off.1, live.0, live.1);
    if let Some(p) = flag("--json") {
        let v: Vec<_> = rows.iter().map(|(e, rc, f)| json!({"line": e.line, "cmd": e.cmd.chars().take(110).collect::<String>(), "live": e.live, "rc": rc, "first": f})).collect();
        std::fs::write(p, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    }
    let _ = std::fs::remove_dir_all(&bindir);
    std::process::exit(if off.0 == off.1 { 0 } else { 1 });
}
