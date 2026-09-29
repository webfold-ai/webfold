//! L3 conversion wiring — calls `superdocuments`'s public conversion + graph APIs
//! (`SPEC.md` §3.4, PLAN.md M0.3). `webfold-view` does not reimplement HTML-to-
//! structure conversion or the `DocumentGraph` provenance model; it calls
//! `superdocuments::document`/`superdocuments::graph`, external crates at a pinned
//! revision (`AGENTS.md` §8).
//!
//! On the two-superdocuments-instances note (see `Cargo.toml`'s dependency
//! comment): `webfold::document::convert_bytes` (used by M0.2's `webfold` pin) and
//! this module's direct `superdocuments` pin resolve to different commits. That is
//! safe here specifically because [`convert`] never receives a value produced by
//! `webfold`'s own superdocuments instance — it takes raw `&[u8]` and an extension
//! string (both plain, non-foreign types) and drives this crate's own pinned
//! `superdocuments::document::convert_bytes` end to end. No `superdocuments` type
//! from one pinned commit is ever passed into a function expecting the other.

pub use superdocuments::graph::{DocumentGraph, Region, RegionKind, Source};

/// The `superdocuments` git revision this crate is pinned to (mirrors
/// `Cargo.toml`'s `rev = "..."`). Threaded into the `Source::Native.model` label so
/// a `DocumentGraph` region's provenance names the exact conversion revision that
/// produced it.
pub const SUPERDOCUMENTS_PINNED_REV: &str = "38ff1bedb05e5abc512f3aa63048ddde90b26799";

/// Errors from L3 conversion.
#[derive(Debug)]
pub enum ConvertError {
    /// `superdocuments::document::convert_bytes` rejected the input (unsupported
    /// extension, malformed bytes for the claimed format).
    Convert(String),
}

impl std::fmt::Display for ConvertError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Convert(e) => write!(f, "superdocuments conversion failed: {e}"),
        }
    }
}

impl std::error::Error for ConvertError {}

/// A converted document: the Markdown projection `superdocuments::document`
/// produced, plus the structured `DocumentGraph` built over it.
pub struct Converted {
    pub markdown: String,
    pub graph: DocumentGraph,
}

/// Convert `data` (of `extension`'s format) via `superdocuments::document::convert_bytes`,
/// then build a `DocumentGraph` over the resulting Markdown.
///
/// `webfold-view` does not run its own HTML/DOCX/PDF parser here — `superdocuments`
/// owns both the Markdown conversion and the `DocumentGraph` provenance model
/// (`SPEC.md` §2.4). The `Source::Native.model` label records the exact pinned
/// revision that ran, per `AGENTS.md` §3's evidence-grade discipline: a downstream
/// consumer of the graph can always trace a region back to the conversion build
/// that produced it.
pub fn convert(extension: &str, data: &[u8]) -> Result<Converted, ConvertError> {
    let markdown =
        superdocuments::document::convert_bytes(extension, data).map_err(ConvertError::Convert)?;
    let graph = superdocuments::graph::from_native_markdown(
        &markdown,
        format!("webfold-view-convert@{SUPERDOCUMENTS_PINNED_REV}"),
    );
    Ok(Converted { markdown, graph })
}

/// Extract every region's provenance `Source` label, in document order (page order,
/// then per-page `reading_order`).
///
/// This is the "provenance passthrough" `TEST-PLAN.md`'s INTEGRATION oracle names:
/// every region's `Source` label the `DocumentGraph` carries MUST survive,
/// unmodified, into whatever `webfold-view` hands upward to the structured surface
/// (M0.4). A caller that wants to add presentation-layer fields (`SPEC.md`
/// `DocumentGraph` terminology) does so alongside this list, never by rebuilding it
/// and dropping labels.
pub fn provenance_labels(graph: &DocumentGraph) -> Vec<&'static str> {
    let mut regions: Vec<&Region> = graph
        .pages
        .iter()
        .flat_map(|page| page.regions.iter())
        .collect();
    regions.sort_by_key(|region| region.reading_order);
    regions.iter().map(|region| region.source.label()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE_HTML: &[u8] =
        b"<h1>Provenance Fixture</h1><p>First region.</p><p>Second region.</p>";

    #[test]
    fn convert_html_fixture_produces_a_non_empty_graph() {
        let converted = convert("html", FIXTURE_HTML).expect("convert fixture");
        assert!(!converted.markdown.is_empty());
        assert!(
            !converted.graph.pages.is_empty(),
            "expected at least one page in the DocumentGraph"
        );
        let total_regions: usize = converted.graph.pages.iter().map(|p| p.regions.len()).sum();
        assert!(total_regions > 0, "expected at least one region");
    }

    #[test]
    fn provenance_labels_survive_conversion_of_a_small_fixture() {
        let converted = convert("html", FIXTURE_HTML).expect("convert fixture");
        let expected_label = Source::Native {
            model: format!("webfold-view-convert@{SUPERDOCUMENTS_PINNED_REV}"),
        }
        .label();

        let labels = provenance_labels(&converted.graph);

        assert!(!labels.is_empty(), "provenance labels must not be dropped");
        assert!(
            labels.iter().all(|&label| label == expected_label),
            "every region's source label must survive unmodified, got: {labels:?}"
        );
    }

    #[test]
    fn convert_rejects_an_unsupported_extension() {
        let result = convert("not-a-real-format", b"whatever");
        assert!(
            result.is_err(),
            "an unsupported extension must not silently succeed"
        );
    }
}
