// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Directory-backed HTTP cache: cache-control freshness policy, `Vary` matching,
//! `ETag` / `Last-Modified` revalidation, streaming on-disk entries with path
//! safety, and size-quota eviction.
//!
//! Ported from moli's `moli-http-cache` crate. [`CachingFetcher`] puts it on the fetch
//! path: it wraps any `FetchBackend`. The `webfold index` commands take
//! `--http-cache <dir>`; `news-crawl` and both MCP servers read the `WEBFOLD_HTTP_CACHE` directory
//! ([`with_http_cache`]). The on-disk format follows moli's
//! version-4 layout (`<key>.entry/meta.json` plus `body.<unique>.bin`).
//!
//! Cache writes are best-effort and do not request filesystem durability.
//! Metadata is renamed last, so an unpublished body is never readable.
//!
//! Gated behind the `native` feature because the store uses `serde`, which is an
//! optional dependency of this crate.

mod date;
mod eviction;
mod fetcher;
mod fields;
mod metadata;
mod path_safety;
mod policy;
mod revalidation;
mod store;
mod time;
mod vary;
mod writer;

pub use self::{
    fetcher::{cache_disabled_headers, with_http_cache, CachingFetcher, HTTP_CACHE_ENV},
    metadata::{HttpCacheEntryMetadata, HttpCacheVaryHeader},
    policy::{
        cache_expires_at_unix_ms, cacheable_response_parts_policy,
        cached_response_is_fresh_immutable, cached_response_is_stale,
        request_cache_control_requires_validation, request_header_requires_validation,
        request_pragma_requires_validation, response_cache_policy, unix_now_ms,
        HttpCacheResponsePolicy,
    },
    revalidation::{merge_not_modified_headers, validation_headers_from_headers},
    store::{HttpCacheEntryInfo, HttpCacheStats, HttpCacheStore, HttpCachedEntryReader},
    vary::{request_matches_vary, response_vary_header_names, vary_headers_for_request},
    writer::HttpCacheBodyWriter,
};

#[cfg(test)]
pub use self::store::HttpCachedEntry;

#[cfg(test)]
mod tests;
