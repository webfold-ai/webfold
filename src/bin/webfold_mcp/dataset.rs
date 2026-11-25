//! dataset_search / dataset_show / dataset_crawl — find datasets through webfold.
//!
//! * `dataset_crawl` captures publisher pages into the WARC archive (the same `webfold_capture`
//!   path: robots.txt honoured, a per-host delay, small page and depth caps) and harvests their
//!   schema.org/Dataset markup into `datasets.v1.jsonl` beside the WARCs.
//! * `dataset_search` queries that harvested archive and, when the corpusforge CLI is on `PATH`,
//!   the live providers behind it. Provider code is not duplicated here.
//! * `dataset_show` returns one archived record and can re-derive it from its WARC record.
//!
//! Google Dataset Search has no API and is never fetched or automated; it indexes the same
//! markup this harvester reads. See `docs/DATASETS.md`.
//!
//! Split from `webfold_mcp.rs` for the same reason as `capture.rs`: that file is over the
//! length ceiling.

use std::collections::{HashSet, VecDeque};
use std::path::{Component, Path, PathBuf};

use webfold::dataset::search::{self, CORPUSFORGE_ENV};
use webfold::dataset::{extract_datasets, DatasetStore, PageCapture};

use super::capture::{archive_dir, capture_to_warc, fetch_live, CaptureOptions};
use super::{json, opt_str, opt_u64, pack_value, required, FetchOptions, Value};

pub(crate) const DEFAULT_MAX_PAGES: usize = 5;
pub(crate) const HARD_MAX_PAGES: usize = 50;
pub(crate) const HARD_MAX_DEPTH: usize = 2;
pub(crate) const DEFAULT_DELAY_MS: u64 = 2000;
/// A caller may slow the crawl down but not speed it past one request a second per host.
pub(crate) const MIN_DELAY_MS: u64 = 1000;
const DEFAULT_COLLECTION: &str = "datasets";
/// Bodies larger than this are archived but not scanned for markup.
const MAX_HARVEST_BYTES: usize = 8 * 1024 * 1024;

fn string_list(args: &Value, name: &str) -> Vec<String> {
    args.get(name)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::trim))
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .fold(String::with_capacity(64), |mut acc, b| {
            let _ = write!(acc, "{b:02x}");
            acc
        })
}

// ─────────────────────────────────────────────────────────────────────────────
// dataset_search / dataset_show
// ─────────────────────────────────────────────────────────────────────────────

pub(crate) fn search_tool(args: &Value) -> Result<String, String> {
    let program = std::env::var(CORPUSFORGE_ENV)
        .ok()
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| "corpusforge".to_string());
    search_in(&archive_dir(), args, &program)
}

fn search_in(root: &Path, args: &Value, corpusforge: &str) -> Result<String, String> {
    let query = required(args, "query")?;
    let limit = opt_u64(args, "limit").map_or(search::DEFAULT_LIMIT, |n| n as usize);
    let run = |q: &str, source: Option<&str>, limit: usize| {
        search::corpusforge_cli(corpusforge, q, source, limit)
    };
    let out = search::federated(
        &DatasetStore::in_dir(root),
        query,
        &string_list(args, "sources"),
        limit,
        &run,
    )?;
    Ok(pack_value("dataset_search", &out.to_json(query)))
}

pub(crate) fn show_tool(args: &Value) -> Result<String, String> {
    show_in(&archive_dir(), args)
}

fn show_in(root: &Path, args: &Value) -> Result<String, String> {
    let id = required(args, "id")?;
    let record = DatasetStore::in_dir(root).show(id).ok_or_else(|| {
        format!("no archived dataset with id or url {id:?}; dataset_show reads webfold's archive (use dataset_search for provider results)")
    })?;
    let mut out = json!({ "kind": "dataset_show", "record": record });
    if args.get("verify").and_then(Value::as_bool).unwrap_or(false) {
        out["verification"] = verify(root, &out["record"]);
    }
    Ok(pack_value("dataset_show", &out))
}

/// Re-derive `record` from the WARC record its `discovered_via` names: read the record at its
/// offset, check the WARC digest and the stored response digest, run the extractor again and
/// look for the same record id.
fn verify(root: &Path, record: &Value) -> Value {
    let mut checks: Vec<Value> = Vec::new();
    let mut ok = true;
    let mut check = |name: &str, pass: bool, detail: String| {
        ok &= pass;
        checks.push(json!({ "check": name, "pass": pass, "detail": detail }));
    };
    let Some(via) = record["discovered_via"]
        .as_str()
        .and_then(PageCapture::parse_discovered_via)
    else {
        check(
            "discovered_via",
            false,
            "record has no webfold discovered_via".into(),
        );
        return json!({ "ok": false, "checks": checks });
    };
    let (Some(rel), Some(offset), Some(length)) =
        (via.warc_file.as_deref(), via.offset, via.length)
    else {
        check(
            "archived",
            false,
            "the page was not written to a WARC; nothing to re-derive from".into(),
        );
        return json!({ "ok": false, "checks": checks });
    };
    let Some(path) = safe_join(root, rel) else {
        check(
            "warc path",
            false,
            format!("{rel:?} is not a path inside the archive"),
        );
        return json!({ "ok": false, "checks": checks });
    };
    let rec = match webfold::warc::read_record_at(&path, offset, length) {
        Ok(r) => r,
        Err(e) => {
            check("read record", false, format!("{}: {e}", path.display()));
            return json!({ "ok": false, "checks": checks });
        }
    };
    check("read record", true, format!("{rel} @ {offset}+{length}"));
    check(
        "record id",
        webfold::warc::random::record_id_of(&rec) == via.record_id.as_deref(),
        format!("expected {:?}", via.record_id),
    );
    check(
        "payload digest",
        webfold::warc::verify_payload_digest(&rec.headers, &rec.body).is_ok(),
        "WARC-Payload-Digest recomputed".into(),
    );
    let body_sha = sha256_hex(&rec.body);
    check(
        "response_sha256",
        record["provenance"]["response_sha256"].as_str() == Some(body_sha.as_str()),
        format!("body sha256 {body_sha}"),
    );
    let again = extract_datasets(&String::from_utf8_lossy(&rec.body), &via);
    let id = record["id"].as_str().unwrap_or_default();
    check(
        "re-extraction",
        again.records.iter().any(|r| r.id == id),
        format!("{} dataset(s) re-extracted", again.records.len()),
    );
    json!({ "ok": ok, "checks": checks })
}

/// `root/rel` when `rel` is a plain relative path of normal components.
fn safe_join(root: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    (!rel.is_empty()
        && !rel.contains('\0')
        && p.components().all(|c| matches!(c, Component::Normal(_))))
    .then(|| root.join(p))
}

// ─────────────────────────────────────────────────────────────────────────────
// dataset_crawl
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub(crate) struct CrawlLimits {
    pub max_pages: usize,
    pub depth: usize,
    pub delay_ms: u64,
}

impl CrawlLimits {
    fn from_args(args: &Value) -> Self {
        Self {
            max_pages: opt_u64(args, "max_pages")
                .map_or(DEFAULT_MAX_PAGES, |n| n as usize)
                .clamp(1, HARD_MAX_PAGES),
            depth: opt_u64(args, "depth")
                .map_or(0, |n| n as usize)
                .min(HARD_MAX_DEPTH),
            delay_ms: opt_u64(args, "per_host_delay_ms")
                .unwrap_or(DEFAULT_DELAY_MS)
                .max(MIN_DELAY_MS),
        }
    }
}

/// The network-facing steps of a crawl, injectable so the loop is testable with no network.
pub(crate) struct CrawlDeps<'a> {
    /// robots.txt verdict for a URL (`Err` is a failure to decide, treated as a refusal).
    pub allowed: &'a dyn Fn(&str) -> Result<bool, String>,
    /// Destination check (scheme, and the addresses the host resolves to must be public).
    pub guard: &'a dyn Fn(&str) -> Result<(), String>,
    /// Block until the per-host delay for this URL has elapsed.
    pub pause: &'a dyn Fn(&str, u64),
    pub fetch: &'a dyn Fn(&str, &FetchOptions) -> Result<webfold::fetch::FetchResponse, String>,
}

pub(crate) fn crawl_tool(args: &Value) -> Result<String, String> {
    let limits = CrawlLimits::from_args(args);
    let mut seeds = string_list(args, "urls");
    if let Some(sitemap) = opt_str(args, "sitemap").filter(|s| !s.trim().is_empty()) {
        check_http(sitemap)?;
        let entries = webfold::sitemap::fetch_sitemap(sitemap)
            .map_err(|e| format!("sitemap {sitemap}: {e}"))?;
        seeds.extend(entries.into_iter().map(|e| e.loc).take(limits.max_pages));
    }
    if seeds.is_empty() {
        return Err("dataset_crawl needs `urls` or `sitemap`".into());
    }
    let timeout = opt_u64(args, "timeout_seconds").unwrap_or(60);
    let allowed = |u: &str| super::robots_allows(u, None);
    let guard = |u: &str| webfold::fetch::hop_guard::check_url(u).map(|_| ());
    let pause = |u: &str, ms: u64| super::rate_limit(u, ms);
    let fetch = |u: &str, o: &FetchOptions| fetch_live(timeout)(u, o);
    let collection = opt_str(args, "collection").unwrap_or(DEFAULT_COLLECTION);
    let out = crawl_in(
        &archive_dir(),
        &seeds,
        collection,
        &limits,
        &CrawlDeps {
            allowed: &allowed,
            guard: &guard,
            pause: &pause,
            fetch: &fetch,
        },
    );
    Ok(pack_value("dataset_crawl", &out))
}

fn check_http(url: &str) -> Result<(), String> {
    if url.starts_with("http://") || url.starts_with("https://") {
        Ok(())
    } else {
        Err(format!("dataset_crawl needs http(s) URLs; got {url:?}"))
    }
}

/// Fetch order: seeds first (depth 0), then same-host links breadth-first up to `limits.depth`,
/// never more than `limits.max_pages` fetches.
pub(crate) fn crawl_in(
    root: &Path,
    seeds: &[String],
    collection: &str,
    limits: &CrawlLimits,
    deps: &CrawlDeps<'_>,
) -> Value {
    let store = DatasetStore::in_dir(root);
    let mut queue: VecDeque<(String, usize)> = seeds.iter().map(|s| (s.clone(), 0)).collect();
    let mut visited: HashSet<String> = HashSet::new();
    let (mut fetched, mut found, mut added) = (0usize, 0usize, 0usize);
    let mut pages: Vec<Value> = Vec::new();
    while let Some((url, depth)) = queue.pop_front() {
        let url = url.split('#').next().unwrap_or_default().to_string();
        if !visited.insert(url.clone()) {
            continue;
        }
        let skip = |why: String| json!({ "url": url, "fetched": false, "skipped": why });
        if let Err(e) = check_http(&url) {
            pages.push(skip(e));
            continue;
        }
        if fetched >= limits.max_pages {
            pages.push(skip(format!("page cap of {} reached", limits.max_pages)));
            continue;
        }
        if let Err(reason) = (deps.guard)(&url) {
            pages.push(skip(format!("refused: {reason}")));
            continue;
        }
        match (deps.allowed)(&url) {
            Ok(true) => {}
            Ok(false) => {
                pages.push(skip("disallowed by robots.txt".into()));
                continue;
            }
            Err(e) => {
                pages.push(skip(format!("robots.txt check failed: {e}")));
                continue;
            }
        }
        (deps.pause)(&url, limits.delay_ms);
        fetched += 1;
        let page = harvest_page(root, &store, &url, collection, deps.fetch);
        match page {
            Ok(h) => {
                found += h.datasets;
                added += h.added;
                if depth < limits.depth {
                    let base = url::Url::parse(&url).ok();
                    for link in webfold::dataset::markup::links(&h.html) {
                        let Some(next) = base.as_ref().and_then(|b| b.join(&link).ok()) else {
                            continue;
                        };
                        if same_host(&url, next.as_str()) && looks_like_html(next.path()) {
                            queue.push_back((next.to_string(), depth + 1));
                        }
                    }
                }
                pages.push(h.summary);
            }
            Err(e) => pages.push(json!({ "url": url, "fetched": false, "error": e })),
        }
    }
    json!({
        "kind": "dataset_crawl",
        "pages_fetched": fetched,
        "datasets_found": found,
        "datasets_added": added,
        "limits": { "max_pages": limits.max_pages, "depth": limits.depth, "per_host_delay_ms": limits.delay_ms, "robots_txt": "honoured" },
        "store_file": store.path().display().to_string(),
        "pages": pages,
    })
}

fn same_host(a: &str, b: &str) -> bool {
    match (url::Url::parse(a), url::Url::parse(b)) {
        (Ok(a), Ok(b)) => {
            a.host_str().is_some()
                && a.host_str() == b.host_str()
                && matches!(b.scheme(), "http" | "https")
        }
        _ => false,
    }
}

fn looks_like_html(path: &str) -> bool {
    let ext = path
        .rsplit('/')
        .next()
        .and_then(|f| f.rsplit_once('.'))
        .map(|(_, e)| e.to_ascii_lowercase());
    !matches!(
        ext.as_deref(),
        Some(
            "pdf"
                | "zip"
                | "gz"
                | "tgz"
                | "csv"
                | "json"
                | "xml"
                | "xls"
                | "xlsx"
                | "parquet"
                | "jpg"
                | "jpeg"
                | "png"
                | "gif"
                | "svg"
                | "mp4"
                | "css"
                | "js"
        )
    )
}

struct Harvested {
    summary: Value,
    html: String,
    datasets: usize,
    added: usize,
}

/// Capture one page to the WARC archive and harvest its Dataset markup into `store`.
fn harvest_page(
    root: &Path,
    store: &DatasetStore,
    url: &str,
    collection: &str,
    fetch: &dyn Fn(&str, &FetchOptions) -> Result<webfold::fetch::FetchResponse, String>,
) -> Result<Harvested, String> {
    let seen: std::cell::RefCell<Option<webfold::fetch::FetchResponse>> =
        std::cell::RefCell::new(None);
    let citation = capture_to_warc(
        root,
        url,
        &CaptureOptions {
            collection: Some(collection),
            ..Default::default()
        },
        |u: &str, o: &FetchOptions| {
            let r = fetch(u, o)?;
            *seen.borrow_mut() = Some(r.clone());
            Ok(r)
        },
    )
    .map_err(|e| format!("capture failed: {e}"))?;
    let response = seen.into_inner().ok_or("capture returned no response")?;
    let warc_abs = PathBuf::from(citation["warc_file"].as_str().unwrap_or_default());
    let rel = warc_abs
        .strip_prefix(root)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"));
    let capture = PageCapture {
        page_url: url.to_string(),
        retrieved_at: citation["fetched_at"].as_str().map(str::to_string),
        http_status: Some(response.status),
        response_sha256: Some(sha256_hex(&response.body)),
        record_id: citation["record_id"].as_str().map(str::to_string),
        warc_file: rel,
        offset: citation["offset"].as_u64(),
        length: citation["length"].as_u64(),
        payload_digest: citation["payload_digest"].as_str().map(str::to_string),
    };
    let mut summary = json!({
        "url": url,
        "fetched": true,
        "status": response.status,
        "capture": citation,
    });
    let html_like = response.headers.iter().any(|(k, v)| {
        k.eq_ignore_ascii_case("content-type") && (v.contains("html") || v.contains("xml"))
    }) || response.body.first() == Some(&b'<');
    if !html_like
        || response.body.len() > MAX_HARVEST_BYTES
        || !(200..300).contains(&response.status)
    {
        summary["harvest"] =
            json!("not scanned: non-2xx, non-HTML or oversized response (archived only)");
        return Ok(Harvested {
            summary,
            html: String::new(),
            datasets: 0,
            added: 0,
        });
    }
    let html = String::from_utf8_lossy(&response.body).into_owned();
    let extraction = extract_datasets(&html, &capture);
    let added = store
        .append(&extraction.records)
        .map_err(|e| format!("write {}: {e}", store.path().display()))?;
    summary["datasets"] = json!(extraction.records.iter().map(|r| &r.id).collect::<Vec<_>>());
    summary["datasets_added"] = json!(added);
    summary["markup"] = json!({
        "jsonld_blocks": extraction.report.jsonld_blocks,
        "jsonld_malformed": extraction.report.jsonld_malformed,
        "microdata_items": extraction.report.microdata_items,
        "errors": extraction.report.errors,
    });
    Ok(Harvested {
        datasets: extraction.records.len(),
        added,
        summary,
        html,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{call_tool, tools};
    use std::cell::RefCell;

    const ZENODO: &str = include_str!("../../../tests/fixtures/dataset/zenodo.html");
    const TWO: &str = include_str!("../../../tests/fixtures/dataset/two.html");
    const KAGGLE: &str = include_str!("../../../tests/fixtures/dataset/kaggle.html");

    fn root(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("webfold-mcp-dataset-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn page_fetch<'a>(
        pages: &'static [(&'static str, &'static str)],
        log: &'a RefCell<Vec<String>>,
    ) -> impl Fn(&str, &FetchOptions) -> Result<webfold::fetch::FetchResponse, String> + 'a {
        move |url: &str, _o: &FetchOptions| {
            log.borrow_mut().push(url.to_string());
            pages
                .iter()
                .find(|(u, _)| *u == url)
                .map(|(_, body)| webfold::fetch::FetchResponse {
                    status: 200,
                    headers: vec![("content-type".into(), "text/html; charset=utf-8".into())],
                    body: body.as_bytes().to_vec(),
                })
                .ok_or_else(|| format!("fixture has no {url}"))
        }
    }

    static SITE: &[(&str, &str)] = &[
        ("https://zenodo.example/records/1", ZENODO),
        ("https://zenodo.example/records/2", TWO),
        ("https://zenodo.example/records/3", KAGGLE),
        (
            "https://zenodo.example/",
            r#"<a href="/records/1">1</a> <a href="/records/2#x">2</a> <a href="https://elsewhere.example/records/9">off</a> <a href="/files/data.csv">csv</a>"#,
        ),
    ];

    // The crawl hook is fallible by construction; this policy never fails, and says so.
    #[allow(clippy::unnecessary_wraps)]
    fn allow_all(_: &str) -> Result<bool, String> {
        Ok(true)
    }

    fn crawl(
        root: &Path,
        seeds: &[&str],
        limits: &CrawlLimits,
        allowed: &dyn Fn(&str) -> Result<bool, String>,
    ) -> (Value, Vec<String>, Vec<(String, u64)>) {
        let log = RefCell::new(Vec::new());
        let pauses = RefCell::new(Vec::new());
        let fetch = page_fetch(SITE, &log);
        let pause = |u: &str, ms: u64| pauses.borrow_mut().push((u.to_string(), ms));
        let seeds: Vec<String> = seeds.iter().map(ToString::to_string).collect();
        let guard = |u: &str| {
            if u.contains("127.0.0.1") {
                // The default policy, stated explicitly: another test in this binary allows
                // loopback for the whole process (the policy is process-wide), which made the
                // refusal below depend on which test ran first.
                webfold::fetch::hop_guard::check_url_permitted(
                    u,
                    webfold::fetch::hop_guard::DestinationPolicy::default(),
                )
                .map(|_| ())
            } else {
                Ok(())
            }
        };
        let out = crawl_in(
            root,
            &seeds,
            "datasets",
            limits,
            &CrawlDeps {
                allowed,
                guard: &guard,
                pause: &pause,
                fetch: &fetch,
            },
        );
        let (l, p) = (log.borrow().clone(), pauses.borrow().clone());
        (out, l, p)
    }

    fn limits(max_pages: usize, depth: usize) -> CrawlLimits {
        CrawlLimits {
            max_pages,
            depth,
            delay_ms: DEFAULT_DELAY_MS,
        }
    }

    #[test]
    fn crawl_search_show_and_verify_end_to_end_on_a_fixture_archive() {
        let root = root("e2e");
        let (out, fetched, pauses) = crawl(
            &root,
            &[
                "https://zenodo.example/records/1",
                "https://zenodo.example/records/2",
            ],
            &limits(5, 0),
            &allow_all,
        );
        assert_eq!(out["pages_fetched"], 2);
        assert_eq!(
            out["datasets_found"], 4,
            "1 from zenodo.html, 3 distinct from two.html"
        );
        assert_eq!(out["datasets_added"], 4);
        assert_eq!(fetched.len(), 2);
        assert!(
            pauses.iter().all(|(_, ms)| *ms == DEFAULT_DELAY_MS) && pauses.len() == 2,
            "every fetch is preceded by the per-host pause"
        );

        // re-crawling an unchanged page adds nothing
        let (again, _, _) = crawl(
            &root,
            &["https://zenodo.example/records/1"],
            &limits(5, 0),
            &allow_all,
        );
        assert_eq!(again["datasets_found"], 1);
        assert_eq!(again["datasets_added"], 0);

        // dataset_search over the archive, corpusforge absent
        let args = json!({ "query": "sea level tide", "limit": 5 });
        let text = search_in(&root, &args, "/nonexistent/corpusforge").unwrap();
        let res: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(res["kind"], "dataset_search");
        assert_eq!(res["corpusforge"], "unavailable");
        assert!(res["notes"][0]
            .as_str()
            .unwrap()
            .contains("only webfold's own archive"));
        let top = &res["records"][0];
        assert_eq!(top["id"], "so:doi:10.5281/zenodo.1234567");
        assert_eq!(top["schema"], 1);
        assert_eq!(top["source"], "schema-org");
        assert!(top["discovered_via"].as_str().unwrap().starts_with(
            "webfold-capture page=https://zenodo.example/records/1 record=<urn:uuid:"
        ));

        // dataset_show --verify re-derives the record from its WARC record
        let shown: Value = serde_json::from_str(
            &show_in(
                &root,
                &json!({ "id": "so:doi:10.5281/zenodo.1234567", "verify": true }),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(shown["record"]["title"], "Sea level records 1900-2020");
        assert_eq!(
            shown["verification"]["ok"], true,
            "{}",
            shown["verification"]
        );
        assert_eq!(shown["verification"]["checks"].as_array().unwrap().len(), 5);
        // by landing-page URL, without verify
        let by_url: Value = serde_json::from_str(
            &show_in(
                &root,
                &json!({ "id": "https://zenodo.org/records/1234567" }),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(by_url.get("verification").is_none());
        assert!(show_in(&root, &json!({ "id": "so:nope" })).is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn verification_fails_when_the_archived_bytes_change() {
        let root = root("tamper");
        crawl(
            &root,
            &["https://zenodo.example/records/3"],
            &limits(1, 0),
            &allow_all,
        );
        // flip the stored digest so the record no longer matches its provenance
        let store = DatasetStore::in_dir(&root);
        let text = std::fs::read_to_string(store.path())
            .unwrap()
            .replace("\"response_sha256\":\"", "\"response_sha256\":\"00");
        std::fs::write(store.path(), text).unwrap();
        let id = store.load().records[0]["id"].as_str().unwrap().to_string();
        let shown: Value =
            serde_json::from_str(&show_in(&root, &json!({ "id": id, "verify": true })).unwrap())
                .unwrap();
        assert_eq!(shown["verification"]["ok"], false);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn robots_disallowed_pages_are_never_fetched() {
        let root = root("robots");
        let deny = |u: &str| Ok(!u.ends_with("/records/2"));
        let (out, fetched, _) = crawl(
            &root,
            &[
                "https://zenodo.example/records/1",
                "https://zenodo.example/records/2",
            ],
            &limits(5, 0),
            &deny,
        );
        assert_eq!(fetched, ["https://zenodo.example/records/1"]);
        assert_eq!(out["pages"][1]["skipped"], "disallowed by robots.txt");
        let failing = |_: &str| Err("timeout".to_string());
        let (out, fetched, _) = crawl(
            &root,
            &["https://zenodo.example/records/1"],
            &limits(5, 0),
            &failing,
        );
        assert!(fetched.is_empty(), "an undecidable robots.txt is a refusal");
        assert!(out["pages"][0]["skipped"]
            .as_str()
            .unwrap()
            .contains("robots.txt check failed"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn page_cap_and_depth_are_enforced() {
        let root = root("caps");
        // depth 0: only the seed
        let (out, fetched, _) = crawl(
            &root,
            &["https://zenodo.example/"],
            &limits(5, 0),
            &allow_all,
        );
        assert_eq!(fetched.len(), 1);
        assert_eq!(out["datasets_found"], 0);
        // depth 1: seed + same-host html links only (not the off-site link, not the .csv)
        let (_, fetched, _) = crawl(
            &root,
            &["https://zenodo.example/"],
            &limits(5, 1),
            &allow_all,
        );
        assert_eq!(
            fetched,
            [
                "https://zenodo.example/",
                "https://zenodo.example/records/1",
                "https://zenodo.example/records/2"
            ]
        );
        // page cap beats depth
        let (out, fetched, _) = crawl(
            &root,
            &["https://zenodo.example/"],
            &limits(2, 1),
            &allow_all,
        );
        assert_eq!(fetched.len(), 2);
        assert!(out["pages"].as_array().unwrap().iter().any(|p| p["skipped"]
            .as_str()
            .is_some_and(|s| s.contains("page cap"))));
        // non-http seeds and loopback are refused
        let (out, fetched, _) = crawl(
            &root,
            &["file:///etc/passwd", "http://127.0.0.1:9/x"],
            &limits(5, 0),
            &allow_all,
        );
        assert!(fetched.is_empty(), "{out}");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn limits_have_small_defaults_and_hard_caps() {
        let d = CrawlLimits::from_args(&json!({}));
        assert_eq!((d.max_pages, d.depth, d.delay_ms), (5, 0, 2000));
        let c = CrawlLimits::from_args(
            &json!({ "max_pages": 10_000, "depth": 9, "per_host_delay_ms": 0 }),
        );
        assert_eq!((c.max_pages, c.depth, c.delay_ms), (50, 2, 1000));
    }

    #[test]
    fn tools_are_advertised_and_dispatched() {
        let listed = tools();
        let names: Vec<&str> = listed
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        for n in ["dataset_search", "dataset_show", "dataset_crawl"] {
            assert!(names.contains(&n), "{n} listed");
        }
        let err = call_tool("dataset_crawl", &json!({})).expect_err("needs urls or sitemap");
        assert!(err.contains("urls"), "{err}");
        let err = call_tool("dataset_search", &json!({})).expect_err("needs a query");
        assert!(err.contains("query"), "{err}");
        let err = call_tool(
            "dataset_search",
            &json!({ "query": "x", "sources": ["bogus"] }),
        )
        .expect_err("unknown source");
        assert!(err.contains("unknown source"), "{err}");
    }
}
