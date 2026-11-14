//! Workers Fetch adapter. Only an operator-configured HTTPS origin is reachable.
use futures_util::{
    future::{select, Either},
    pin_mut, StreamExt,
};
use std::{pin::Pin, time::Duration};
use webfold::fetch::{FetchBackend, FetchOptions, FetchResponse};
use worker::{Fetch, Headers, Method, Request, RequestInit, RequestRedirect, Url};

const MAX_BODY: usize = 512 * 1024;

pub struct WorkersFetch {
    origin: String,
}

pub fn same_origin(url: &Url, origin: &str) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.origin().ascii_serialization() == origin
}

impl WorkersFetch {
    pub fn new(origin: &str) -> Result<Self, String> {
        let parsed = Url::parse(origin).map_err(|e| e.to_string())?;
        if !same_origin(&parsed, origin) {
            return Err(
                "FETCH_ORIGIN must be a canonical HTTPS origin without credentials or path".into(),
            );
        }
        Ok(Self {
            origin: origin.into(),
        })
    }

    async fn acquire(&self, url: &str, options: &FetchOptions) -> Result<FetchResponse, String> {
        if options.proxy.is_some() || options.rate_limit_ms != 0 || options.cache_disabled {
            return Err(
                "proxy, per-origin rate limiting and cache bypass require a host backend".into(),
            );
        }
        let mut current = Url::parse(url).map_err(|e| e.to_string())?;
        if let Some(scope) = options.effective_url.as_ref() {
            if !same_origin(&Url::parse(scope).map_err(|e| e.to_string())?, &self.origin) {
                return Err("credential scope is outside FETCH_ORIGIN".into());
            }
        }
        for hop in 0..=options.max_redirects.min(5) {
            if !same_origin(&current, &self.origin) {
                return Err("destination is outside FETCH_ORIGIN".into());
            }
            current.set_fragment(None);
            let headers = Headers::new();
            if let Some(ua) = options.user_agent.as_ref() {
                headers.set("User-Agent", ua).map_err(|e| e.to_string())?;
            }
            for (name, value) in options.extra_headers.iter().flatten() {
                if matches!(
                    name.to_ascii_lowercase().as_str(),
                    "host" | "connection" | "transfer-encoding"
                ) {
                    return Err("transport-controlled header refused".into());
                }
                headers.set(name, value).map_err(|e| e.to_string())?;
            }
            let mut init = RequestInit::new();
            init.with_method(Method::Get)
                .with_redirect(RequestRedirect::Manual)
                .with_headers(headers);
            let request =
                Request::new_with_init(current.as_str(), &init).map_err(|e| e.to_string())?;
            let mut response = Fetch::Request(request)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            let status = response.status_code();
            if options.follow_redirects && matches!(status, 301 | 302 | 303 | 307 | 308) {
                if hop == options.max_redirects.min(5) {
                    return Err("redirect limit exceeded".into());
                }
                let location = response
                    .headers()
                    .get("location")
                    .map_err(|e| e.to_string())?
                    .ok_or("redirect has no Location")?;
                current = current.join(&location).map_err(|e| e.to_string())?;
                continue;
            }
            let headers = response.headers().entries().collect();
            let mut body = Vec::new();
            if !matches!(status, 204 | 205 | 304) {
                let mut stream = response.stream().map_err(|e| e.to_string())?;
                while let Some(chunk) = stream.next().await {
                    let chunk = chunk.map_err(|e| e.to_string())?;
                    if body.len().saturating_add(chunk.len()) > MAX_BODY {
                        return Err("response exceeds 512 KiB".into());
                    }
                    body.extend_from_slice(&chunk);
                }
            }
            return Ok(FetchResponse {
                status,
                headers,
                body,
            });
        }
        Err("redirect limit exceeded".into())
    }
}

impl FetchBackend for WorkersFetch {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        options: &'a FetchOptions,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(worker::send::SendFuture::new(async move {
            let acquisition = self.acquire(url, options);
            let timeout = worker::Delay::from(Duration::from_millis(if options.timeout_ms == 0 {
                20_000
            } else {
                options.timeout_ms.min(60_000)
            }));
            pin_mut!(acquisition, timeout);
            match select(acquisition, timeout).await {
                Either::Left((result, _)) => result,
                Either::Right(_) => Err("Workers acquisition deadline exceeded".into()),
            }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn origin_guard_refuses_cross_origin_downgrade_and_credentials() {
        let origin = "https://fixture.invalid";
        assert!(same_origin(
            &Url::parse("https://fixture.invalid/page").unwrap(),
            origin
        ));
        for url in [
            "http://fixture.invalid",
            "https://other.invalid",
            "https://user@fixture.invalid",
            "https://fixture.invalid.evil/",
        ] {
            assert!(!same_origin(&Url::parse(url).unwrap(), origin));
        }
        assert!(WorkersFetch::new("https://fixture.invalid/path").is_err());
    }
}
