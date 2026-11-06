//! ETag-aware response caching hook for the arXiv client.
//!
//! The client asks the cache for the body and ETag stored under a URL. If there is one, it sends
//! `If-None-Match`, and a `304` answer reuses the stored body. A `200` with an `ETag` replaces
//! the entry. The decision logic is pure, so the harness tests it directly.

use std::collections::HashMap;
use std::sync::Mutex;

/// A stored response body with the validator it came with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedBody {
    pub etag: String,
    pub body: Vec<u8>,
}

/// Storage behind the conditional-request logic. Implementations decide eviction and persistence.
pub trait ResponseCache: Send + Sync {
    fn get(&self, url: &str) -> Option<CachedBody>;
    fn put(&self, url: &str, entry: CachedBody);
}

/// In-process cache with no eviction. Suitable for one CLI run or a long-lived server process.
#[derive(Debug, Default)]
pub struct MemoryCache {
    inner: Mutex<HashMap<String, CachedBody>>,
}

impl ResponseCache for MemoryCache {
    fn get(&self, url: &str) -> Option<CachedBody> {
        match self.inner.lock() {
            Ok(m) => m.get(url).cloned(),
            Err(_) => None,
        }
    }

    fn put(&self, url: &str, entry: CachedBody) {
        if let Ok(mut m) = self.inner.lock() {
            m.insert(url.to_owned(), entry);
        }
    }
}

/// Request headers for a conditional GET: `If-None-Match` when a validator is stored.
#[must_use]
pub fn conditional_headers(cached: Option<&CachedBody>) -> Vec<(String, String)> {
    match cached {
        Some(c) if !c.etag.is_empty() => vec![("If-None-Match".to_owned(), c.etag.clone())],
        _ => Vec::new(),
    }
}

/// What a response means for the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// A fresh body. `etag` is set when it should be stored for revalidation.
    Fresh { body: Vec<u8>, etag: Option<String> },
    /// `304 Not Modified`: the stored body, unchanged.
    Revalidated { body: Vec<u8> },
}

/// Interprets a response.
///
/// `200..=299` is fresh. `304` reuses `cached` and is an error when nothing is cached (the
/// request never sent a validator, so the answer is unexpected). Anything else is `Err(status)`.
///
/// # Errors
///
/// The HTTP status, when it is not a usable answer.
pub fn interpret(
    status: u16,
    headers: &[(String, String)],
    body: Vec<u8>,
    cached: Option<CachedBody>,
) -> Result<Outcome, u16> {
    match status {
        200..=299 => {
            let etag = headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("etag"))
                .map(|(_, v)| v.trim().to_owned())
                .filter(|v| !v.is_empty());
            Ok(Outcome::Fresh { body, etag })
        }
        304 => match cached {
            Some(c) => Ok(Outcome::Revalidated { body: c.body }),
            None => Err(304),
        },
        other => Err(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hdr(k: &str, v: &str) -> Vec<(String, String)> {
        vec![(k.to_owned(), v.to_owned())]
    }

    #[test]
    fn no_validator_means_no_conditional_header() {
        assert!(conditional_headers(None).is_empty());
        let empty = CachedBody {
            etag: String::new(),
            body: vec![1],
        };
        assert!(conditional_headers(Some(&empty)).is_empty());
    }

    #[test]
    fn stored_etag_becomes_if_none_match() {
        let c = CachedBody {
            etag: "\"v7\"".into(),
            body: vec![],
        };
        assert_eq!(
            conditional_headers(Some(&c)),
            vec![("If-None-Match".to_owned(), "\"v7\"".to_owned())]
        );
    }

    #[test]
    fn ok_with_etag_is_fresh_and_storable() {
        let out = interpret(200, &hdr("ETag", " \"abc\" "), b"body".to_vec(), None);
        assert_eq!(
            out,
            Ok(Outcome::Fresh {
                body: b"body".to_vec(),
                etag: Some("\"abc\"".into())
            })
        );
    }

    #[test]
    fn ok_without_etag_is_fresh_but_not_storable() {
        let out = interpret(200, &[], b"x".to_vec(), None);
        assert_eq!(
            out,
            Ok(Outcome::Fresh {
                body: b"x".to_vec(),
                etag: None
            })
        );
    }

    #[test]
    fn not_modified_reuses_the_cached_body() {
        let c = CachedBody {
            etag: "\"v1\"".into(),
            body: b"stored".to_vec(),
        };
        let out = interpret(304, &[], Vec::new(), Some(c));
        assert_eq!(
            out,
            Ok(Outcome::Revalidated {
                body: b"stored".to_vec()
            })
        );
    }

    #[test]
    fn not_modified_without_cache_is_an_error_not_an_empty_body() {
        assert_eq!(interpret(304, &[], Vec::new(), None), Err(304));
    }

    #[test]
    fn other_statuses_are_errors() {
        assert_eq!(interpret(404, &[], Vec::new(), None), Err(404));
        assert_eq!(interpret(429, &[], Vec::new(), None), Err(429));
        assert_eq!(interpret(503, &[], Vec::new(), None), Err(503));
    }

    #[test]
    fn memory_cache_round_trips() {
        let cache = MemoryCache::default();
        assert!(cache.get("u").is_none());
        cache.put(
            "u",
            CachedBody {
                etag: "e".into(),
                body: vec![9],
            },
        );
        assert_eq!(cache.get("u").map(|c| c.body), Some(vec![9]));
        cache.put(
            "u",
            CachedBody {
                etag: "f".into(),
                body: vec![8],
            },
        );
        assert_eq!(cache.get("u").map(|c| c.etag), Some("f".to_owned()));
    }
}
