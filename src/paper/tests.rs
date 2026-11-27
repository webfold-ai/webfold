use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::json;

use super::id::PaperId;
use super::*;

const WORK: &str = include_str!("../../tests/fixtures/paper/openalex_work.json");
const CROSSREF: &str = include_str!("../../tests/fixtures/paper/crossref_work.json");

type Route = (&'static str, u16, Vec<(String, String)>, String);

/// Canned responses by URL substring, first match wins; records every URL asked for.
struct Mock {
    routes: Vec<Route>,
    seen: std::sync::Mutex<Vec<String>>,
}

impl Mock {
    fn new(routes: Vec<Route>) -> Arc<Self> {
        Arc::new(Self {
            routes,
            seen: std::sync::Mutex::new(Vec::new()),
        })
    }
    fn seen(&self) -> Vec<String> {
        self.seen.lock().expect("lock").clone()
    }
}

impl FetchBackend for Mock {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(async move {
            self.seen.lock().expect("lock").push(url.to_owned());
            for (needle, status, headers, body) in &self.routes {
                if url.contains(needle) {
                    return Ok(FetchResponse {
                        status: *status,
                        headers: headers.clone(),
                        body: body.clone().into_bytes(),
                    });
                }
            }
            Err(format!("no route for {url}"))
        })
    }
}

fn ok(needle: &'static str, body: impl Into<String>) -> Route {
    (needle, 200, Vec::new(), body.into())
}

fn status(needle: &'static str, code: u16, body: &str) -> Route {
    (needle, code, Vec::new(), body.to_owned())
}

fn client(mock: &Arc<Mock>, key: Option<&str>) -> PaperClient<Mock> {
    PaperClient::new(
        Arc::clone(mock),
        PaperConfig {
            api_key: key.map(str::to_owned),
            ..PaperConfig::default()
        },
    )
}

fn run<T>(f: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(f)
}

fn brief(id: &str) -> serde_json::Value {
    json!({"id": format!("https://openalex.org/{id}"), "title": format!("title {id}"),
           "publication_year": 2020, "cited_by_count": 1, "doi": null, "ids": {}})
}

fn page(total: u64, cursor: Option<&str>, ids: &[&str]) -> String {
    json!({"meta": {"count": total, "next_cursor": cursor},
           "results": ids.iter().map(|i| brief(i)).collect::<Vec<_>>()})
    .to_string()
}

fn doi_request() -> Request {
    Request::new(PaperId::parse("10.1073/pnas.2624491123").expect("doi"))
}

#[test]
fn a_doi_resolves_with_its_references_in_the_papers_own_order() {
    let wanted = ["W1826745533", "W1979769287", "W2049176462"];
    // OpenAlex answers a batch in its own order, here reversed; two of the thirty return no record.
    let reversed = [wanted[2], wanted[1], wanted[0]];
    let mock = Mock::new(vec![
        ok("filter=openalex:", page(3, None, &reversed)),
        ok("/works/doi:10.1073/pnas.2624491123", WORK),
    ]);
    let mut req = doi_request();
    req.references = true;
    let r = run(client(&mock, None).resolve(&req)).expect("resolves");

    assert_eq!(r.id, "doi:10.1073/pnas.2624491123");
    assert_eq!(r.paper.source, "openalex");
    let refs = r.references.expect("asked for");
    assert_eq!(refs.total, 30, "the paper's own count");
    let got: Vec<_> = refs
        .items
        .iter()
        .filter_map(|b| b.openalex_id.clone())
        .collect();
    assert_eq!(got, wanted, "the paper's order, not the batch's");
    assert_eq!(
        refs.unresolved, 27,
        "ids the service could not return are counted, not dropped"
    );
    assert!(refs.truncated, "3 of 30 returned");
    assert!(
        r.notes
            .iter()
            .any(|n| n.contains("27 of 30 ids returned no record")),
        "{:?}",
        r.notes
    );
    assert!(
        r.cited_by.is_none() && r.similar.is_none(),
        "only what was asked for"
    );
}

#[test]
fn an_arxiv_id_is_looked_up_through_its_datacite_doi() {
    let mock = Mock::new(vec![ok("/works/doi:", WORK)]);
    let req = Request::new(PaperId::parse("arXiv:2607.15832v1").expect("id"));
    let r = run(client(&mock, None).resolve(&req)).expect("resolves");
    assert!(
        mock.seen()[0].contains("/works/doi:10.48550/arxiv.2607.15832?"),
        "{:?}",
        mock.seen()
    );
    assert_eq!(r.id, "arXiv:2607.15832v1");
    assert_eq!(r.paper.arxiv.as_deref(), Some("2607.15832"));
}

#[test]
fn cited_by_pages_on_until_max_and_flags_truncation_both_ways() {
    let routes = || {
        vec![
            ok("cursor=C2", page(4, None, &["W3", "W4"])),
            ok("cursor=%2A", page(4, Some("C2"), &["W1", "W2"])),
            ok("/works/doi:", WORK),
        ]
    };
    // max below the total: stops at max and says more exist.
    let mock = Mock::new(routes());
    let mut req = doi_request();
    req.cited_by = true;
    req.max = 3;
    let r = run(client(&mock, None).resolve(&req)).expect("resolves");
    let c = r.cited_by.expect("asked for");
    assert_eq!((c.total, c.returned, c.truncated), (4, 3, true));

    // max above the total: reads every page and does not claim truncation.
    let mock = Mock::new(routes());
    req.max = 50;
    let r = run(client(&mock, None).resolve(&req)).expect("resolves");
    let c = r.cited_by.expect("asked for");
    assert_eq!((c.total, c.returned, c.truncated), (4, 4, false));
    let ids: Vec<_> = c
        .items
        .iter()
        .filter_map(|b| b.openalex_id.clone())
        .collect();
    assert_eq!(ids, ["W1", "W2", "W3", "W4"]);
}

#[test]
fn a_failing_second_page_keeps_the_first_and_says_so() {
    let mock = Mock::new(vec![
        status("cursor=C2", 429, r#"{"error":"budget"}"#),
        ok("cursor=%2A", page(4, Some("C2"), &["W1", "W2"])),
        ok("/works/doi:", WORK),
    ]);
    let mut req = doi_request();
    req.cited_by = true;
    let r = run(client(&mock, None).resolve(&req)).expect("the first page is still an answer");
    let c = r.cited_by.expect("asked for");
    assert_eq!((c.returned, c.truncated), (2, true));
    let note = r
        .notes
        .iter()
        .find(|n| n.contains("cited-by stopped"))
        .expect("noted");
    assert!(
        note.contains("after 2 items") && note.contains("429"),
        "{note}"
    );
    assert!(
        note.contains("OPENALEX_API_KEY"),
        "the fix is named: {note}"
    );
}

#[test]
fn a_doi_openalex_lacks_falls_back_to_crossref_and_says_the_graph_is_unavailable() {
    let mock = Mock::new(vec![
        status(
            "api.openalex.org",
            404,
            r#"{"error":"Not Found","message":"Work doi:x not found"}"#,
        ),
        ok("api.crossref.org/works/", CROSSREF),
    ]);
    let mut req = doi_request();
    req.references = true;
    req.cited_by = true;
    req.similar = true;
    let r = run(client(&mock, None).resolve(&req)).expect("crossref answers");
    assert_eq!(r.paper.source, "crossref");
    assert_eq!(
        r.paper.title,
        "A zero-one law for one-shot system identification"
    );
    assert!(r.references.is_none() && r.cited_by.is_none() && r.similar.is_none());
    assert!(
        r.notes
            .iter()
            .any(|n| n.contains("OpenAlex gave no record") && n.contains("404")),
        "{:?}",
        r.notes
    );
    for list in ["references", "cited-by", "similar"] {
        assert!(
            r.notes
                .iter()
                .any(|n| n.starts_with(&format!("{list} not returned"))),
            "{list} must be reported as not returned: {:?}",
            r.notes
        );
    }
}

#[test]
fn when_nothing_answers_the_error_names_every_host_and_the_fix() {
    let mock = Mock::new(vec![
        status("api.openalex.org", 429, r#"{"message":"budget spent"}"#),
        status("api.crossref.org", 500, "oops"),
    ]);
    let e = run(client(&mock, None).resolve(&doi_request())).expect_err("both fail");
    let s = e.to_string();
    assert!(
        s.contains("api.openalex.org") && s.contains("api.crossref.org"),
        "{s}"
    );
    assert!(s.contains("429") && s.contains("500"), "{s}");
    assert!(s.contains("OPENALEX_API_KEY"), "{s}");
    assert!(matches!(e, PaperError::NotFound { .. }));
}

#[test]
fn a_cloudflare_challenge_is_named_not_reported_as_an_empty_answer() {
    let challenge: Route = (
        "api.openalex.org",
        403,
        vec![("cf-mitigated".into(), "challenge".into())],
        "<!DOCTYPE html><title>Just a moment...</title>".into(),
    );
    let mock = Mock::new(vec![challenge, status("api.crossref.org", 404, "{}")]);
    let e = run(client(&mock, None).resolve(&doi_request())).expect_err("blocked");
    let s = e.to_string();
    assert!(s.contains("Cloudflare challenge"), "{s}");
    assert!(s.contains("HTML page"), "{s}");
}

#[test]
fn the_api_key_is_sent_and_never_printed() {
    let mock = Mock::new(vec![
        status("api.openalex.org", 500, "boom"),
        status("api.crossref.org", 500, "boom"),
    ]);
    let e = run(client(&mock, Some("SECRETKEY")).resolve(&doi_request())).expect_err("fails");
    assert!(
        mock.seen().iter().any(|u| u.contains("api_key=SECRETKEY")),
        "the key rides the OpenAlex request: {:?}",
        mock.seen()
    );
    assert!(!e.to_string().contains("SECRETKEY"), "{e}");
    assert!(
        mock.seen()
            .iter()
            .filter(|u| u.contains("crossref"))
            .all(|u| !u.contains("SECRETKEY")),
        "the key goes to OpenAlex only"
    );
}

const ARXIV_FEED: &str = include_str!("../../tests/fixtures/arxiv/search_multi.xml");

#[test]
fn a_preprint_openalex_lacks_resolves_from_arxiv_and_says_the_graph_is_unavailable() {
    let mock = Mock::new(vec![
        status("api.openalex.org", 404, r#"{"error":"Not Found"}"#),
        ok("export.arxiv.org", ARXIV_FEED),
    ]);
    let mut req = Request::new(PaperId::parse("2611.00001v2").expect("id"));
    req.cited_by = true;
    req.similar = true;
    let r = run(client(&mock, None).resolve(&req)).expect("arXiv answers");
    assert_eq!(r.paper.source, "arxiv");
    assert_eq!(r.paper.arxiv.as_deref(), Some("2611.00001"));
    assert!(!r.paper.title.is_empty() && !r.paper.authors.is_empty());
    assert!(r.cited_by.is_none() && r.similar.is_none());
    assert!(
        r.notes
            .iter()
            .any(|n| n.contains("OpenAlex gave no record")),
        "{:?}",
        r.notes
    );
    assert!(
        r.notes
            .iter()
            .any(|n| n.starts_with("cited-by not returned")),
        "{:?}",
        r.notes
    );
    assert!(
        r.notes
            .iter()
            .any(|n| n.starts_with("similar not returned")),
        "{:?}",
        r.notes
    );
}

#[test]
fn a_feed_that_does_not_hold_the_asked_for_paper_is_not_taken_for_it() {
    // The feed holds other papers; resolving to the first of them would be a different paper.
    let mock = Mock::new(vec![
        status("api.openalex.org", 404, r#"{"error":"Not Found"}"#),
        ok("export.arxiv.org", ARXIV_FEED),
    ]);
    let req = Request::new(PaperId::parse("2611.99999").expect("id"));
    let e = run(client(&mock, None).resolve(&req)).expect_err("not that paper");
    let s = e.to_string();
    assert!(s.contains("arxiv.org") && s.contains("2611.99999"), "{s}");
    assert!(matches!(e, PaperError::NotFound { .. }));
}
