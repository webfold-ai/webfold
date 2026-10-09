//! GitHub product-basis competitive scanner.
//!
//! Versioned fingerprint packs (YAML) → immutable evidence records →
//! multi-label classification → six-component scoring. Domain-agnostic:
//! the i18n pack is one registry entry, not a special case.

pub mod analyze;
pub mod ghfetch;
pub mod registry;
pub mod report;
pub mod scan;

pub use analyze::Analysis;
pub use ghfetch::RepoMeta;
pub use registry::Pack;
pub use scan::{Evidence, ScanResult};

use std::path::Path;

/// Load every `*.yaml`/`*.yml` pack in a directory (sorted for determinism).
pub fn load_packs(dir: &Path) -> anyhow::Result<Vec<Pack>> {
    if !dir.is_dir() {
        anyhow::bail!("packs dir not found: {}", dir.display());
    }
    let mut paths: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            matches!(
                p.extension().and_then(|x| x.to_str()),
                Some("yaml") | Some("yml")
            )
        })
        .collect();
    paths.sort();
    let mut packs = Vec::new();
    for p in &paths {
        packs.push(registry::load_pack(p)?);
    }
    Ok(packs)
}
