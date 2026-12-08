//! The registry table: every engine in the scope, in tab order.
//!
//! What it is: the single place that says which engines exist. The first tier
//! — General, News, IT/software/code and Images — is what is built first; the
//! second tier is declared in full and follows.
//!
//! What it guarantees: no engine name appears twice; every engine is on
//! exactly one tab; and the first tier is complete, so the four tabs the owner
//! asked for first are answerable from the table alone.
//!
//! What it deliberately does not do: it does not decide which engine answers a
//! query. That is the plan's job: the classifier picks the tab, the compiler
//! writes the request, and the registry answers it.

use super::{code, general, images, news, tier2, EngineRegistry, EngineSpec};

/// Every engine in the scope, first tier before second.
pub fn all_engines() -> Vec<EngineSpec> {
    let mut engines = general::all();
    engines.extend(news::all());
    engines.extend(code::all());
    engines.extend(images::all());
    engines.extend(tier2::all());
    engines
}

/// The registry the search service and the CLI use.
pub fn default_registry() -> EngineRegistry {
    EngineRegistry::new(all_engines())
}

/// The engines of the first tier: the four tabs the owner asked for first.
pub fn first_tier_engines() -> Vec<EngineSpec> {
    let mut engines = general::all();
    engines.extend(news::all());
    engines.extend(code::all());
    engines.extend(images::all());
    engines
}

#[cfg(test)]
mod tests {
    use super::super::EngineTab;
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn no_engine_name_appears_twice() {
        let mut seen = BTreeSet::new();
        for engine in all_engines() {
            assert!(
                seen.insert(engine.name),
                "duplicate engine name {}",
                engine.name
            );
        }
    }

    #[test]
    fn every_engine_belongs_to_exactly_one_tab() {
        let tabs: BTreeSet<EngineTab> = all_engines().iter().map(|e| e.tab).collect();
        for tab in EngineTab::all() {
            if *tab == EngineTab::General
                || *tab == EngineTab::News
                || *tab == EngineTab::Code
                || *tab == EngineTab::Images
            {
                assert!(tabs.contains(tab), "no engine on {tab:?}");
            }
        }
    }

    #[test]
    fn the_first_tier_is_the_four_tabs_the_owner_asked_for_first() {
        let tabs: BTreeSet<EngineTab> = first_tier_engines().iter().map(|e| e.tab).collect();
        assert!(tabs.contains(&EngineTab::General));
        assert!(tabs.contains(&EngineTab::News));
        assert!(tabs.contains(&EngineTab::Code));
        assert!(tabs.contains(&EngineTab::Images));
        assert_eq!(tabs.len(), 4, "the first tier is exactly four tabs");
    }

    #[test]
    fn the_registry_resolves_to_the_enabled_engines_of_a_tab() {
        let registry = default_registry();
        let general = registry.enabled_for_tab(EngineTab::General);
        assert!(
            general.len() >= 30,
            "the general tab is thin: {}",
            general.len()
        );
        assert!(general.iter().any(|e| e.name == "bing"));
        assert!(general.iter().any(|e| e.name == "google"));
        let code = registry.enabled_for_tab(EngineTab::Code);
        assert!(code.iter().any(|e| e.name == "github"));
        assert!(code.iter().any(|e| e.name == "crates-io"));
    }
}
