//! The one request this program makes, behind a trait so tests never touch the network.
//!
//! The production client is `ureq` over rustls: the API's certificate is always verified against
//! the webpki root store, `http:` is refused by the client itself, and redirects are never
//! followed, so a domain can only ever reach the endpoint it was pointed at. The client carries
//! no `json` feature: the body is read as text here and parsed by wirefold (`crate::term`).

use std::fmt;
use std::io::Read;
use std::time::Duration;

/// Most of an answer body that is read: a lookup answer is a few kilobytes.
const MAX_BODY: u64 = 1 << 20;

/// A `POST` of a JSON body with fixed headers.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub endpoint: &'a str,
    pub body: &'a str,
    pub headers: &'a [Header],
    pub timeout: Duration,
}

/// One request header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub name: &'static str,
    pub value: String,
}

/// What came back: the status, the `Retry-After` header when sent, and the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub retry_after: Option<String>,
    pub body: String,
}

/// Why no answer came back: the client's own reason (a name that did not resolve, a connection
/// that was refused, a read that timed out, a certificate that did not verify). Not retried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure(String);

impl Failure {
    pub fn new(reason: impl Into<String>) -> Self {
        Self(reason.into())
    }

    pub fn reason(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "no answer: {}", self.0)
    }
}

/// Sends one request and returns what came back. A non-2xx status is still a `Response`.
pub trait Transport {
    fn post_json(&mut self, request: &Request<'_>) -> Result<Response, Failure>;
}

/// The client: `ureq` with certificate verification on, `https:` only and redirects off.
pub struct Http {
    agent: ureq::Agent,
}

impl Http {
    pub fn new(timeout: Duration) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout(timeout)
            .https_only(true)
            .redirects(0)
            .build();
        Self { agent }
    }
}

impl Transport for Http {
    fn post_json(&mut self, request: &Request<'_>) -> Result<Response, Failure> {
        // ureq adds `Host`, and nothing else once `User-Agent` and `Accept` are set here.
        let mut call = self.agent.post(request.endpoint);
        for header in request.headers {
            call = call.set(header.name, &header.value);
        }
        match call.send_string(request.body) {
            Ok(response) => Ok(read_body(response)),
            // A 4xx or 5xx still carries a status and maybe a Retry-After: it is an answer.
            Err(ureq::Error::Status(_, response)) => Ok(read_body(response)),
            Err(ureq::Error::Transport(t)) => Err(Failure::new(t.to_string())),
        }
    }
}

fn read_body(response: ureq::Response) -> Response {
    let status = response.status();
    let retry_after = response.header("Retry-After").map(str::to_string);
    let mut body = String::new();
    let _ = response
        .into_reader()
        .take(MAX_BODY)
        .read_to_string(&mut body);
    Response {
        status,
        retry_after,
        body,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_says_what_happened_without_hiding_it() {
        let e = Failure::new("invalid peer certificate: UnknownIssuer");
        assert_eq!(
            e.to_string(),
            "no answer: invalid peer certificate: UnknownIssuer"
        );
        assert_eq!(e.reason(), "invalid peer certificate: UnknownIssuer");
        let e = Failure::new("https://lookup.disclose.io/api/lookup: timed out reading response");
        assert_eq!(
            e.to_string(),
            "no answer: https://lookup.disclose.io/api/lookup: timed out reading response"
        );
    }

    #[test]
    fn a_client_is_built_with_the_timeout() {
        // The agent's settings (https only, zero redirects, verified TLS) are set in `Http::new`
        // and nothing here can switch them off from the outside.
        let _http = Http::new(Duration::from_secs(30));
    }
}
