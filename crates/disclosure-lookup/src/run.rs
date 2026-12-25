//! The run: options in, one row per input out, and the exit code.
//!
//! Each input is reduced to its registered domain; each distinct domain is asked once, at most
//! `rate_limit` times a minute and at most `max_lookups` domains per run; an answer is shared by
//! every input that resolved to it. A 429 or 503 is retried once after the wait the API asks for.
//! Nothing that is not a public registered domain is ever put into a request.

use std::collections::HashMap;
use std::io::Write;
use std::time::{Duration, Instant};

use wirefold::codec::syntax::{AsTerm, SyntaxTerm};

use crate::domain::{host_of, registered_domain};
use crate::lookup::{self, Answer, Route};
use crate::term::{self, optional, string};
use crate::transport::{Header, Request, Transport};
use crate::{DEFAULT_ENDPOINT, NAME, REMINDER, VERSION};

/// Longest input echoed back in a row.
const MAX_INPUT: usize = 512;
/// A `Retry-After` that is missing or unreadable: the API's typical ask.
const DEFAULT_RETRY_AFTER: u64 = 30;
/// Never wait longer than this for a retry, whatever the header says.
const MAX_RETRY_AFTER: u64 = 120;

/// What the user asked for, after parsing.
#[derive(Debug, Clone)]
pub struct Options {
    /// The lookup endpoint: an `https:` URL.
    pub endpoint: String,
    /// An optional lookup.disclose.io API key, sent as a bearer token.
    pub api_key: Option<String>,
    /// Most lookups per minute.
    pub rate_limit: u32,
    /// Most distinct domains to ask in one run.
    pub max_lookups: u32,
    /// How long to wait for one lookup.
    pub timeout: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            endpoint: DEFAULT_ENDPOINT.to_string(),
            api_key: None,
            rate_limit: 25,
            max_lookups: 500,
            timeout: Duration::from_secs(30),
        }
    }
}

/// Exit status: 0 when at least one input got an answer, 1 when none did, 2 on a usage error.
pub const EXIT_OK: u8 = 0;
pub const EXIT_NO_ROWS: u8 = 1;
pub const EXIT_USAGE: u8 = 2;

/// What the run did, for the summary line and the tests.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Summary {
    pub inputs: usize,
    /// Inputs with an answer from the API, whatever its status.
    pub answered: usize,
    /// Inputs for which nothing was sent.
    pub skipped: usize,
    /// Inputs whose lookup got no answer.
    pub failed: usize,
    /// HTTP requests sent, retries included.
    pub requests: usize,
}

/// One JSONL row. A row always carries `input`, `domain`, `status`, `owner`, `route_class`,
/// `routes`, `coordinator` and `note`; `request_id`, `reason` and `error` appear when they apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The input as given, reduced to a host name (lowercased, no scheme, path or port).
    pub input: String,
    /// The registered domain that was sent; `null` when nothing was sent.
    pub domain: Option<String>,
    /// `complete`, `partial` or `failed` as the API reports it; `skipped` when nothing was sent;
    /// `error` when the API could not be reached or answered oddly.
    pub status: String,
    /// The organization lookup.disclose.io attributes the domain to.
    pub owner: Option<String>,
    /// The route class the API summarises the answer with (`none` when there is no route).
    pub route_class: Option<String>,
    /// The verified routes, the API's recommendation first.
    pub routes: Vec<Route>,
    /// A coordinator such as CERT/CC when one is known: never the owner's contact.
    pub coordinator: Option<String>,
    /// The API's request id, to quote when asking the API's operators about a lookup.
    pub request_id: Option<String>,
    /// Why nothing was sent.
    pub reason: Option<String>,
    /// Why there is no answer.
    pub error: Option<String>,
    pub note: &'static str,
}

impl Row {
    /// The row as the wirefold term that is written to stdout: the keys in this order, the three
    /// that do not always apply (`request_id`, `reason`, `error`) left out when they do not, and
    /// the ones that are always written as `null` when they are not known.
    #[must_use]
    pub fn to_term(&self) -> SyntaxTerm {
        let mut fields = vec![
            ("input".to_string(), string(&self.input)),
            ("domain".to_string(), optional(&self.domain)),
            ("status".to_string(), string(&self.status)),
            ("owner".to_string(), optional(&self.owner)),
            ("route_class".to_string(), optional(&self.route_class)),
            (
                "routes".to_string(),
                SyntaxTerm::Fourth(self.routes.iter().map(|r| r.to_term()).collect()),
            ),
            ("coordinator".to_string(), optional(&self.coordinator)),
        ];
        if let Some(id) = &self.request_id {
            fields.push(("request_id".to_string(), string(id)));
        }
        if let Some(reason) = &self.reason {
            fields.push(("reason".to_string(), string(reason)));
        }
        if let Some(error) = &self.error {
            fields.push(("error".to_string(), string(error)));
        }
        fields.push(("note".to_string(), string(self.note)));
        SyntaxTerm::Bu(fields)
    }
}

/// Check the options the parser filled in: the endpoint must be an `https:` URL with a host,
/// without userinfo, and the rate limit must be a positive number.
pub fn validate(options: &Options) -> Result<(), String> {
    let Some(rest) = options.endpoint.strip_prefix("https://") else {
        return Err(format!(
            "--endpoint must be an https:// URL, not {:?}",
            options.endpoint
        ));
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit_once(':').map_or(authority, |(h, _)| h);
    if host.is_empty()
        || !host
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '.'))
    {
        return Err(format!(
            "--endpoint has no plain host name: {:?}",
            options.endpoint
        ));
    }
    if options.rate_limit == 0 {
        return Err("--rate-limit must be at least 1".to_string());
    }
    Ok(())
}

/// The headers every request carries: the client name and version, one random session id, and
/// the bearer token only when a key was given. Nothing else about the caller.
pub fn headers(api_key: Option<&str>, session: &str) -> Vec<Header> {
    let client = format!("{NAME}/{VERSION}");
    let mut headers = vec![
        Header {
            name: "Accept",
            value: "application/json".to_string(),
        },
        Header {
            name: "Content-Type",
            value: "application/json".to_string(),
        },
        Header {
            name: "User-Agent",
            value: format!("{client} session={session}"),
        },
        Header {
            name: "X-Lookup-Client",
            value: client,
        },
        Header {
            name: "X-Lookup-Session",
            value: session.to_string(),
        },
    ];
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        headers.push(Header {
            name: "Authorization",
            value: format!("Bearer {key}"),
        });
    }
    headers
}

/// Run one invocation over `inputs` (the arguments and the stdin lines, in order). Rows go to
/// `out`, progress to `err`, waits go through `sleep`. Returns the summary and the exit status.
pub fn run<W: Write, E: Write>(
    options: &Options,
    session: &str,
    inputs: impl IntoIterator<Item = String>,
    transport: &mut dyn Transport,
    sleep: &mut dyn FnMut(Duration),
    out: &mut W,
    err: &mut E,
) -> (Summary, u8) {
    let headers = headers(options.api_key.as_deref(), session);
    let mut rate = RateWindow::new(options.rate_limit);
    let mut answers: HashMap<String, Cached> = HashMap::new();
    let mut summary = Summary::default();
    for line in inputs {
        summary.inputs += 1;
        let row = one(
            &line,
            options,
            &headers,
            transport,
            sleep,
            &mut rate,
            &mut answers,
            &mut summary,
            err,
        );
        if row.status == "skipped" {
            summary.skipped += 1;
        } else if row.status == "error" {
            summary.failed += 1;
        } else {
            summary.answered += 1;
        }
        let json = term::render(&row.to_term());
        if let Err(e) = writeln!(out, "{json}") {
            let _ = writeln!(err, "disclosure-lookup: stdout: {e}");
            break;
        }
        progress(err, &row);
    }
    let code = if summary.answered > 0 {
        EXIT_OK
    } else {
        EXIT_NO_ROWS
    };
    let _ = writeln!(
        err,
        "disclosure-lookup: {} inputs, {} answered, {} skipped, {} errors, {} requests to {}",
        summary.inputs,
        summary.answered,
        summary.skipped,
        summary.failed,
        summary.requests,
        options.endpoint
    );
    (summary, code)
}

/// What is kept for every input that resolves to the same domain: one request per domain.
#[derive(Debug, Clone)]
enum Cached {
    Answer(Answer),
    Failed(String),
}

#[allow(clippy::too_many_arguments)]
fn one(
    line: &str,
    options: &Options,
    headers: &[Header],
    transport: &mut dyn Transport,
    sleep: &mut dyn FnMut(Duration),
    rate: &mut RateWindow,
    answers: &mut HashMap<String, Cached>,
    summary: &mut Summary,
    err: &mut dyn Write,
) -> Row {
    let echoed: String = line.trim().chars().take(MAX_INPUT).collect();
    let Some(host) = host_of(line) else {
        return skipped(echoed, None, "not a host name");
    };
    let Some(domain) = registered_domain(&host) else {
        return skipped(
            host,
            None,
            "not a public registered domain (an IP address, an internal name, a bare public suffix or an unlisted suffix)",
        );
    };
    let cached = match answers.get(&domain) {
        Some(cached) => cached.clone(),
        None => {
            if answers.len() >= options.max_lookups as usize {
                return skipped(host, Some(domain), "max lookups reached for this run");
            }
            let got = ask(
                &domain, options, headers, transport, sleep, rate, summary, err,
            )
            .map_or_else(Cached::Failed, Cached::Answer);
            answers.insert(domain.clone(), got.clone());
            got
        }
    };
    match cached {
        Cached::Failed(error) => Row {
            input: host,
            domain: Some(domain),
            status: "error".to_string(),
            owner: None,
            route_class: None,
            routes: Vec::new(),
            coordinator: None,
            request_id: None,
            reason: None,
            error: Some(error),
            note: REMINDER,
        },
        Cached::Answer(answer) => answered(host, domain, &answer),
    }
}

fn skipped(input: String, domain: Option<String>, reason: &str) -> Row {
    Row {
        input,
        domain,
        status: "skipped".to_string(),
        owner: None,
        route_class: None,
        routes: Vec::new(),
        coordinator: None,
        request_id: None,
        reason: Some(reason.to_string()),
        error: None,
        note: REMINDER,
    }
}

fn answered(host: String, domain: String, answer: &Answer) -> Row {
    Row {
        input: host,
        domain: Some(domain),
        status: answer.status().to_string(),
        owner: answer.owner(),
        route_class: Some(answer.route_class()),
        routes: answer.routes(),
        coordinator: answer.coordinator(),
        request_id: answer.request_id.clone().filter(|r| !r.is_empty()),
        reason: None,
        error: None,
        note: REMINDER,
    }
}

/// Ask once for one domain, retrying a 429 or 503 one time after the wait the API asks for.
#[allow(clippy::too_many_arguments)]
fn ask(
    domain: &str,
    options: &Options,
    headers: &[Header],
    transport: &mut dyn Transport,
    sleep: &mut dyn FnMut(Duration),
    rate: &mut RateWindow,
    summary: &mut Summary,
    err: &mut dyn Write,
) -> Result<Answer, String> {
    let body = term::render(&SyntaxTerm::Bu(vec![("input".to_string(), string(domain))]));
    let mut last = "no request was sent".to_string();
    for attempt in 0..2 {
        rate.acquire(sleep);
        summary.requests += 1;
        let request = Request {
            endpoint: &options.endpoint,
            body: &body,
            headers,
            timeout: options.timeout,
        };
        match transport.post_json(&request) {
            Ok(response) if response.status == 200 => {
                return lookup::parse_answer(&response.body)
                    .ok_or_else(|| "the answer is not a JSON object".to_string())
            }
            Ok(response) if matches!(response.status, 429 | 503) && attempt == 0 => {
                let wait = retry_after(response.retry_after.as_deref());
                let _ = writeln!(
                    err,
                    "disclosure-lookup: {domain}: HTTP {}, waiting {wait}s as the API asked",
                    response.status
                );
                sleep(Duration::from_secs(wait));
                last = format!("HTTP {} before and after waiting", response.status);
            }
            Ok(response) => return Err(format!("HTTP {}", response.status)),
            Err(failure) => return Err(failure.to_string()),
        }
    }
    Err(last)
}

fn progress(err: &mut dyn Write, row: &Row) {
    let line = match (&row.reason, &row.error) {
        (Some(reason), _) => format!("{}: skipped: {}", row.input, reason),
        (None, Some(error)) => format!("{}: {}", row.input, error),
        _ => return,
    };
    let _ = writeln!(err, "disclosure-lookup: {line}");
}

/// The wait a `Retry-After` asks for, in whole seconds, within 1..=120; 30 when unreadable.
fn retry_after(value: Option<&str>) -> u64 {
    value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(DEFAULT_RETRY_AFTER)
        .clamp(1, MAX_RETRY_AFTER)
}

/// At most `limit` lookups in any 60 seconds: a lookup that would exceed it waits for the
/// oldest one to leave the window.
struct RateWindow {
    limit: u32,
    period: Duration,
    stamps: Vec<Instant>,
}

impl RateWindow {
    fn new(limit: u32) -> Self {
        Self {
            limit: limit.max(1),
            period: Duration::from_secs(60),
            stamps: Vec::new(),
        }
    }

    fn acquire(&mut self, sleep: &mut dyn FnMut(Duration)) {
        let now = Instant::now();
        self.stamps.retain(|t| now.duration_since(*t) < self.period);
        if self.stamps.len() >= self.limit as usize {
            let wait = self
                .period
                .saturating_sub(now.duration_since(self.stamps[0]));
            sleep(wait);
        }
        self.stamps.push(Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::{Failure, Response};
    use std::collections::VecDeque;

    /// A transport that answers from a script and records what it was asked.
    #[derive(Default)]
    struct Scripted {
        replies: VecDeque<Result<Response, Failure>>,
        seen: Vec<(String, String, Vec<Header>, Duration)>,
    }

    impl Transport for Scripted {
        fn post_json(&mut self, request: &Request<'_>) -> Result<Response, Failure> {
            self.seen.push((
                request.endpoint.to_string(),
                request.body.to_string(),
                request.headers.to_vec(),
                request.timeout,
            ));
            self.replies.pop_front().expect("one reply per request")
        }
    }

    fn ok(status: u16, body: &str) -> Result<Response, Failure> {
        Ok(Response {
            status,
            retry_after: None,
            body: body.to_string(),
        })
    }

    fn rate_limited() -> Result<Response, Failure> {
        Ok(Response {
            status: 429,
            retry_after: Some("7".to_string()),
            body: String::new(),
        })
    }

    struct Run {
        summary: Summary,
        code: u8,
        stdout: String,
        stderr: String,
        sleeps: Vec<Duration>,
    }

    fn go<const N: usize>(options: &Options, transport: &mut Scripted, inputs: [&str; N]) -> Run {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut sleeps = Vec::new();
        let (summary, code) = run(
            options,
            "00000000-0000-4000-8000-000000000001",
            inputs.iter().map(|s| s.to_string()),
            transport,
            &mut |d: Duration| sleeps.push(d),
            &mut stdout,
            &mut stderr,
        );
        Run {
            summary,
            code,
            stdout: String::from_utf8(stdout).expect("utf-8 rows"),
            stderr: String::from_utf8(stderr).expect("utf-8 progress"),
            sleeps,
        }
    }

    fn rows(run: &Run) -> Vec<SyntaxTerm> {
        run.stdout
            .lines()
            .map(|l| term::parse(l).expect("one JSON object per line"))
            .collect()
    }

    const AUTHORIZED_AGENT: &str = include_str!("../tests/fixtures/complete-authorized-agent.json");
    const NO_ROUTE: &str = include_str!("../tests/fixtures/failed-no-route.json");
    const UNVERIFIED_ONLY: &str = include_str!("../tests/fixtures/partial-unverified-only.json");
    const AUTHORIZED_AGENT_AND_FIRST_PARTY: &str =
        include_str!("../tests/fixtures/complete-authorized-agent-and-first-party.json");
    const FIRST_PARTY: &str = include_str!("../tests/fixtures/complete-first-party.json");

    #[test]
    fn a_domain_gets_its_answer_as_one_row() {
        let mut t = Scripted::default();
        t.replies.push_back(ok(200, AUTHORIZED_AGENT));
        let r = go(
            &Options::default(),
            &mut t,
            ["https://www.example.net/about"],
        );
        assert_eq!(r.code, EXIT_OK);
        assert_eq!(
            r.summary,
            Summary {
                inputs: 1,
                answered: 1,
                skipped: 0,
                failed: 0,
                requests: 1
            }
        );
        let rows = rows(&r);
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(term::string_at(row, "input"), Some("www.example.net"));
        assert_eq!(term::string_at(row, "domain"), Some("example.net"));
        assert_eq!(term::string_at(row, "status"), Some("complete"));
        assert_eq!(term::string_at(row, "owner"), Some("Example Networks"));
        assert_eq!(
            term::string_at(row, "route_class"),
            Some("authorized_agent")
        );
        assert_eq!(
            term::string_at(row, "note"),
            Some("A reporting route is not permission to test.")
        );
        let routes = term::list_at(row, "routes").expect("routes");
        // Every verified direct route, the API's recommendation first.
        assert_eq!(routes.len(), 7, "{routes:?}");
        assert_eq!(
            term::string_at(&routes[0], "value"),
            Some("https://bounty.example/programs/example-networks")
        );
        assert_eq!(term::string_at(&routes[0], "kind"), Some("bug_bounty"));
        assert_eq!(
            term::string_at(&routes[0], "route_class"),
            Some("authorized_agent")
        );
        assert_eq!(
            term::string_at(&routes[0], "delivery_agent"),
            Some("Example Bounty Platform")
        );
        assert_eq!(term::flag_at(&routes[0], "recommended"), Some(true));
        assert_eq!(
            term::string_at(&routes[1], "value"),
            Some("security@example.net")
        );
        assert_eq!(
            term::string_at(&routes[1], "route_class"),
            Some("related_party")
        );
        assert_eq!(term::string_at(&routes[1], "purpose"), Some("intake"));
        assert_eq!(term::flag_at(&routes[1], "recommended"), Some(false));
        // The coordinator and the convention guesses are not routes; the coordinator is named apart.
        assert_eq!(
            term::string_at(row, "coordinator"),
            Some("https://coord.example/report")
        );
        for route in routes {
            assert!(matches!(
                term::string_at(route, "route_class"),
                Some("authorized_agent" | "related_party")
            ));
            assert!(!term::string_at(route, "value")
                .unwrap()
                .contains("coord.example"));
        }
        assert!(r
            .stderr
            .contains("1 inputs, 1 answered, 0 skipped, 0 errors, 1 requests"));
    }

    #[test]
    fn a_first_party_route_and_a_repeated_value() {
        // example.edu: the recommended route is first-party; hostmaster@example.edu appears twice
        // (abuse contact and DNS contact) and security@example.edu twice (security.txt and PSIRT),
        // so eight verified direct contacts give six routes.
        let mut t = Scripted::default();
        t.replies.push_back(ok(200, FIRST_PARTY));
        let r = go(&Options::default(), &mut t, ["example.edu"]);
        let row = &rows(&r)[0];
        assert_eq!(term::string_at(row, "owner"), Some("Example College"));
        assert_eq!(term::string_at(row, "route_class"), Some("first_party"));
        let routes = term::list_at(row, "routes").expect("routes");
        assert_eq!(routes.len(), 6, "{routes:?}");
        assert_eq!(
            term::string_at(&routes[0], "value"),
            Some("https://www.example.edu/security/disclosure")
        );
        assert_eq!(
            term::string_at(&routes[0], "route_class"),
            Some("first_party")
        );
        assert_eq!(
            routes
                .iter()
                .filter(|r| term::string_at(r, "value") == Some("hostmaster@example.edu"))
                .count(),
            1
        );
        assert_eq!(
            routes
                .iter()
                .filter(|r| term::string_at(r, "value") == Some("security@example.edu"))
                .count(),
            1
        );
    }

    #[test]
    fn a_managed_program_and_a_first_party_page_are_both_routes() {
        let mut t = Scripted::default();
        t.replies
            .push_back(ok(200, AUTHORIZED_AGENT_AND_FIRST_PARTY));
        let r = go(&Options::default(), &mut t, ["www.example.org"]);
        let row = &rows(&r)[0];
        assert_eq!(term::string_at(row, "owner"), Some("Example Organisation"));
        let routes = term::list_at(row, "routes").expect("routes");
        assert_eq!(routes.len(), 5, "{routes:?}");
        assert_eq!(
            term::string_at(&routes[0], "value"),
            Some("https://bounty.example/programs/example-org")
        );
        assert!(routes
            .iter()
            .any(|r| term::string_at(r, "route_class") == Some("first_party")
                && term::string_at(r, "value")
                    == Some("https://www.example.org/security/contact/")));
        assert!(
            !routes
                .iter()
                .any(|r| term::string_at(r, "value") == Some("security@example.org")),
            "an unverified convention guess"
        );
    }

    #[test]
    fn the_request_is_the_registered_domain_and_nothing_else() {
        let mut t = Scripted::default();
        t.replies.push_back(ok(200, NO_ROUTE));
        let _ = go(
            &Options::default(),
            &mut t,
            ["https://user:pw@vpn.Example.COM:8443/x?y#z"],
        );
        let (endpoint, body, headers, timeout) = &t.seen[0];
        assert_eq!(endpoint, "https://lookup.disclose.io/api/lookup");
        assert_eq!(body, r#"{"input":"example.com"}"#);
        assert_eq!(*timeout, Duration::from_secs(30));
        let headers: Vec<(&str, &str)> =
            headers.iter().map(|h| (h.name, h.value.as_str())).collect();
        assert_eq!(
            headers,
            vec![
                ("Accept", "application/json"),
                ("Content-Type", "application/json"),
                (
                    "User-Agent",
                    "disclosure-lookup/0.1.0 session=00000000-0000-4000-8000-000000000001"
                ),
                ("X-Lookup-Client", "disclosure-lookup/0.1.0"),
                ("X-Lookup-Session", "00000000-0000-4000-8000-000000000001"),
            ]
        );
    }

    #[test]
    fn a_key_adds_a_bearer_token_and_nothing_else() {
        let mut t = Scripted::default();
        t.replies.push_back(ok(200, NO_ROUTE));
        let options = Options {
            api_key: Some(" k ".to_string()),
            ..Options::default()
        };
        let _ = go(&options, &mut t, ["example.com"]);
        let headers = &t.seen[0].2;
        assert_eq!(headers.len(), 6);
        assert_eq!(headers[5].name, "Authorization");
        assert_eq!(headers[5].value, "Bearer k");
    }

    #[test]
    fn internal_names_ips_and_bare_suffixes_are_never_sent() {
        let mut t = Scripted::default();
        let r = go(
            &Options::default(),
            &mut t,
            [
                "vpn.corp.internal",
                "10.0.0.1",
                "[2001:db8::1]",
                "co.uk",
                "github.io",
                "localhost",
                "not a host",
            ],
        );
        assert_eq!(r.code, EXIT_NO_ROWS);
        assert_eq!(r.summary.requests, 0);
        assert!(t.seen.is_empty(), "nothing may be sent");
        assert_eq!(r.summary.skipped, 7);
        assert_eq!(r.summary.answered, 0);
        let rows = rows(&r);
        for row in &rows {
            assert_eq!(term::string_at(row, "status"), Some("skipped"));
            assert_eq!(term::at(row, "domain"), Some(&SyntaxTerm::Nb));
            assert!(term::string_at(row, "reason").is_some());
            assert_eq!(
                term::string_at(row, "note"),
                Some("A reporting route is not permission to test.")
            );
        }
        assert_eq!(term::string_at(&rows[1], "input"), Some("10.0.0.1"));
        assert_eq!(term::string_at(&rows[2], "input"), Some("2001:db8::1"));
        assert!(r.stderr.contains("skipped: not a public registered domain"));
    }

    #[test]
    fn subdomains_share_one_request() {
        let mut t = Scripted::default();
        t.replies.push_back(ok(200, AUTHORIZED_AGENT));
        let r = go(
            &Options::default(),
            &mut t,
            ["a.example.net", "b.example.net", "example.net"],
        );
        assert_eq!(r.summary.requests, 1);
        assert_eq!(r.summary.answered, 3);
        assert_eq!(t.seen.len(), 1);
        let rows = rows(&r);
        assert_eq!(rows.len(), 3);
        assert_eq!(term::string_at(&rows[0], "input"), Some("a.example.net"));
        assert_eq!(term::string_at(&rows[2], "input"), Some("example.net"));
        assert!(rows
            .iter()
            .all(|r| term::string_at(r, "domain") == Some("example.net")
                && term::string_at(r, "status") == Some("complete")));
    }

    #[test]
    fn a_domain_with_no_route_is_answered_with_no_routes() {
        let mut t = Scripted::default();
        t.replies.push_back(ok(200, NO_ROUTE));
        let r = go(&Options::default(), &mut t, ["example.com"]);
        assert_eq!(r.code, EXIT_OK);
        let row = &rows(&r)[0];
        assert_eq!(term::string_at(row, "status"), Some("failed"));
        assert_eq!(term::string_at(row, "route_class"), Some("none"));
        assert_eq!(term::at(row, "routes"), Some(&SyntaxTerm::Fourth(vec![])));
        assert_eq!(term::at(row, "owner"), Some(&SyntaxTerm::Nb));
        assert_eq!(term::at(row, "coordinator"), Some(&SyntaxTerm::Nb));
    }

    #[test]
    fn an_unverified_lead_is_not_a_route_and_the_coordinator_is_named() {
        let mut t = Scripted::default();
        t.replies.push_back(ok(200, UNVERIFIED_ONLY));
        let r = go(&Options::default(), &mut t, ["example.co.uk"]);
        let row = &rows(&r)[0];
        assert_eq!(term::string_at(row, "status"), Some("partial"));
        assert_eq!(term::string_at(row, "route_class"), Some("inferred"));
        assert_eq!(term::at(row, "routes"), Some(&SyntaxTerm::Fourth(vec![])));
        assert_eq!(
            term::string_at(row, "coordinator"),
            Some("https://coord.example/report")
        );
    }

    #[test]
    fn a_rate_limit_is_waited_for_then_retried_once() {
        let mut t = Scripted::default();
        t.replies.push_back(rate_limited());
        t.replies.push_back(ok(200, AUTHORIZED_AGENT));
        let r = go(&Options::default(), &mut t, ["example.net"]);
        assert_eq!(r.code, EXIT_OK);
        assert_eq!(r.summary.requests, 2);
        assert_eq!(r.sleeps, vec![Duration::from_secs(7)]);
        assert!(r
            .stderr
            .contains("example.net: HTTP 429, waiting 7s as the API asked"));
        assert_eq!(term::string_at(&rows(&r)[0], "status"), Some("complete"));
    }

    #[test]
    fn a_second_rate_limit_is_an_error_not_an_infinite_wait() {
        let mut t = Scripted::default();
        t.replies.push_back(rate_limited());
        t.replies.push_back(ok(503, ""));
        let r = go(&Options::default(), &mut t, ["example.net"]);
        assert_eq!(r.code, EXIT_NO_ROWS);
        assert_eq!(r.summary.requests, 2);
        assert_eq!(r.sleeps, vec![Duration::from_secs(7)]);
        let row = &rows(&r)[0];
        assert_eq!(term::string_at(row, "status"), Some("error"));
        assert_eq!(term::string_at(row, "error"), Some("HTTP 503"));
        assert!(r.stderr.contains("example.net: HTTP 503"));
    }

    #[test]
    fn api_problems_are_error_rows_not_panics() {
        let cases: Vec<(Result<Response, Failure>, &str)> = vec![
            (ok(404, ""), "HTTP 404"),
            (ok(302, ""), "HTTP 302"),
            (ok(200, "<html>"), "the answer is not a JSON object"),
            (ok(200, "[1,2]"), "the answer is not a JSON object"),
            (
                Err(Failure::new("dns error: lookup failed")),
                "no answer: dns error: lookup failed",
            ),
            (
                Err(Failure::new("invalid peer certificate: UnknownIssuer")),
                "no answer: invalid peer certificate: UnknownIssuer",
            ),
        ];
        for (reply, expected) in cases {
            let mut t = Scripted::default();
            t.replies.push_back(reply);
            let r = go(&Options::default(), &mut t, ["example.com"]);
            assert_eq!(r.code, EXIT_NO_ROWS, "{expected}");
            assert_eq!(r.summary.failed, 1, "{expected}");
            let row = &rows(&r)[0];
            assert_eq!(term::string_at(row, "status"), Some("error"), "{expected}");
            assert_eq!(
                term::string_at(row, "domain"),
                Some("example.com"),
                "{expected}"
            );
            assert_eq!(term::string_at(row, "error"), Some(expected), "{expected}");
            assert_eq!(
                term::at(row, "routes"),
                Some(&SyntaxTerm::Fourth(vec![])),
                "{expected}"
            );
        }
    }

    #[test]
    fn an_answer_one_input_already_failed_is_reused_for_the_next_one() {
        let mut t = Scripted::default();
        t.replies.push_back(ok(500, ""));
        let r = go(
            &Options::default(),
            &mut t,
            ["a.example.com", "b.example.com"],
        );
        assert_eq!(r.summary.requests, 1);
        assert_eq!(r.summary.failed, 2);
        assert_eq!(rows(&r).len(), 2);
    }

    #[test]
    fn max_lookups_caps_the_domains_asked_and_says_so() {
        let mut t = Scripted::default();
        t.replies.push_back(ok(200, NO_ROUTE));
        t.replies.push_back(ok(200, NO_ROUTE));
        let options = Options {
            max_lookups: 1,
            ..Options::default()
        };
        let r = go(
            &options,
            &mut t,
            ["example.com", "example.org", "example.org"],
        );
        assert_eq!(r.summary.requests, 1);
        assert_eq!(r.summary.answered, 1);
        assert_eq!(r.summary.skipped, 2);
        let rows = rows(&r);
        assert_eq!(term::string_at(&rows[1], "status"), Some("skipped"));
        assert_eq!(term::string_at(&rows[1], "domain"), Some("example.org"));
        assert_eq!(
            term::string_at(&rows[1], "reason"),
            Some("max lookups reached for this run")
        );
    }

    #[test]
    fn the_rate_window_waits_once_the_limit_is_reached() {
        let mut t = Scripted::default();
        for _ in 0..4 {
            t.replies.push_back(ok(200, NO_ROUTE));
        }
        let options = Options {
            rate_limit: 3,
            ..Options::default()
        };
        let r = go(&options, &mut t, ["a.com", "b.com", "c.com", "d.com"]);
        assert_eq!(r.summary.requests, 4);
        assert_eq!(r.sleeps.len(), 1, "{:?}", r.sleeps);
        assert!(r.sleeps[0] <= Duration::from_secs(60));
        assert!(r.sleeps[0] > Duration::from_secs(59));
    }

    #[test]
    fn no_input_is_no_rows() {
        let mut t = Scripted::default();
        let r = go(&Options::default(), &mut t, []);
        assert_eq!(r.code, EXIT_NO_ROWS);
        assert_eq!(r.summary, Summary::default());
        assert_eq!(r.stdout, "");
    }

    #[test]
    fn empty_lines_are_skipped_rows() {
        let mut t = Scripted::default();
        let r = go(&Options::default(), &mut t, ["", "   "]);
        assert_eq!(r.code, EXIT_NO_ROWS);
        assert_eq!(r.summary.skipped, 2);
        assert_eq!(term::string_at(&rows(&r)[0], "input"), Some(""));
        assert_eq!(
            term::string_at(&rows(&r)[0], "reason"),
            Some("not a host name")
        );
    }

    #[test]
    fn each_row_has_the_same_keys_in_the_same_order() {
        let mut t = Scripted::default();
        t.replies.push_back(ok(200, AUTHORIZED_AGENT));
        t.replies.push_back(ok(500, ""));
        let r = go(
            &Options::default(),
            &mut t,
            ["example.net", "10.0.0.1", "example.org"],
        );
        let lines: Vec<&str> = r.stdout.lines().collect();
        assert_eq!(lines.len(), 3);
        assert!(r.stdout.ends_with('\n'));
        // The order is taken from the bytes: a parsed object would sort its keys.
        let order = |line: &str| -> Vec<&str> {
            let mut found: Vec<(usize, &str)> = [
                "input",
                "domain",
                "status",
                "owner",
                "route_class",
                "routes",
                "coordinator",
                "request_id",
                "reason",
                "error",
                "note",
            ]
            .iter()
            .filter_map(|k| line.find(&format!("\"{k}\":")).map(|i| (i, *k)))
            .collect();
            found.sort();
            found.into_iter().map(|(_, k)| k).collect()
        };
        assert!(
            lines[0].starts_with(
                "{\"input\":\"example.net\",\"domain\":\"example.net\",\"status\":\"complete\",\"owner\":\"Example Networks\","
            ),
            "{}",
            lines[0]
        );
        assert_eq!(
            order(lines[0]),
            vec![
                "input",
                "domain",
                "status",
                "owner",
                "route_class",
                "routes",
                "coordinator",
                "note"
            ]
        );
        assert_eq!(
            order(lines[1]),
            vec![
                "input",
                "domain",
                "status",
                "owner",
                "route_class",
                "routes",
                "coordinator",
                "reason",
                "note"
            ]
        );
        assert_eq!(
            order(lines[2]),
            vec![
                "input",
                "domain",
                "status",
                "owner",
                "route_class",
                "routes",
                "coordinator",
                "error",
                "note"
            ]
        );
        let parsed = rows(&r);
        assert_eq!(parsed.len(), 3);
    }

    #[test]
    fn retry_after_is_read_clamped_and_defaulted() {
        assert_eq!(retry_after(Some("7")), 7);
        assert_eq!(retry_after(Some(" 7 ")), 7);
        assert_eq!(retry_after(Some("0")), 1);
        assert_eq!(retry_after(Some("9999")), 120);
        assert_eq!(retry_after(Some("Wed, 21 Oct 2015 07:28:00 GMT")), 30);
        assert_eq!(retry_after(None), 30);
    }

    #[test]
    fn the_endpoint_must_be_https_with_a_plain_host() {
        assert!(validate(&Options::default()).is_ok());
        assert!(validate(&Options {
            endpoint: "https://lookup.example/api".into(),
            ..Options::default()
        })
        .is_ok());
        assert!(validate(&Options {
            endpoint: "https://lookup.example:8443/api".into(),
            ..Options::default()
        })
        .is_ok());
        for bad in [
            "http://lookup.disclose.io/api/lookup",
            "lookup.disclose.io",
            "https://",
            "https:///api",
            "https://user@host/api",
            "https://ho st/api",
        ] {
            let options = Options {
                endpoint: bad.to_string(),
                ..Options::default()
            };
            assert!(validate(&options).is_err(), "{bad:?}");
        }
        assert!(validate(&Options {
            rate_limit: 0,
            ..Options::default()
        })
        .is_err());
    }
}
