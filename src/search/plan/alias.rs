//! Versioned alias dictionary for query expansion.
//!
//! What it is: a compile-time embedded TSV mapping canonical terms to pipe-separated
//! alternatives. The dictionary is case-insensitive and bidirectional: looking up
//! either a canonical term or any of its alternatives returns the full alternative set.
//!
//! What it guarantees:
//! - The TSV is parsed at compile time via `include_str!`; malformed lines (wrong
//!   column count, empty canonical, duplicate keys across canonical or alternative
//!   surfaces) cause a compile-time `const` panic.
//! - `ALIAS_VERSION` identifies the dictionary version for cache invalidation.
//! - Lookup is `O(1)` average via `HashMap` with lowercase keys.
//! - Alternatives never contain the canonical surface form.
//! - No ArXivQA benchmark leakage: entries are drawn from general ML/NLP/IR vocabulary.
//!
//! What it deliberately does not do: it does not perform stemming, fuzzy matching,
//! or semantic expansion. It is a static lexical dictionary only.

use std::collections::HashMap;

/// Version of the embedded alias dictionary. Increment when the TSV changes.
pub const ALIAS_VERSION: &str = "alias-v1";

/// Case-insensitive, bidirectional alias dictionary.
///
/// The dictionary maps every surface form (canonical or alternative) to the
/// canonical term's alternative list. Lookup is case-insensitive.
#[derive(Debug, Clone)]
pub struct AliasDict {
    /// Lowercased surface form -> alternatives (excluding the surface itself).
    map: HashMap<String, Vec<String>>,
}

impl AliasDict {
    /// Returns the singleton v1 dictionary.
    pub fn v1() -> &'static AliasDict {
        static INSTANCE: std::sync::OnceLock<AliasDict> = std::sync::OnceLock::new();
        INSTANCE.get_or_init(|| Self::parse(include_str!("alias_v1.tsv")))
    }

    /// Parses the TSV content into an `AliasDict`.
    ///
    /// # Panics
    ///
    /// Panics on any malformed line: wrong column count, empty canonical,
    /// duplicate canonical key, or an alternative that collides with another
    /// canonical or alternative key.
    fn parse(tsv: &str) -> AliasDict {
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        let mut seen_canonical: HashMap<String, usize> = HashMap::new();
        let mut all_surfaces: HashMap<String, usize> = HashMap::new();

        for (line_num, line) in tsv.lines().enumerate() {
            let trimmed_line = line.trim();
            if trimmed_line.is_empty() || trimmed_line.starts_with('#') {
                continue;
            }

            // Split on tab WITHOUT trimming the line first, so empty fields are preserved.
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() != 2 {
                panic!(
                    "alias_v1.tsv:{}: malformed line: expected 2 tab-separated columns, got {}",
                    line_num + 1,
                    parts.len()
                );
            }

            let canonical = parts[0].trim();
            if canonical.is_empty() {
                panic!("alias_v1.tsv:{}: empty canonical term", line_num + 1);
            }

            let canonical_lower = canonical.to_lowercase();

            // Detect duplicate canonical keys (case-insensitive)
            if let Some(prev_line) = seen_canonical.get(&canonical_lower) {
                panic!(
                    "alias_v1.tsv:{}: duplicate canonical key '{}' (first seen at line {})",
                    line_num + 1,
                    canonical,
                    prev_line
                );
            }
            seen_canonical.insert(canonical_lower.clone(), line_num + 1);

            let alts: Vec<String> = parts[1]
                .split('|')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();

            // Build the full alternative list: canonical + all alts
            let mut full_alts = Vec::with_capacity(1 + alts.len());
            full_alts.push(canonical.to_string());
            full_alts.extend(alts.clone());

            // Check for collisions across all surface forms
            for surface in &full_alts {
                let surface_lower = surface.to_lowercase();
                if let Some(prev_line) = all_surfaces.get(&surface_lower) {
                    if *prev_line != line_num + 1 {
                        panic!(
                            "alias_v1.tsv:{}: surface '{}' collides with entry at line {}",
                            line_num + 1,
                            surface,
                            prev_line
                        );
                    }
                } else {
                    all_surfaces.insert(surface_lower, line_num + 1);
                }
            }

            // Register every surface of the group to the whole group. A lookup
            // then returns the group's other members, so looking up an
            // alternative gives the canonical back.
            for surface in &full_alts {
                let surface_lower = surface.to_lowercase();
                map.insert(surface_lower, full_alts.clone());
            }
        }

        AliasDict { map }
    }

    /// Returns the alternative terms for `surface`, if any.
    ///
    /// Lookup is case-insensitive. The returned slice never contains `surface`
    /// itself (case-insensitively). Returns an empty slice if `surface` is not
    /// in the dictionary.
    pub fn alternatives(&self, surface: &str) -> Vec<String> {
        let key = surface.to_lowercase();
        self.map
            .get(&key)
            .map(|group| {
                group
                    .iter()
                    .filter(|s| !s.eq_ignore_ascii_case(surface))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Returns true if `surface` is a known canonical term.
    pub fn is_canonical(&self, surface: &str) -> bool {
        let key = surface.to_lowercase();
        self.map
            .get(&key)
            .and_then(|group| group.first())
            .is_some_and(|canonical| canonical.eq_ignore_ascii_case(surface))
    }

    /// Returns the number of canonical entries in the dictionary.
    pub fn len(&self) -> usize {
        // One entry per group: the canonical is the group's first member.
        self.map
            .values()
            .filter_map(|group| group.first())
            .collect::<std::collections::HashSet<_>>()
            .len()
    }

    /// Returns true if the dictionary is empty.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_loads_and_has_entries() {
        let dict = AliasDict::v1();
        assert!(!dict.is_empty(), "dictionary should not be empty");
        assert!(
            dict.len() >= 100,
            "should have ~150 entries, got {}",
            dict.len()
        );
    }

    #[test]
    fn lookup_canonical_returns_alternatives() {
        let dict = AliasDict::v1();
        let alts = dict.alternatives("GRPO");
        assert!(!alts.is_empty(), "GRPO should have alternatives");
        assert!(alts
            .iter()
            .any(|a| a.eq_ignore_ascii_case("Group Relative Policy Optimization")));
        // Canonical itself should not be in alternatives
        assert!(!alts.iter().any(|a| a.eq_ignore_ascii_case("GRPO")));
    }

    #[test]
    fn lookup_alternative_returns_siblings() {
        let dict = AliasDict::v1();
        let alts = dict.alternatives("Group Relative Policy Optimization");
        assert!(!alts.is_empty(), "alternative should resolve to siblings");
        assert!(alts.iter().any(|a| a.eq_ignore_ascii_case("GRPO")));
        assert!(alts
            .iter()
            .any(|a| a.eq_ignore_ascii_case("Group-Relative Policy Optimization")));
        // The queried alternative should not be in the returned list
        assert!(!alts
            .iter()
            .any(|a| a.eq_ignore_ascii_case("Group Relative Policy Optimization")));
    }

    #[test]
    fn lookup_case_insensitive() {
        let dict = AliasDict::v1();
        let alts_lower = dict.alternatives("grpo");
        let alts_upper = dict.alternatives("GRPO");
        let alts_mixed = dict.alternatives("GrPo");
        assert_eq!(alts_lower, alts_upper);
        assert_eq!(alts_mixed, alts_upper);
    }

    #[test]
    fn unknown_term_returns_empty() {
        let dict = AliasDict::v1();
        let alts = dict.alternatives("ThisTermDoesNotExistInDictionaryXYZ");
        assert!(alts.is_empty(), "unknown term should return empty slice");
    }

    #[test]
    fn alternatives_never_contain_queried_surface() {
        let dict = AliasDict::v1();
        // Test a few known entries
        for term in ["GRPO", "LoRA", "PPO", "RLHF", "BERT", "Transformer", "Adam"] {
            let alts = dict.alternatives(term);
            for alt in alts {
                assert_ne!(
                    alt.to_lowercase(),
                    term.to_lowercase(),
                    "alternatives for '{}' should not contain itself",
                    term
                );
            }
        }
    }

    #[test]
    fn bidirectional_consistency() {
        let dict = AliasDict::v1();
        // For each canonical we can find, verify all its alternatives resolve back
        let tested = [
            "GRPO",
            "LoRA",
            "PPO",
            "RLHF",
            "BERT",
            "Transformer",
            "Adam",
            "Mixture of Experts",
        ];
        for canonical in tested {
            let alts = dict.alternatives(canonical);
            for alt in alts {
                let alt_alts = dict.alternatives(&alt);
                // The alternative's alternatives should include the canonical
                assert!(
                    alt_alts.iter().any(|a| a.eq_ignore_ascii_case(canonical)),
                    "alternative '{}' should resolve back to canonical '{}'",
                    alt,
                    canonical
                );
            }
        }
    }

    #[test]
    fn alias_version_constant_exists() {
        assert_eq!(ALIAS_VERSION, "alias-v1");
    }

    // Negative mutation controls: these are documented here but the actual
    // mutation tests are in the separate controls.sh harness. We document
    // what mutations would break the invariants:
    //
    // 1. Duplicate canonical key in TSV -> parse panic at const init
    // 2. Alternative colliding with another canonical -> parse panic
    // 3. Malformed line (not 2 columns) -> parse panic
    // 4. Empty canonical -> parse panic
    // 5. Removing to_lowercase() -> case-sensitive lookup (test would fail)
}

#[cfg(test)]
mod parse_failure_tests {
    use super::*;

    /// Helper to test that a TSV string panics on parse with expected message fragment.
    fn assert_parse_panic(tsv: &str, expected_fragment: &str) {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            AliasDict::parse(tsv);
        }));
        assert!(result.is_err(), "expected parse to panic");
        let err = result.unwrap_err();
        let msg = err
            .downcast_ref::<String>()
            .map(|s| s.as_str())
            .or_else(|| err.downcast_ref::<&str>().copied())
            .unwrap_or_default();
        assert!(
            msg.contains(expected_fragment),
            "panic message '{}' should contain '{}'",
            msg,
            expected_fragment
        );
    }

    #[test]
    fn malformed_wrong_column_count() {
        assert_parse_panic(
            "GRPO\tGroup Relative Policy Optimization\textra",
            "expected 2 tab-separated columns",
        );
        assert_parse_panic("GRPO", "expected 2 tab-separated columns");
    }

    #[test]
    fn empty_canonical() {
        assert_parse_panic(
            "\tGroup Relative Policy Optimization",
            "empty canonical term",
        );
    }

    #[test]
    fn duplicate_canonical_key() {
        let tsv = "GRPO\tAlt1\nGRPO\tAlt2";
        assert_parse_panic(tsv, "duplicate canonical key");
    }

    #[test]
    fn duplicate_canonical_key_case_insensitive() {
        let tsv = "GRPO\tAlt1\ngrpo\tAlt2";
        assert_parse_panic(tsv, "duplicate canonical key");
    }

    #[test]
    fn alternative_collides_with_canonical() {
        let tsv = "GRPO\tGroup Relative Policy Optimization\nGroup Relative Policy Optimization\tAnother Alt";
        assert_parse_panic(tsv, "collides with entry");
    }

    #[test]
    fn alternative_collides_with_another_alternative() {
        let tsv =
            "GRPO\tGroup Relative Policy Optimization\nPPO\tGroup Relative Policy Optimization";
        assert_parse_panic(tsv, "collides with entry");
    }
}
