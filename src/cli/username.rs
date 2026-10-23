use crate::{arg_present, arg_usize, arg_val};
use std::sync::Arc;

/// `webfold username <name> --db <data.json>`: which sites in a Maigret-format database have a
/// profile page for this username. Output is one JSON object per site on stdout.
pub(crate) fn username_cmd(args: &[String]) {
    use webfold::osint::username::parse_db;
    let self_check_mode = arg_present(args, "--self-check");
    let name = args.get(2).filter(|a| !a.starts_with("--"));
    if name.is_none() && !self_check_mode {
        eprintln!(
            "usage: webfold username <name> --db <data.json>[,<more.json>] [--tags a,b] [--limit n] [--concurrency n] [--timeout secs] [--include-disabled] [--found-only] [--no-control] [--extract] [--recursive [--depth n] [--max-names n]] [--proxy url | --tor] [--quarantine selfcheck.json] [--report out.html|csv|json]\n       webfold username --self-check --db <data.json> [--tags a,b] [--limit n]\n\
             The database is a Maigret-format data.json (MIT, https://github.com/soxoj/maigret); webfold does not bundle it.\n\
             A hit means a profile-like page exists at that URL, not that it belongs to a particular person. Use it only with a lawful basis."
        );
        std::process::exit(2);
    }
    let db_path = arg_val(args, "--db")
        .or_else(|| std::env::var("WEBFOLD_SITE_DB").ok())
        .unwrap_or_else(|| {
            eprintln!("no site database: pass --db <data.json> or set WEBFOLD_SITE_DB");
            std::process::exit(2)
        });
    // Several databases may be given, comma separated; a later entry replaces an earlier one of
    // the same name (so a small verified file can correct the big community one).
    let mut sites: Vec<webfold::osint::username::Site> = Vec::new();
    for path in db_path.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let json = std::fs::read_to_string(path).unwrap_or_else(|e| {
            eprintln!("cannot read {path:?}: {e}");
            std::process::exit(1)
        });
        let more = parse_db(&json).unwrap_or_else(|e| {
            eprintln!("{path}: {e}");
            std::process::exit(1)
        });
        sites.retain(|s| !more.iter().any(|m| m.name == s.name));
        sites.extend(more);
    }
    if let Some(tags) = arg_val(args, "--tags") {
        let want: Vec<&str> = tags
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .collect();
        sites.retain(|s| want.iter().any(|t| s.tags.iter().any(|x| x == t)));
    }
    if let Some(path) = arg_val(args, "--quarantine") {
        let json = std::fs::read_to_string(&path).unwrap_or_else(|e| {
            eprintln!("cannot read {path:?}: {e}");
            std::process::exit(1)
        });
        let bad = webfold::osint::username::parse_quarantine(&json).unwrap_or_else(|e| {
            eprintln!("{path}: {e}");
            std::process::exit(1)
        });
        let before = sites.len();
        sites.retain(|s| !bad.contains(&s.name));
        eprintln!(
            "quarantine: {} of {before} entries excluded as unreliable",
            before - sites.len()
        );
    }
    if let Some(n) = arg_usize(args, "--limit") {
        sites.truncate(n);
    }
    let concurrency = arg_usize(args, "--concurrency").unwrap_or(20);
    let timeout_ms = arg_usize(args, "--timeout").unwrap_or(10) as u64 * 1000;
    let proxy = if arg_present(args, "--tor") {
        Some("socks5h://127.0.0.1:9050".to_string())
    } else {
        arg_val(args, "--proxy")
    };
    if let Some(p) = &proxy {
        if let Err(e) = webfold::osint::username::validate_proxy(p) {
            eprintln!("{e}");
            std::process::exit(2);
        }
        eprintln!("routing probes through {p} (redirects are not followed on this route, so redirecting profiles report unknown)");
    }
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    if self_check_mode {
        let results = rt.block_on(async {
            let gate = Arc::new(tokio::sync::Semaphore::new(concurrency.max(1)));
            let mut tasks = Vec::new();
            for site in sites {
                let (gate, proxy) = (gate.clone(), proxy.clone());
                tasks.push(tokio::spawn(async move {
                    let _p = gate.acquire_owned().await.ok();
                    let r =
                        webfold::osint::username::self_check(&site, timeout_ms, proxy.as_deref())
                            .await;
                    (site.name.clone(), r)
                }));
            }
            let mut out = Vec::new();
            for t in tasks {
                if let Ok(v) = t.await {
                    out.push(v);
                }
            }
            out
        });
        let reliable = results
            .iter()
            .filter(|(_, r)| matches!(r, Ok(c) if c.reliable))
            .count();
        for (site, r) in &results {
            println!(
                "{}",
                serde_json::json!({
                    "site": site,
                    "reliable": r.as_ref().ok().map(|c| c.reliable),
                    "claimed": r.as_ref().ok().map(|c| c.claimed.clone()),
                    "unclaimed": r.as_ref().ok().map(|c| c.unclaimed.clone()),
                    "reason": r.as_ref().err(),
                })
            );
        }
        eprintln!("self-check: {reliable} of {} entries distinguish their claimed and unclaimed usernames today", results.len());
        return;
    }
    let username = name.expect("checked above");
    let opts = webfold::osint::username::RunOptions {
        include_disabled: arg_present(args, "--include-disabled"),
        control: !arg_present(args, "--no-control"),
        concurrency,
        timeout_ms,
        proxy,
        extract: arg_present(args, "--extract"),
    };
    let (per_user, edges) = if arg_present(args, "--recursive") {
        let depth = arg_usize(args, "--depth").unwrap_or(2).min(4);
        let max_names = arg_usize(args, "--max-names").unwrap_or(10).clamp(1, 50);
        rt.block_on(webfold::osint::username::explore(
            sites, username, &opts, depth, max_names,
        ))
    } else {
        (
            vec![(
                username.to_string(),
                rt.block_on(webfold::osint::username::run(sites, username, &opts)),
            )],
            Vec::new(),
        )
    };
    let found_only = arg_present(args, "--found-only");
    let (mut checked, mut found, mut unknown) = (0usize, 0usize, 0usize);
    let mut all = Vec::new();
    for (user, findings) in &per_user {
        for f in findings {
            checked += 1;
            match f.outcome {
                "found" => found += 1,
                "unknown" => unknown += 1,
                _ => {}
            }
            if !found_only || f.outcome == "found" {
                let mut v = serde_json::to_value(f).expect("serialize finding");
                v["username"] = serde_json::json!(user);
                println!("{v}");
            }
        }
        all.extend(findings.iter().cloned());
    }
    for e in &edges {
        println!("{}", serde_json::json!({ "edge": e }));
    }
    if let Some(path) = arg_val(args, "--report") {
        let format = path.rsplit('.').next().unwrap_or("json");
        let body = webfold::osint::username::render_report(format, username, &all, &edges)
            .unwrap_or_else(|e| {
                eprintln!("{e}");
                std::process::exit(2)
            });
        std::fs::write(&path, body).unwrap_or_else(|e| {
            eprintln!("cannot write {path:?}: {e}");
            std::process::exit(1)
        });
        eprintln!("report written to {path}");
    }
    eprintln!(
        "{} usernames, {checked} checks: {found} found, {unknown} unknown, {} not found; {} discovered links",
        per_user.len(),
        checked - found - unknown,
        edges.len()
    );
}
