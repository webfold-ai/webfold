use crate::cli_document::{query_component, read_source_with_timeout};
use crate::{arg_present, arg_usize, arg_val};

/// Build the SERP URL for an HTML engine. `q` is already percent-encoded.
pub(crate) fn search_url(engine: &str, q: &str) -> String {
    // A registered engine builds its own URL, so a vertical is just another
    // entry rather than another branch here.
    if let Some(spec) = webfold::search::engine::registry::default_registry().get(engine) {
        return spec.url.prefix.to_string() + q + spec.url.suffix;
    }
    match engine {
        "bing" => format!("https://www.bing.com/search?q={q}"),
        "ecosia" => format!("https://www.ecosia.org/search?q={q}"),
        // default + duckduckgo
        _ => format!("https://html.duckduckgo.com/html/?q={q}"),
    }
}

/// The engine's own request timeout, from the registry.
fn engine_timeout_ms(engine: &str) -> u16 {
    webfold::search::engine::registry::default_registry()
        .get(engine)
        .map(|e| e.capabilities.timeout_ms)
        .unwrap_or(15_000)
}

/// One engine's attempt at a query: the parsed response (if any) and the body size.
pub(crate) struct Attempt {
    pub(crate) engine: String,
    pub(crate) resp: Option<webfold::serp::SerpResponse>,
    pub(crate) bytes: Option<usize>,
    /// Requests made for this engine (a soft-blocked answer is retried).
    pub(crate) tries: usize,
}

pub(crate) const HTML_ENGINES: &[&str] = &["duckduckgo", "ddg", "bing", "ecosia"];

/// Engine profiles: which engines suit which kind of question.
pub(crate) fn profile_engines(profile: &str) -> Option<&'static str> {
    match profile {
        "web" => Some("duckduckgo,bing,ecosia,wikipedia"),
        "tech" => Some("duckduckgo,bing,hn,wikipedia"),
        "academic" => Some("arxiv,openalex,crossref,wikipedia"),
        "all" => Some("duckduckgo,bing,ecosia,wikipedia,hn,arxiv,openalex,crossref"),
        _ => None,
    }
}

/// `--engines a,b,c` or `--profile web|tech|academic|all` (default web); unknown names are an
/// error, never silently another engine.
pub(crate) fn engines_from_args(args: &[String]) -> Vec<String> {
    let profile = arg_val(args, "--profile").unwrap_or_else(|| "web".into());
    let list = arg_val(args, "--engines").unwrap_or_else(|| {
        profile_engines(&profile)
            .unwrap_or_else(|| {
                eprintln!("unknown --profile {profile:?}; expected web, tech, academic or all");
                std::process::exit(2)
            })
            .to_string()
    });
    let engines: Vec<String> = list
        .split(',')
        .map(|e| e.trim().to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    for e in &engines {
        // A registered engine is always a valid name; the rest have to be an
        // HTML engine the SERP layer knows or an API engine it can parse.
        let registered = webfold::search::engine::registry::default_registry().get(e).is_some();
        if !registered && !HTML_ENGINES.contains(&e.as_str()) && !webfold::search::api::is_api(e) {
            eprintln!(
                "unsupported engine {e:?}; expected a registered engine, one of: {}, or one of: {}",
                HTML_ENGINES.join(", "),
                webfold::search::api::API_ENGINES.join(", ")
            );
            std::process::exit(2);
        }
    }
    engines
}


/// The planner a `--planner` flag names.
pub(crate) fn planner_from_args(args: &[String]) -> Option<webfold::search::plan::PlannerId> {
    use webfold::search::plan::PlannerId;
    match arg_val(args, "--planner").as_deref() {
        Some("none") | Some("verbatim") => Some(PlannerId::Verbatim),
        Some("stopword") => Some(PlannerId::Stopword),
        Some("rake") => Some(PlannerId::Rake),
        Some("linguistic") => Some(PlannerId::Linguistic),
        Some("llm") => Some(PlannerId::Llm),
        _ => None,
    }
}

/// The tab a `--tab` flag names.
pub(crate) fn tab_from_args(args: &[String]) -> Option<webfold::search::engine::EngineTab> {
    use webfold::search::engine::EngineTab;
    match arg_val(args, "--tab").as_deref() {
        Some("general") => Some(EngineTab::General),
        Some("news") => Some(EngineTab::News),
        Some("code") => Some(EngineTab::Code),
        Some("images") => Some(EngineTab::Images),
        Some("videos") => Some(EngineTab::Videos),
        Some("maps") => Some(EngineTab::Maps),
        Some("music") => Some(EngineTab::Music),
        Some("science") => Some(EngineTab::Science),
        Some("files") => Some(EngineTab::Files),
        Some("social") => Some(EngineTab::Social),
        _ => None,
    }
}

/// Whether the run should go through the planner rather than the legacy path.
pub(crate) fn wants_plan(args: &[String]) -> bool {
    arg_present(args, "--plan-only")
        || arg_present(args, "--trace")
        || planner_from_args(args).is_some()
        || arg_present(args, "--budget")
        || arg_present(args, "--rerank")
        || arg_present(args, "--no-rerank")
        || arg_present(args, "--answer")
}

/// The budget a `--budget` flag names, capped at the hard maximum.
pub(crate) fn budget_from_args(args: &[String]) -> u8 {
    let budget = arg_usize(args, "--budget").unwrap_or(4) as u8;
    budget.min(webfold::search::plan::HARD_MAX_SEARCHES as u8)
}

/// The plan of `question`, as JSON, with no network call.
pub(crate) fn plan_json(
    question: &str,
    planner: webfold::search::plan::PlannerId,
    budget: u8,
    lang: Option<webfold::search::plan::Lang>,
) -> Result<serde_json::Value, String> {
    use webfold::search::plan::deterministic::DeterministicPlanner;
    use webfold::search::plan::llm_planner::LlmPlanner;
    use webfold::search::plan::{Planner, PlanRequest};

    let mut request = PlanRequest::new(question);
    request.budget = budget;
    request.lang_hint = lang;
    let planner: Box<dyn Planner> = match planner {
        webfold::search::plan::PlannerId::Stopword => Box::new(DeterministicPlanner::stopword()),
        webfold::search::plan::PlannerId::Rake => Box::new(DeterministicPlanner::rake()),
        webfold::search::plan::PlannerId::Linguistic => Box::new(DeterministicPlanner::linguistic()),
        webfold::search::plan::PlannerId::Llm => Box::new(LlmPlanner::default()),
        webfold::search::plan::PlannerId::Verbatim => Box::new(DeterministicPlanner::stopword()),
    };
    let plan = planner.plan(&request).map_err(|e| format!("{e}"))?;
    serde_json::to_value(&plan).map_err(|e| format!("{e}"))
}

/// The language a `--lang` flag names.
pub(crate) fn lang_from_args(args: &[String]) -> Option<webfold::search::plan::Lang> {
    use webfold::search::plan::Lang;
    match arg_val(args, "--lang").as_deref() {
        Some("en") => Some(Lang::En),
        Some("es") => Some(Lang::Es),
        Some("fr") => Some(Lang::Fr),
        Some("de") => Some(Lang::De),
        Some("pt") => Some(Lang::Pt),
        Some("it") => Some(Lang::It),
        Some("tr") => Some(Lang::Tr),
        Some("id") => Some(Lang::Id),
        Some("ru") => Some(Lang::Ru),
        Some("ja") => Some(Lang::Ja),
        Some("zh") => Some(Lang::Zh),
        Some("ko") => Some(Lang::Ko),
        Some("ar") => Some(Lang::Ar),
        Some("hi") => Some(Lang::Hi),
        Some("el") => Some(Lang::El),
        Some("he") => Some(Lang::He),
        Some("th") => Some(Lang::Th),
        _ => None,
    }
}

pub(crate) fn serp_attempt(engine: &str, q: &str, count: usize) -> Attempt {
    if let Some(url) = webfold::search::api::api_url(engine, q, count) {
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(_) => {
                return Attempt {
                    engine: engine.into(),
                    resp: None,
                    bytes: None,
                    tries: 1,
                }
            }
        };
        let fetched = rt.block_on(async {
            use webfold::fetch::FetchBackend;
            // API engines (Wikimedia, arXiv, Crossref, OpenAlex) ask for a descriptive agent with a contact address.
            let contact = std::env::var("WEBFOLD_CONTACT")
                .ok()
                .filter(|c| !c.trim().is_empty());
            let agent = match &contact {
                Some(c) => format!(
                    "webfold/{} (+https://github.com/webfold-ai/webfold; mailto:{})",
                    env!("CARGO_PKG_VERSION"),
                    c.trim()
                ),
                None => format!(
                    "webfold/{} (+https://github.com/webfold-ai/webfold)",
                    env!("CARGO_PKG_VERSION")
                ),
            };
            let opts = webfold::fetch::FetchOptions {
                follow_redirects: true,
                max_redirects: 3,
                timeout_ms: 15_000,
                user_agent: Some(agent),
                ..Default::default()
            };
            webfold::fetch::native::NativeFetcher::new()
                .fetch(&url, &opts)
                .await
        });
        return match fetched {
            Ok(r) => {
                let body = String::from_utf8_lossy(&r.body).into_owned();
                Attempt {
                    engine: engine.into(),
                    resp: Some(webfold::search::api::normalize_api(engine, r.status, &body)),
                    bytes: Some(body.len()),
                    tries: 1,
                }
            }
            Err(e) => {
                if std::env::var_os("WEBFOLD_DEBUG").is_some() {
                    eprintln!("[serp] {engine}: {e}");
                }
                Attempt {
                    engine: engine.into(),
                    resp: None,
                    bytes: None,
                    tries: 1,
                }
            }
        };
    }
    let url = search_url(engine, q);
    let timeout = engine_timeout_ms(engine).to_string();
    match read_source_with_timeout(&url, &timeout) {
        Ok((html, _)) => Attempt {
            engine: engine.into(),
            bytes: Some(html.len()),
            resp: webfold::serp::normalize(engine, &html, &url).ok(),
            tries: 1,
        },
        Err(_) => Attempt {
            engine: engine.into(),
            resp: None,
            bytes: None,
            tries: 1,
        },
    }
}

/// A transport failure is worth one more request. A **soft block is not**.
///
/// The verdict screen marks an engine whose answer does not overlap the query
/// as soft-blocked. That engine answered with something unrelated, and asking
/// again has been measured to cost three requests and three seconds per
/// engine, which is what put the meta search's p95 at 20 s. An engine that
/// cannot answer this question does not answer it better the second time, so
/// the retry now covers only the case where the engine never answered at all.
pub(crate) fn attempt_with_retry(query: &str, engine: &str, q: &str, count: usize) -> Attempt {
    let mut a = serp_attempt(engine, q, count);
    while a.tries < 2 && a.resp.is_none() {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let mut next = serp_attempt(engine, q, count);
        next.tries = a.tries + 1;
        a = next;
    }
    let _ = query;
    a
}

/// Query every engine concurrently; only engines whose verdict is healthy vote.
pub(crate) fn run_consensus(
    query: &str,
    engines: &[String],
    count: usize,
) -> (Vec<Attempt>, Vec<webfold::search::consensus::ConsensusHit>) {
    let q = query_component(query);
    let attempts: Vec<Attempt> = std::thread::scope(|scope| {
        let handles: Vec<_> = engines
            .iter()
            .map(|e| scope.spawn(|| attempt_with_retry(query, e, &q, count)))
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    let voters: Vec<webfold::serp::SerpResponse> = attempts
        .iter()
        .filter(|a| attempt_verdict(query, a) == webfold::search::consensus::Verdict::Healthy)
        .filter_map(|a| a.resp.clone())
        .collect();
    let mut hits = webfold::search::consensus::consensus(&voters);
    hits.truncate(count);
    (attempts, hits)
}

/// API engines answer in JSON and do not soft-block, so only HTML engines get the relevance screen.
pub(crate) fn attempt_verdict(query: &str, a: &Attempt) -> webfold::search::consensus::Verdict {
    let q = (!webfold::search::api::is_api(&a.engine)).then_some(query);
    webfold::search::consensus::verdict(a.resp.as_ref(), a.bytes, q)
}

pub(crate) fn engine_report(query: &str, attempts: &[Attempt]) -> Vec<serde_json::Value> {
    attempts
        .iter()
        .map(|a| {
            serde_json::json!({
                "engine": a.engine,
                "family": webfold::search::consensus::family(&a.engine),
                "classification": a.resp.as_ref().map(|r| r.classification.clone()),
                "rows": a.resp.as_ref().map_or(0, |r| r.results.len()),
                "tries": a.tries,
                "verdict": attempt_verdict(query, a),
            })
        })
        .collect()
}

/// `webfold search-eval --queries <labelled.json>`: nDCG@10, MRR, recall@20 and hit@10 for the
/// consensus ranking and for each engine on its own, over a labelled query set. An engine that is
/// blocked for a query scores zero for it; `answered` says how often each engine returned rows.
pub(crate) fn search_eval_cmd(args: &[String]) {
    use webfold::search::eval::{mean, score_query, LabelledQuery, Metrics};
    let path = arg_val(args, "--queries").unwrap_or_else(|| {
        eprintln!("usage: webfold search-eval --queries <labelled.json> [--profile p | --engines a,b] [--limit n] [--delay-ms ms] [--kind k]");
        std::process::exit(2)
    });
    let mut queries: Vec<LabelledQuery> =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|e| {
            eprintln!("cannot read {path:?}: {e}");
            std::process::exit(1)
        }))
        .unwrap_or_else(|e| {
            eprintln!("{path}: {e}");
            std::process::exit(1)
        });
    if let Some(k) = arg_val(args, "--kind") {
        queries.retain(|q| q.kind == k);
    }
    if let Some(n) = arg_usize(args, "--limit") {
        queries.truncate(n);
    }
    let engines = engines_from_args(args);
    let delay =
        std::time::Duration::from_millis(arg_usize(args, "--delay-ms").unwrap_or(1500) as u64);
    let mut per: std::collections::BTreeMap<String, Vec<Metrics>> =
        std::collections::BTreeMap::new();
    let mut answered: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    let mut by_kind: std::collections::BTreeMap<String, Vec<Metrics>> =
        std::collections::BTreeMap::new();
    for (i, q) in queries.iter().enumerate() {
        if i > 0 {
            std::thread::sleep(delay);
        }
        let (attempts, hits) = run_consensus(&q.query, &engines, 20);
        let consensus: Vec<String> = hits.iter().map(|h| h.url.clone()).collect();
        let m = score_query(&consensus, &q.relevant);
        per.entry("consensus".into()).or_default().push(m);
        by_kind.entry(q.kind.clone()).or_default().push(m);
        for a in &attempts {
            let rows: Vec<String> = a
                .resp
                .as_ref()
                .filter(|_| {
                    attempt_verdict(&q.query, a) == webfold::search::consensus::Verdict::Healthy
                })
                .map(|r| {
                    r.results
                        .iter()
                        .filter(|x| !x.ad)
                        .map(|x| x.url.clone())
                        .collect()
                })
                .unwrap_or_default();
            if !rows.is_empty() {
                *answered.entry(a.engine.clone()).or_default() += 1;
            }
            per.entry(a.engine.clone())
                .or_default()
                .push(score_query(&rows, &q.relevant));
        }
        eprintln!(
            "[{}/{}] {} -> consensus nDCG@10 {:.2}",
            i + 1,
            queries.len(),
            q.query,
            m.ndcg10
        );
    }
    let fmt = |m: Metrics| serde_json::json!({ "ndcg10": (m.ndcg10 * 1000.0).round() / 1000.0, "mrr": (m.mrr * 1000.0).round() / 1000.0, "recall20": (m.recall20 * 1000.0).round() / 1000.0, "hit10": (m.hit10 * 1000.0).round() / 1000.0 });
    let systems: serde_json::Map<String, serde_json::Value> = per
        .iter()
        .map(|(name, ms)| {
            let mut v = fmt(mean(ms));
            v["answered"] = serde_json::json!(if name == "consensus" {
                queries.len()
            } else {
                *answered.get(name).unwrap_or(&0)
            });
            (name.clone(), v)
        })
        .collect();
    let kinds: serde_json::Map<String, serde_json::Value> = by_kind
        .iter()
        .map(|(k, ms)| (k.clone(), fmt(mean(ms))))
        .collect();
    println!(
        "{}",
        serde_json::json!({ "queries": queries.len(), "engines": engines, "systems": systems, "consensus_by_kind": kinds })
    );
}
