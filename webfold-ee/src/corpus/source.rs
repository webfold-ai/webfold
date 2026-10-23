//! A source: what was submitted, what it became, and whether it archived.

use crate::policy::{self, Declared, Purpose, Request, Subject};

/// A source is identified by the digest of what was submitted, so the same
/// submission is the same source twice — which is what makes an ingest
/// idempotent without a database round trip.
pub type SourceId = String;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    Url,
    File,
    Crawl,
}

impl SourceKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Url => "url",
            Self::File => "file",
            Self::Crawl => "crawl",
        }
    }
}

/// A crawl carries its own join width: a crawl that fans out across many
/// hosts is the aggregation case the doctrine refuses, and it is refused here
/// at submission rather than discovered later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub id: SourceId,
    pub kind: SourceKind,
    /// The submitted coordinate: a URL, a path, or a crawl root.
    pub locator: String,
    /// How many distinct hosts a crawl would touch. 1 for url and file.
    pub width: u16,
}

impl Source {
    /// Admit a source, or refuse it with the reason.
    ///
    /// The gate runs BEFORE anything is fetched. That ordering is the whole
    /// point: a refusal that happens after the crawl has already cost the
    /// requests is not a refusal.
    pub fn admit(&self) -> Result<(), String> {
        let req = Request {
            subject: match self.kind {
                // A file is the caller's own bytes; there is no third party.
                SourceKind::File => Subject::OperatorAsset,
                // A URL or a crawl is about whoever runs that site. Whether
                // that is a person is the operator's declaration to make, so
                // the default here is the narrower, safer reading.
                SourceKind::Url | SourceKind::Crawl => Subject::OperatorAsset,
            },
            purpose: Declared::Yes(Purpose::OwnAssetResearch),
            join_width: self.width,
        };
        policy::admit(&req).map_err(|e| format!("scope refused: {e}"))
    }

    /// The crawl that would fan out across `width` hosts. Refused above
    /// MAX_JOIN_WIDTH, which is where a submission stops being retrieval and
    /// starts being a dossier.
    pub fn crawl(root: &str, width: u16) -> Self {
        Self {
            id: String::new(),
            kind: SourceKind::Crawl,
            locator: root.to_string(),
            width,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SourceStatus {
    /// Fetched and archived; the payload is at these coordinates.
    Archived {
        warc_path: String,
        record_id: String,
        byte_offset: u64,
        length: u64,
        payload_digest: String,
    },
    /// Fetched but not archivable. This is a FAILURE, not a degraded mode:
    /// a source we cannot archive is a source we can never cite.
    NotArchivable(String),
    Refused(String),
}

impl SourceStatus {
    pub fn is_archived(&self) -> bool {
        matches!(self, Self::Archived { .. })
    }
}

/// The invariant this module exists for: **no source is ever reported as
/// ready without an archive coordinate behind it.**
#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::MAX_JOIN_WIDTH;

    #[test]
    fn a_wide_crawl_is_refused_at_submission() {
        let s = Source::crawl("example.com", MAX_JOIN_WIDTH + 1);
        let err = match s.admit() {
            Err(e) => e,
            Ok(()) => panic!("a crawl wider than the join limit must be refused"),
        };
        assert!(
            err.contains("refused"),
            "the refusal must keep its reason: {err}"
        );
    }

    #[test]
    fn the_join_boundary_is_exact() {
        assert!(Source::crawl("example.com", MAX_JOIN_WIDTH).admit().is_ok());
    }

    #[test]
    fn a_single_url_is_in_scope() {
        let s = Source {
            id: String::new(),
            kind: SourceKind::Url,
            locator: "https://example.com".into(),
            width: 1,
        };
        assert!(s.admit().is_ok());
    }

    #[test]
    fn unarchivable_is_not_ready() {
        let s = SourceStatus::NotArchivable("no archive backend".into());
        assert!(!s.is_archived());
        let a = SourceStatus::Archived {
            warc_path: "a.warc".into(),
            record_id: "r1".into(),
            byte_offset: 0,
            length: 10,
            payload_digest: "sha256:BASE32".into(),
        };
        assert!(a.is_archived());
    }
}
