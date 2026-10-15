//! [`CachingFetcher`]: the [`HttpCacheStore`] on webfold's fetch path. It wraps any
//! [`FetchBackend`] and serves GETs from the cache while they are fresh, revalidates stale
//! entries with their validators (`If-None-Match` / `If-Modified-Since`), and stores
//! cacheable responses. Responses that were redirected, carry `Set-Cookie`, are `no-store` /
//! `private`, or vary on `*` are never stored ([`cacheable_response_parts_policy`]).
//! A request that carries credentials (`Authorization`, `Proxy-Authorization`, `Cookie`)
//! bypasses the cache in both directions, so an authenticated response is never replayed
//! to a later caller without them. A request routed through a proxy ([`FetchOptions::proxy`])
//! bypasses the cache in both directions too: its response is the proxy's view of the URL,
//! so it is never stored for a direct caller, and a direct caller's stored response is never
//! served on the proxy route. `Vary` is matched against the headers actually sent, including
//! the `User-Agent` set through [`FetchOptions::user_agent`].

use std::io::Read as _;
use std::pin::Pin;
use std::sync::Arc;

use url::Url;

use super::{
    cacheable_response_parts_policy, cached_response_is_stale, merge_not_modified_headers,
    request_header_requires_validation, request_matches_vary, response_cache_policy,
    response_vary_header_names, unix_now_ms, validation_headers_from_headers,
    vary_headers_for_request, HttpCacheEntryMetadata, HttpCacheStore,
};
use crate::fetch::{FetchBackend, FetchOptions, FetchResponse};

/// Environment variable naming an HTTP cache directory. Commands without a
/// `--http-cache` flag, and the MCP servers, read it.
pub const HTTP_CACHE_ENV: &str = "WEBFOLD_HTTP_CACHE";

/// `inner` behind a [`CachingFetcher`] on `dir`, falling back to the directory in
/// [`HTTP_CACHE_ENV`]; `inner` unchanged when neither names a directory.
pub fn with_http_cache(inner: Arc<dyn FetchBackend>, dir: Option<String>) -> Arc<dyn FetchBackend> {
    let dir = dir
        .or_else(|| std::env::var(HTTP_CACHE_ENV).ok())
        .filter(|dir| !dir.trim().is_empty());
    match dir {
        Some(dir) => Arc::new(CachingFetcher::new(inner, HttpCacheStore::new(dir))),
        None => inner,
    }
}

/// A [`FetchBackend`] that answers from, and fills, an [`HttpCacheStore`].
pub struct CachingFetcher<B: FetchBackend + ?Sized> {
    inner: Arc<B>,
    store: HttpCacheStore,
}

impl<B: FetchBackend + ?Sized> CachingFetcher<B> {
    pub fn new(inner: Arc<B>, store: HttpCacheStore) -> Self {
        Self { inner, store }
    }

    async fn fetch_cached(
        &self,
        url: &str,
        options: &FetchOptions,
    ) -> Result<FetchResponse, String> {
        // With the cache disabled the request carries `no-cache` and nothing stored is read;
        // the response is still stored below. This holds on every route, the bypasses below
        // included.
        let disabled_options;
        let options = if options.cache_disabled {
            disabled_options = no_cache_request(options);
            &disabled_options
        } else {
            options
        };
        // A proxied request is answered by the proxy's route, not the origin's direct one, so
        // neither the stored direct response nor a stored proxied response may stand for it.
        if options.proxy.is_some()
            || sent_request_headers(options)
                .iter()
                .any(|(name, _)| is_credential_header(name))
        {
            return self.inner.fetch(url, options).await;
        }
        let request_headers = sent_request_headers(options);
        let key = HttpCacheStore::key_for_url(url);
        let force_validate = request_headers
            .iter()
            .any(|(name, value)| request_header_requires_validation(name, value));
        let read_allowed = crate::html_extract::algebra::cdp_cache_read_allowed(
            options.cache_disabled,
            false,
            false,
        );
        let cached = read_allowed
            .then(|| self.store.load_reader(&key).ok().flatten())
            .flatten()
            .filter(|entry| {
                entry.metadata.request_url == url
                    && request_matches_vary(&entry.metadata.vary_headers, &request_headers)
            });
        let Some(mut entry) = cached else {
            return self.fetch_and_store(url, options, &request_headers).await;
        };
        if !cached_response_is_stale(entry.metadata.expires_at_unix_ms, force_validate) {
            let body = read_body(&mut entry.body)?;
            let _ = self.store.touch_loaded_entry(&key, &entry.metadata);
            return Ok(response(
                entry.metadata.status,
                &entry.metadata.headers,
                body,
            ));
        }
        let validators = validation_headers_from_headers(&entry.metadata.headers);
        if validators.is_empty() {
            return self.fetch_and_store(url, options, &request_headers).await;
        }
        let mut conditional = options.clone();
        let mut headers = options.extra_headers.clone().unwrap_or_default();
        headers.extend(
            validators
                .into_iter()
                .map(|(name, value)| (name, String::from_utf8_lossy(&value).into_owned())),
        );
        conditional.extra_headers = Some(headers);
        let fetched = self.inner.fetch_with_metadata(url, &conditional).await?;
        if fetched.response.status != 304 {
            self.store_if_cacheable(
                url,
                &request_headers,
                &fetched.response,
                fetched.effective_url,
                options.cache_disabled,
            );
            return Ok(fetched.response);
        }
        // 304: the cached body stands; its headers and freshness are refreshed.
        let not_modified = header_bytes(&fetched.response.headers);
        let mut metadata = entry.metadata.clone();
        metadata.headers = merge_not_modified_headers(&metadata.headers, &not_modified);
        metadata.expires_at_unix_ms = response_cache_policy(&metadata.headers).expires_at_unix_ms;
        let _ = self.store.refresh_loaded_entry_metadata(&key, &metadata);
        let body = read_body(&mut entry.body)?;
        Ok(response(metadata.status, &metadata.headers, body))
    }

    async fn fetch_and_store(
        &self,
        url: &str,
        options: &FetchOptions,
        request_headers: &[(String, String)],
    ) -> Result<FetchResponse, String> {
        let fetched = self.inner.fetch_with_metadata(url, options).await?;
        self.store_if_cacheable(
            url,
            request_headers,
            &fetched.response,
            fetched.effective_url,
            options.cache_disabled,
        );
        Ok(fetched.response)
    }

    /// Best effort: a response that cannot be stored is still returned to the caller. The store
    /// decision is `cdp_cache_write_allowed`: with the cache disabled a response is still stored.
    /// A proxied or credentialed request is answered before this point (see `fetch`), so it is
    /// never stored here.
    fn store_if_cacheable(
        &self,
        url: &str,
        request_headers: &[(String, String)],
        response: &FetchResponse,
        effective_url: Option<String>,
        cache_disabled: bool,
    ) {
        let Ok(request_url) = Url::parse(url) else {
            return;
        };
        let final_url = effective_url
            .as_deref()
            .and_then(|effective| Url::parse(effective).ok())
            .unwrap_or_else(|| request_url.clone());
        let headers = header_bytes(&response.headers);
        let policy = cacheable_response_parts_policy(
            &request_url,
            &final_url,
            response.status,
            &headers,
            final_url != request_url,
        );
        if !crate::html_extract::algebra::cdp_cache_write_allowed(
            cache_disabled,
            false,
            false,
            policy.is_some(),
        ) {
            return;
        }
        let Some(policy) = policy else {
            return;
        };
        let Some(vary_names) = response_vary_header_names(&headers) else {
            return;
        };
        let metadata = HttpCacheEntryMetadata::new(
            url.to_string(),
            final_url.to_string(),
            response.status,
            headers,
            unix_now_ms(),
            policy.expires_at_unix_ms,
            vary_headers_for_request(&vary_names, request_headers),
        );
        let key = HttpCacheStore::key_for_url(url);
        let Ok(mut writer) = self.store.create_body_writer(&key) else {
            return;
        };
        if writer.write_all(&response.body).is_ok() && writer.finish(metadata).is_ok() {
            self.store.trim_to_max_bytes();
        }
    }
}

impl<B: FetchBackend + ?Sized> FetchBackend for CachingFetcher<B> {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        options: &'a FetchOptions,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        Box::pin(self.fetch_cached(url, options))
    }
}

/// `headers` with the `no-cache` request headers that `cdp_cache_request_headers` names for a
/// cache-disabled request: `Pragma` and `Cache-Control`, each only when absent. Applied to the
/// request itself, so the headers go out whether or not a cache store is configured.
pub fn cache_disabled_headers(mut headers: Vec<(String, String)>) -> Vec<(String, String)> {
    let has = |headers: &[(String, String)], name: &str| {
        headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
    };
    let bits = crate::html_extract::algebra::cdp_cache_request_headers(
        true,
        has(headers.as_slice(), "pragma"),
        has(headers.as_slice(), "cache-control"),
    );
    if bits & 1 != 0 {
        headers.push(("Pragma".to_string(), "no-cache".to_string()));
    }
    if bits & 2 != 0 {
        headers.push(("Cache-Control".to_string(), "no-cache".to_string()));
    }
    headers
}

/// `options` with the cache-disabled request headers (`cache_disabled_headers`).
fn no_cache_request(options: &FetchOptions) -> FetchOptions {
    let mut out = options.clone();
    out.extra_headers = Some(cache_disabled_headers(
        options.extra_headers.clone().unwrap_or_default(),
    ));
    out
}

/// The caller-controlled request headers the backend sends: `extra_headers` plus the
/// `User-Agent` from `options.user_agent` unless an explicit header overrides it.
fn sent_request_headers(options: &FetchOptions) -> Vec<(String, String)> {
    let mut headers = options.extra_headers.clone().unwrap_or_default();
    if let Some(agent) = &options.user_agent {
        if !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("user-agent"))
        {
            headers.push(("User-Agent".to_string(), agent.clone()));
        }
    }
    headers
}

fn is_credential_header(name: &str) -> bool {
    ["authorization", "proxy-authorization", "cookie", "cookie2"]
        .iter()
        .any(|credential| name.eq_ignore_ascii_case(credential))
}

fn header_bytes(headers: &[(String, String)]) -> Vec<(String, Vec<u8>)> {
    headers
        .iter()
        .map(|(name, value)| (name.clone(), value.clone().into_bytes()))
        .collect()
}

fn response(status: u16, headers: &[(String, Vec<u8>)], body: Vec<u8>) -> FetchResponse {
    FetchResponse {
        status,
        headers: headers
            .iter()
            .map(|(name, value)| (name.clone(), String::from_utf8_lossy(value).into_owned()))
            .collect(),
        body,
    }
}

fn read_body(body: &mut impl std::io::Read) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    body.read_to_end(&mut out)
        .map_err(|e| format!("HTTP cache body read: {e}"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Answers every URL with `headers` and a counter body; replies 304 to a request that
    /// carries `If-None-Match`. Records each request's extra headers.
    struct Origin {
        headers: Vec<(String, String)>,
        requests: Mutex<Vec<Vec<(String, String)>>>,
    }

    impl Origin {
        fn new(headers: &[(&str, &str)]) -> Arc<Self> {
            Arc::new(Self {
                headers: headers
                    .iter()
                    .map(|(n, v)| (n.to_string(), v.to_string()))
                    .collect(),
                requests: Mutex::new(Vec::new()),
            })
        }

        fn hits(&self) -> usize {
            self.requests.lock().unwrap().len()
        }
    }

    impl FetchBackend for Origin {
        fn fetch<'a>(
            &'a self,
            _url: &'a str,
            options: &'a FetchOptions,
        ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>>
        {
            Box::pin(async move {
                let sent = options.extra_headers.clone().unwrap_or_default();
                let conditional = sent
                    .iter()
                    .any(|(name, _)| name.eq_ignore_ascii_case("if-none-match"));
                let mut requests = self.requests.lock().unwrap();
                requests.push(sent);
                Ok(FetchResponse {
                    status: if conditional { 304 } else { 200 },
                    headers: self.headers.clone(),
                    body: if conditional {
                        Vec::new()
                    } else {
                        format!("body {}", requests.len()).into_bytes()
                    },
                })
            })
        }
    }

    fn store(name: &str) -> HttpCacheStore {
        let dir = std::env::temp_dir().join(format!(
            "webfold-http-cache-{name}-{}-{}",
            std::process::id(),
            unix_now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        HttpCacheStore::new(dir)
    }

    const URL: &str = "https://cache.test/page";

    #[tokio::test]
    async fn fresh_entries_are_served_without_a_request() {
        let origin = Origin::new(&[("Cache-Control", "max-age=600")]);
        let fetcher = CachingFetcher::new(origin.clone(), store("fresh"));
        let first = fetcher.fetch(URL, &FetchOptions::default()).await.unwrap();
        let second = fetcher.fetch(URL, &FetchOptions::default()).await.unwrap();
        assert_eq!(origin.hits(), 1);
        assert_eq!(first.body, b"body 1");
        assert_eq!(second.body, b"body 1");
        assert_eq!(second.status, 200);
    }

    #[tokio::test]
    async fn cache_disabled_bypasses_the_stored_response_and_still_stores() {
        let origin = Origin::new(&[("Cache-Control", "max-age=600")]);
        let fetcher = CachingFetcher::new(origin.clone(), store("disabled"));
        fetcher.fetch(URL, &FetchOptions::default()).await.unwrap();
        let off = FetchOptions {
            cache_disabled: true,
            ..Default::default()
        };
        let bypassed = fetcher.fetch(URL, &off).await.unwrap();
        assert_eq!(origin.hits(), 2, "a disabled cache goes to the network");
        assert_eq!(bypassed.body, b"body 2");
        let sent = origin.requests.lock().unwrap()[1].clone();
        assert!(sent.contains(&("Pragma".to_string(), "no-cache".to_string())));
        assert!(sent.contains(&("Cache-Control".to_string(), "no-cache".to_string())));
        // The disabled response was still stored: an enabled request is served from it.
        let after = fetcher.fetch(URL, &FetchOptions::default()).await.unwrap();
        assert_eq!(origin.hits(), 2, "the disabled response was stored");
        assert_eq!(after.body, b"body 2");
    }

    #[tokio::test]
    async fn stale_entries_revalidate_and_a_304_serves_the_cached_body() {
        let origin = Origin::new(&[("Cache-Control", "max-age=0"), ("ETag", "\"v1\"")]);
        let fetcher = CachingFetcher::new(origin.clone(), store("revalidate"));
        fetcher.fetch(URL, &FetchOptions::default()).await.unwrap();
        let second = fetcher.fetch(URL, &FetchOptions::default()).await.unwrap();
        assert_eq!(origin.hits(), 2);
        let sent = origin.requests.lock().unwrap()[1].clone();
        assert!(sent.contains(&("If-None-Match".to_string(), "\"v1\"".to_string())));
        assert_eq!(second.status, 200);
        assert_eq!(second.body, b"body 1");
    }

    #[tokio::test]
    async fn uncacheable_responses_are_not_stored() {
        for headers in [
            [("Cache-Control", "no-store, max-age=600")],
            [("Set-Cookie", "session=1")],
        ] {
            let origin = Origin::new(&headers);
            let fetcher = CachingFetcher::new(origin.clone(), store("uncacheable"));
            fetcher.fetch(URL, &FetchOptions::default()).await.unwrap();
            let second = fetcher.fetch(URL, &FetchOptions::default()).await.unwrap();
            assert_eq!(origin.hits(), 2, "{headers:?}");
            assert_eq!(second.body, b"body 2");
        }
    }

    #[tokio::test]
    async fn vary_on_user_agent_uses_the_configured_agent() {
        let origin = Origin::new(&[("Cache-Control", "max-age=600"), ("Vary", "User-Agent")]);
        let fetcher = CachingFetcher::new(origin.clone(), store("vary-ua"));
        let agent = |name: &str| FetchOptions {
            user_agent: Some(name.to_string()),
            ..FetchOptions::default()
        };
        assert_eq!(
            fetcher.fetch(URL, &agent("a")).await.unwrap().body,
            b"body 1"
        );
        assert_eq!(
            fetcher.fetch(URL, &agent("b")).await.unwrap().body,
            b"body 2"
        );
        // The second variant replaced the first under the same key; it is served to `b`.
        assert_eq!(
            fetcher.fetch(URL, &agent("b")).await.unwrap().body,
            b"body 2"
        );
        assert_eq!(origin.hits(), 2);
    }

    #[tokio::test]
    async fn credentialed_requests_bypass_the_cache() {
        let origin = Origin::new(&[("Cache-Control", "public, max-age=600")]);
        let fetcher = CachingFetcher::new(origin.clone(), store("credentials"));
        let authed = FetchOptions {
            extra_headers: Some(vec![("Authorization".into(), "Bearer t".into())]),
            ..FetchOptions::default()
        };
        assert_eq!(fetcher.fetch(URL, &authed).await.unwrap().body, b"body 1");
        // Not stored: an anonymous caller goes to the origin.
        assert_eq!(
            fetcher
                .fetch(URL, &FetchOptions::default())
                .await
                .unwrap()
                .body,
            b"body 2"
        );
        // And a stored anonymous entry is not served to a credentialed caller.
        assert_eq!(fetcher.fetch(URL, &authed).await.unwrap().body, b"body 3");
        assert_eq!(origin.hits(), 3);
    }

    #[tokio::test]
    async fn cache_disabled_sends_no_cache_on_the_credentialed_and_proxied_bypasses() {
        let origin = Origin::new(&[("Cache-Control", "max-age=600")]);
        let fetcher = CachingFetcher::new(origin.clone(), store("disabled-bypass"));
        let credentialed = FetchOptions {
            cache_disabled: true,
            extra_headers: Some(vec![("Authorization".into(), "Bearer t".into())]),
            ..FetchOptions::default()
        };
        let proxied = FetchOptions {
            cache_disabled: true,
            proxy: Some("http://proxy.test:3128".to_string()),
            ..FetchOptions::default()
        };
        fetcher.fetch(URL, &credentialed).await.unwrap();
        fetcher.fetch(URL, &proxied).await.unwrap();
        let requests = origin.requests.lock().unwrap().clone();
        assert_eq!(requests.len(), 2);
        for sent in requests {
            assert!(
                sent.contains(&("Pragma".to_string(), "no-cache".to_string())),
                "{sent:?}"
            );
            assert!(
                sent.contains(&("Cache-Control".to_string(), "no-cache".to_string())),
                "{sent:?}"
            );
        }
    }

    /// Answers each request by its route: a direct request gets `direct`, a proxied one gets
    /// `proxied`. Records the route of every request it sees.
    struct RouteOrigin {
        direct: FetchResponse,
        proxied: FetchResponse,
        routes: Mutex<Vec<Option<String>>>,
    }

    impl FetchBackend for RouteOrigin {
        fn fetch<'a>(
            &'a self,
            _url: &'a str,
            options: &'a FetchOptions,
        ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>>
        {
            Box::pin(async move {
                self.routes.lock().unwrap().push(options.proxy.clone());
                Ok(match &options.proxy {
                    Some(_) => self.proxied.clone(),
                    None => self.direct.clone(),
                })
            })
        }
    }

    #[tokio::test]
    async fn a_proxied_request_never_reuses_a_stored_direct_response() {
        // A cacheable direct robots.txt (200, `Disallow: /`) is stored first. The proxied
        // request for the same URL must reach the proxy, not that stored entry.
        let origin = Arc::new(RouteOrigin {
            direct: FetchResponse {
                status: 200,
                headers: vec![("Cache-Control".into(), "max-age=600".into())],
                body: b"User-agent: *\nDisallow: /\n".to_vec(),
            },
            proxied: FetchResponse {
                status: 503,
                headers: vec![],
                body: b"maintenance".to_vec(),
            },
            routes: Mutex::new(Vec::new()),
        });
        let fetcher = CachingFetcher::new(origin.clone(), store("route-bypass"));
        let url = "https://route.test/robots.txt";
        let direct = fetcher.fetch(url, &FetchOptions::default()).await.unwrap();
        assert_eq!(direct.status, 200);
        // The direct entry is stored: a second direct request is served from the cache.
        fetcher.fetch(url, &FetchOptions::default()).await.unwrap();
        assert_eq!(
            origin.routes.lock().unwrap().len(),
            1,
            "the direct entry was not stored"
        );
        let proxy = "http://proxy.test:3128";
        let proxied = fetcher
            .fetch(
                url,
                &FetchOptions {
                    proxy: Some(proxy.to_string()),
                    ..FetchOptions::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            proxied.status, 503,
            "the proxy's own answer, not the stored direct 200"
        );
        assert_eq!(proxied.body, b"maintenance");
        assert_eq!(
            *origin.routes.lock().unwrap(),
            vec![None, Some(proxy.to_string())]
        );
    }

    #[tokio::test]
    async fn with_http_cache_wraps_only_when_given_a_directory() {
        let origin = Origin::new(&[("Cache-Control", "max-age=600")]);
        let dir = std::env::temp_dir().join(format!(
            "webfold-http-cache-helper-{}-{}",
            std::process::id(),
            unix_now_ms()
        ));
        let cached = with_http_cache(origin.clone(), Some(dir.display().to_string()));
        cached.fetch(URL, &FetchOptions::default()).await.unwrap();
        cached.fetch(URL, &FetchOptions::default()).await.unwrap();
        assert_eq!(origin.hits(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod cache_disabled_header_tests {
    use super::cache_disabled_headers;

    fn named(headers: &[(String, String)], name: &str) -> Vec<String> {
        headers
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
            .collect()
    }

    #[test]
    fn no_cache_headers_are_added_when_absent_and_only_once() {
        let out = cache_disabled_headers(Vec::new());
        assert_eq!(named(&out, "Pragma"), ["no-cache"]);
        assert_eq!(named(&out, "Cache-Control"), ["no-cache"]);
        let again = cache_disabled_headers(out.clone());
        assert_eq!(again, out, "applying the decision twice adds nothing");
    }

    #[test]
    fn an_existing_header_is_kept_and_only_the_missing_one_is_added() {
        let out =
            cache_disabled_headers(vec![("cache-control".to_string(), "max-age=0".to_string())]);
        assert_eq!(named(&out, "Pragma"), ["no-cache"]);
        assert_eq!(named(&out, "cache-control"), ["max-age=0"]);
        assert_eq!(out.len(), 2);
    }
}
