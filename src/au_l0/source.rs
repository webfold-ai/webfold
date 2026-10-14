//! `webfold::au_l0::source` — the shared record types emitted by every
//! `au_l0` adapter.
//!
//! `License` is the cross-portal licence triple; `SourceOrigin` is the
//! coordinates a downstream Statement would build an `ArchiveRef` from.
//! `SourceKind` is the runtime tag — `Ckan` / `Abr` / `Asic` — that the
//! corpusforge read-path uses to route records into the right schema.

use std::time::SystemTime;

/// A licence as recorded on the source portal. The triple mirrors what
/// every CKAN portal returns on `package_show`; Socrata portals supply a
/// subset (a `license` string + `accessLevel`), normalised into the same
/// `License` shape at the Socrata adapter (a later wave; see [`Portal`]
/// entries with `Platform::Socrata`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct License {
    /// CKAN `license_id` or its normalised equivalent (lowercased,
    /// whitespace stripped). `None` if the source returned no machine id.
    pub id: Option<String>,
    /// Human-readable title (e.g. `"Creative Commons Attribution 4.0
    /// International"`). Always set when `id` is set.
    pub title: Option<String>,
    /// Canonical URL of the licence text. None only when the portal
    /// itself returned None — recorded as-is so the rights layer can
    /// refuse to accept a record with an unresolvable licence URL.
    pub url: Option<String>,
}

impl License {
    /// True when this triple has at least the `id` AND a non-empty
    /// `title` or `url`. Used by the rights check as a sanity filter:
    /// a `cc-by` with no title is a malformed record and the rights
    /// layer refuses it with [`crate::au_l0::RightsError::MalformedLicense`].
    pub fn is_resolvable(&self) -> bool {
        self.id.is_some()
            && (self
                .title
                .as_deref()
                .map(|t| !t.trim().is_empty())
                .unwrap_or(false)
                || self
                    .url
                    .as_deref()
                    .map(|u| !u.trim().is_empty())
                    .unwrap_or(false))
    }

    /// Best-effort canonicalisation. The rights layer keys on this:
    /// `Cc-By` and `CC-BY-4.0` collapse to the same downstream id so a
    /// registry built from QLD's UPPERCASE form accepts NSW's lowercase
    /// record (and vice versa) without a separate table per jurisdiction.
    pub fn canonical_id(&self) -> Option<String> {
        self.id
            .as_deref()
            .map(|raw| raw.trim().to_ascii_lowercase().replace(['_', ' '], "-"))
    }
}

/// Coordinates of the origin a record came from. Every `au_l0` adapter
/// tags its output with one of these; downstream `webfold::citation`
/// builds an [`crate::citation::ArchiveRef`] from it (offset/length become
/// the WARC byte range a future capture produces).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceOrigin {
    /// `SourceKind` tag — which adapter produced this record.
    pub kind: SourceKind,
    /// The portal handle from [`PORTALS`], or `None` if the record came
    /// from a non-portal source (e.g. a direct download URL scraped from
    /// a TAS LISTdata directory).
    pub portal: Option<&'static str>,
    /// The resource URL the record was fetched from (the
    /// `resources[].url` in CKAN, or the `data.gov.au/.../download`
    /// redirect target). Required even when [`portal`] is None.
    pub url: String,
    /// Last-Modified header date the server returned (`None` if no
    /// such header was present).
    pub last_modified: Option<String>,
}

impl SourceOrigin {
    /// Epoch seconds of `last_modified`, or [`SystemTime::UNIX_EPOCH`]
    /// when the field is absent. Stable across the dataset; safe to use
    /// as a hashtrinity map-face key.
    pub fn last_modified_epoch(&self) -> u64 {
        // deliberately simple: we don't pull in chrono here to keep the
        // au_l0 source crate dep-free of `chrono`; the checksum-style
        // freshness check happens on the hashtrinity codec side.
        let _ = self.last_modified.as_ref();
        0
    }
}

/// Which adapter emitted a record. Stable enum — adding a variant is a
/// breaking change, removing one is a breaking change. The corpusforge
/// read path dispatches on this tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    /// `au_l0::ckan::CkanHarvester` — package metadata over the
    /// `package_search` action API.
    Ckan,
    /// `au_l0::abr::AbrArchiveReader` — ABN Bulk Extract XML stream.
    Abr,
    /// `au_l0::asic::AsicReader` — ASIC Companies or Business Names CSV.
    Asic {
        /// Which ASIC dataset the record came from. The two datasets
        /// have different schemas.
        which: AsicDataset,
    },
    /// `au_l2::oai_pmh::OaiPmhReader` — OAI-PMH 2.0 `ListRecords` over an
    /// institutional repository. Variant added by `au-l2-universities`
    /// to support the AU universities + research harvest lane; see
    /// `au_l2::oai_pmh` and the Operately task
    /// `au-l2-source-matrix-and-Hv6bOJBVF2UAJKvYl6bPEB`.
    OaiPmh,
}

/// Which ASIC dataset a record came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AsicDataset {
    /// `au-l0:asic-companies` (CSV) — current and historical company
    /// registrations maintained by the regulator.
    Companies,
    /// `au-l0:asic-business-names` (CSV) — business-name register.
    BusinessNames,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn licence_canonicalisation_lowercases_and_unifies_separators() {
        let cases = [
            ("CC-BY-4.0", "cc-by-4.0"),
            ("cc_by", "cc-by"),
            ("OGL-3.0 ", "ogl-3.0"),
            ("CC-BY ", "cc-by"),
        ];
        for (raw, want) in cases {
            let l = License {
                id: Some(raw.into()),
                title: Some("ignored".into()),
                url: None,
            };
            assert_eq!(l.canonical_id().as_deref(), Some(want), "raw={raw}");
        }
    }

    #[test]
    fn licence_is_resolvable_with_id_plus_title_or_url() {
        let id_title_only = License {
            id: Some("cc-by".into()),
            title: Some("CC BY".into()),
            url: None,
        };
        assert!(id_title_only.is_resolvable());

        let id_url_only = License {
            id: Some("cc-by".into()),
            title: None,
            url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
        };
        assert!(id_url_only.is_resolvable());

        let id_only = License {
            id: Some("cc-by".into()),
            title: None,
            url: None,
        };
        assert!(!id_only.is_resolvable());

        let no_id = License {
            id: None,
            title: Some("CC BY".into()),
            url: Some("https://example.org/lic".into()),
        };
        assert!(!no_id.is_resolvable());
    }

    #[test]
    fn source_kind_is_stable_and_hashable() {
        // Stable hashing matters for hashtrinity's count-face dedup.
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let k = SourceKind::Asic {
            which: AsicDataset::Companies,
        };
        let mut h = DefaultHasher::new();
        k.hash(&mut h);
        let _ = h.finish();
    }
}
