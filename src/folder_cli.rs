//! The `webfold folder-search` command: one-shot search, the exact (`--regex`) and embedding (`--semantic`) arms, and
//! `serve`, the resident process (see [`crate::folder_ix::serve`]).

use crate::folder::{self, Hit};
use crate::folder_ix::serve::{self, ServeOptions};
use crate::folder_ix::Engine;
use std::path::Path;
use std::time::{Duration, Instant};

const USAGE: &str = "usage: webfold folder-search <dir> <query> [-n N] [--regex] [--semantic] [--no-cache] [--stats]
       webfold folder-search serve <dir> [--socket PATH] [--refresh-ms N]
  --regex       treat <query> as a tregex pattern and print every matching line
  --semantic    also rank by embedding similarity (needs WEBFOLD_EMBED_BASE_URL; see src/embed.rs)
  --no-cache    ignore the saved index and rebuild everything
  --stats       print timings and this process's memory to stderr
  serve         keep the index mapped and answer one JSON request per line ({\"q\": \"...\", \"n\": 10}) on stdin/stdout
                or on --socket PATH (Unix); the folder is re-checked at most every --refresh-ms (default 1000)";

fn value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

fn present(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

/// This process's resident memory and its peak, in KB, from `/proc/self/status` (Linux; `None` elsewhere).
pub fn memory_kb() -> Option<(u64, u64)> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let field = |name: &str| {
        s.lines()
            .find_map(|l| l.strip_prefix(name))
            .and_then(|l| l.split_whitespace().next())
            .and_then(|v| v.parse::<u64>().ok())
    };
    Some((field("VmRSS:")?, field("VmHWM:")?))
}

fn print_hits(hits: &[Hit]) {
    for h in hits {
        println!(
            "{}:{}-{}\t{:.3}\t{}",
            h.path.display(),
            h.first_line,
            h.last_line,
            h.score,
            h.snippet
        );
    }
}

fn serve_cmd(args: &[String]) -> Result<(), String> {
    let Some(dir) = args.get(3) else {
        return Err(USAGE.to_string());
    };
    let refresh = value(args, "--refresh-ms")
        .map(|v| {
            v.parse::<u64>()
                .map_err(|_| "--refresh-ms needs a number".to_string())
        })
        .transpose()?
        .unwrap_or(1000);
    serve::run(
        Path::new(dir),
        &ServeOptions {
            socket: value(args, "--socket").map(Into::into),
            refresh: Duration::from_millis(refresh),
        },
    )
}

fn lexical(root: &Path, query: &str, n: usize, args: &[String]) -> Result<Vec<Hit>, String> {
    let t = Instant::now();
    let cache = !present(args, "--no-cache");
    let engine = Engine::open(root, cache)?;
    let opened = t.elapsed();
    let hits = engine.query(query, n)?;
    let total = t.elapsed();
    if cache {
        let st = engine.stats();
        eprintln!(
            "(index: {} files reused, {} read, {} removed)",
            st.reused, st.read, st.removed
        );
    }
    if present(args, "--stats") {
        let (rss, hwm) = memory_kb().unwrap_or((0, 0));
        eprintln!(
            "stats: open {:.2} ms (walk {:.2}, read {:.2}, serialize {:.2}, save {:.2}), query {:.2} ms, passages {}, index {} KB, VmRSS {} KB, VmHWM {} KB",
            opened.as_secs_f64() * 1e3,
            engine.times().walk,
            engine.times().read,
            engine.times().serialize,
            engine.times().save,
            (total - opened).as_secs_f64() * 1e3,
            engine.passages(),
            engine.bytes() / 1024,
            rss,
            hwm
        );
    }
    Ok(hits)
}

/// Run `webfold folder-search …` (`args` is the whole argument vector, program name first); returns the exit code.
pub fn run(args: &[String]) -> i32 {
    let result = if args.get(2).map(String::as_str) == Some("serve") && args.len() >= 4 {
        serve_cmd(args).map(|()| Vec::new())
    } else {
        let (Some(dir), Some(query)) = (args.get(2), args.get(3)) else {
            eprintln!("{USAGE}");
            return 2;
        };
        let n = value(args, "-n").and_then(|v| v.parse().ok()).unwrap_or(10);
        let root = Path::new(dir);
        if present(args, "--regex") {
            folder::grep_folder(root, query, n)
        } else if present(args, "--semantic") {
            match crate::embed::HttpEmbedder::from_env() {
                None => Err("--semantic needs WEBFOLD_EMBED_BASE_URL (and optionally WEBFOLD_EMBED_MODEL, WEBFOLD_EMBED_API_KEY)".to_string()),
                Some(e) => folder::search_folder_hybrid_cached(root, query, n, &e).map(|(h, st)| {
                    eprintln!(
                        "(index: {} files reused, {} read, {} removed)",
                        st.reused, st.read, st.removed
                    );
                    h
                }),
            }
        } else {
            lexical(root, query, n, args)
        }
    };
    match result {
        Ok(hits) => {
            print_hits(&hits);
            0
        }
        Err(e) => {
            eprintln!("folder-search: {e}");
            1
        }
    }
}
