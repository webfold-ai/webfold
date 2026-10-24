//! L4 structured DOM surface — read/query over `superdocuments`'s `DocumentGraph`
//! (`SPEC.md` §1.2, §3.5; PLAN.md M0.4).
//!
//! **Limitation, stated per M0's task guidance:** this is NOT a new HTML parser and
//! NOT a CSS selector engine. `webfold-view`'s structured surface queries the
//! `DocumentGraph` `superdocuments` already built (M0.3); it does not re-derive
//! structure from raw markup, and [`Selector`] matches on `DocumentGraph` region
//! fields only (`RegionKind`, text content) — no combinators, no attribute
//! selectors, no CSS specificity. A real selector/query language over a render
//! tree is L1/L2 work (`PLAN.md` M2+), out of scope for M0.

use superdocuments::graph::Region;
pub use superdocuments::graph::{DocumentGraph, RegionKind};

/// A selector over `DocumentGraph` regions: match by [`RegionKind`], by a
/// text-contains filter, or both. See the module doc's stated limitation — this is
/// deliberately narrower than a CSS selector.
#[derive(Debug, Clone, Default)]
pub struct Selector {
    kind: Option<RegionKind>,
    text_contains: Option<String>,
}

impl Selector {
    /// Match regions of exactly this kind.
    pub fn kind(kind: RegionKind) -> Self {
        Self {
            kind: Some(kind),
            text_contains: None,
        }
    }

    /// Match regions whose text contains `needle`.
    pub fn text_contains(needle: impl Into<String>) -> Self {
        Self {
            kind: None,
            text_contains: Some(needle.into()),
        }
    }

    /// Narrow an existing selector to also require this kind.
    pub fn and_kind(mut self, kind: RegionKind) -> Self {
        self.kind = Some(kind);
        self
    }

    fn matches(&self, region: &Region) -> bool {
        if let Some(kind) = self.kind {
            if region.kind != kind {
                return false;
            }
        }
        if let Some(needle) = &self.text_contains {
            if !region.text().contains(needle.as_str()) {
                return false;
            }
        }
        true
    }
}

/// A read-only handle over one matched region — exactly what a host application
/// needs to read (`SPEC.md` §3.5, L4): kind, provenance source label, reading
/// order, and text. Never exposes `superdocuments`' internal region-building state.
pub struct StructuredNode<'g> {
    region: &'g Region,
}

impl<'g> StructuredNode<'g> {
    pub fn kind(&self) -> RegionKind {
        self.region.kind
    }

    /// Provenance source label (`"native"`, `"ocr"`, `"vlm"`, `"external"`) —
    /// passed through unmodified from the `DocumentGraph` (see `convert.rs`'s
    /// provenance-passthrough discipline, which this read path must not violate).
    pub fn source_label(&self) -> &'static str {
        self.region.source.label()
    }

    pub fn reading_order(&self) -> u32 {
        self.region.reading_order
    }

    pub fn text(&self) -> String {
        self.region.text()
    }
}

/// Query `graph` for regions matching `selector`, across all pages, sorted by
/// reading order.
///
/// A real, non-vacuous filter: node-query MUST narrow to only the regions
/// `selector` names, never return every region regardless of what was asked
/// (PLAN.md M0.4's named mutation targets exactly this).
pub fn query<'g>(graph: &'g DocumentGraph, selector: &Selector) -> Vec<StructuredNode<'g>> {
    let mut matches: Vec<StructuredNode<'g>> = graph
        .pages
        .iter()
        .flat_map(|page| page.regions.iter())
        .filter(|region| selector.matches(region))
        .map(|region| StructuredNode { region })
        .collect();
    matches.sort_by_key(StructuredNode::reading_order);
    matches
}

/// Total region count across every page — used by tests to assert a selector
/// actually narrowed the result set, not just that it returned something.
pub fn total_region_count(graph: &DocumentGraph) -> usize {
    graph.pages.iter().map(|page| page.regions.len()).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use superdocuments::graph::from_native_markdown;

    fn mixed_kind_graph() -> DocumentGraph {
        // `from_native_markdown`'s convention: the first non-empty line in a page
        // becomes a Title region, subsequent lines become Paragraph regions — a
        // real DocumentGraph builder path (M0.3), not a hand-rolled fixture.
        from_native_markdown(
            "<!-- page 1 -->\nHeading One\n\nBody paragraph one.\n\nBody paragraph two.\n",
            "structured-surface-fixture",
        )
    }

    #[test]
    fn query_by_kind_returns_only_matching_regions() {
        let graph = mixed_kind_graph();
        let total = total_region_count(&graph);
        assert!(total >= 2, "fixture must contain mixed region kinds");

        let titles = query(&graph, &Selector::kind(RegionKind::Title));

        assert!(!titles.is_empty(), "expected at least one Title region");
        assert!(
            titles.iter().all(|n| n.kind() == RegionKind::Title),
            "selector-by-kind must not return non-matching regions"
        );
        assert!(
            titles.len() < total,
            "selector-specificity: a kind filter must narrow the result set, not return every region"
        );
    }

    #[test]
    fn query_by_text_contains_filters_on_content() {
        let graph = mixed_kind_graph();
        let matches = query(&graph, &Selector::text_contains("paragraph two"));

        assert_eq!(matches.len(), 1);
        assert!(matches[0].text().contains("paragraph two"));
    }

    #[test]
    fn query_results_are_sorted_by_reading_order() {
        let graph = mixed_kind_graph();
        let all = query(&graph, &Selector::default());

        let orders: Vec<u32> = all.iter().map(|n| n.reading_order()).collect();
        let mut sorted = orders.clone();
        sorted.sort_unstable();
        assert_eq!(
            orders, sorted,
            "query() must return regions in reading order"
        );
    }

    #[test]
    fn structured_node_exposes_provenance_source_label() {
        let graph = mixed_kind_graph();
        let all = query(&graph, &Selector::default());
        assert!(!all.is_empty());
        for node in &all {
            assert_eq!(node.source_label(), "native");
        }
    }
}
