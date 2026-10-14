//! [`CachingFetcher`]: the [`HttpCacheStore`] on webfold's fetch path. It wraps any
//! [`FetchBackend`] and serves GETs from the cache while they are fresh, revalidates stale
//! entries with their validators (`If-None-Match` / `If-Modified-Since`), and stores
//! cacheable responses. Responses that were redirected, carry `Set-Cookie`, are `no-store` /
//! `private`, or vary on `*` are never stored ([`cacheable_response_parts_policy`]).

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
        let key = HttpCacheStore::key_for_url(url);
        let request_headers = options.extra_headers.clone().unwrap_or_default();
        let force_validate = request_headers
            .iter()
            .any(|(name, value)| request_header_requires_validation(name, value));
        let cached = self.store.load_reader(&key).ok().flatten().filter(|entry| {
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
        let mut headers = request_headers.clone();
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
        );
        Ok(fetched.response)
    }

    /// Best effort: a response that cannot be stored is still returned to the caller.
    fn store_if_cacheable(
        &self,
        url: &str,
        request_headers: &[(String, String)],
        response: &FetchResponse,
        effective_url: Option<String>,
    ) {
        let Ok(request_url) = Url::parse(url) else {
            return;
        };
        let final_url = effective_url
            .as_deref()
            .and_then(|effective| Url::parse(effective).ok())
            .unwrap_or_else(|| request_url.clone());
        let headers = header_bytes(&response.headers);
        let Some(policy) = cacheable_response_parts_policy(
            &request_url,
            &final_url,
            response.status,
            &headers,
            final_url != request_url,
        ) else {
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
}
