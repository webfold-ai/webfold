//! Multi-label classification + six-component scoring (spec §scoring).

use crate::scanner::ghfetch::RepoMeta;
use crate::scanner::registry::Pack;
use crate::scanner::scan::ScanResult;

pub struct Analysis {
    pub classes: Vec<String>,
    pub fit: u32,
    pub pain: u32,
    pub commercial: u32,
    pub activity: u32,
    pub migration: u32,
    pub reach: u32,
    pub priority: u32,
    pub confidence: String,
    pub notes: Vec<String>,
}

const COMPETITORS: &[&str] = &["lingo_dev", "inlang", "tolgee", "crowdin"];

pub fn analyze(r: &ScanResult, packs: &[Pack], meta: Option<&RepoMeta>) -> Analysis {
    let mut notes: Vec<String> = Vec::new();
    let has_i18n = packs.iter().any(|p| p.id == "i18n");

    // tool → classification from evidence
    let mut tool_classes: Vec<(String, String)> = Vec::new(); // (tool, class)
    for e in &r.evidence {
        if !tool_classes.iter().any(|(t, _)| t == &e.tool) {
            tool_classes.push((e.tool.clone(), e.classification.clone()));
        }
    }
    let mut classes: Vec<String> = Vec::new();
    for (_, c) in &tool_classes {
        if !classes.contains(c) {
            classes.push(c.clone());
        }
    }

    let i18n_evidence_any = has_i18n && r.evidence.iter().any(|e| e.pack == "i18n");

    if has_i18n {
        if r.catalogs > 0 && !i18n_evidence_any {
            classes.push("I18N_HOMEGROWN".into());
        }
        if !r.surfaces.is_empty() && !i18n_evidence_any && r.catalogs == 0 {
            if r.candidate_strings >= 50 && r.coverage >= 0.6 && r.candidate_string_files >= 3 {
                classes.push("NO_I18N_PROBABLE".into());
            } else {
                classes.push("UNKNOWN".into());
                notes.push(format!(
                    "surface detected but strings/coverage thin (candidates={}, coverage={:.2})",
                    r.candidate_strings, r.coverage
                ));
            }
        }
        if r.surfaces.is_empty() && r.catalogs == 0 && r.evidence.is_empty() {
            classes.push("NOT_APPLICABLE".into());
        }
    }

    // ── pain (max 25) ──────────────────────────────────────────────────────
    let drift = r.evidence.iter().any(|e| e.signal == "PAIN_LOCALE_DRIFT");
    let mut pain = 0u32;
    if drift {
        pain += 10;
    }
    if r.catalogs >= 3 && !r.locale_ci_gate {
        pain += 8;
        notes.push("catalogs present but no localization CI gate detected".into());
    }
    pain = pain.min(25);

    // ── fit (max 20) ───────────────────────────────────────────────────────
    let fit = (r.surfaces.len() as u32 * 6).min(20) + if r.catalogs > 0 { 2 } else { 0 };

    // ── commercial (max 15) ────────────────────────────────────────────────
    let mut commercial = 0u32;
    if let Some(m) = meta {
        if m.owner_type == "Organization" {
            commercial += 6;
        }
        if !m.homepage.is_empty() {
            commercial += 3;
        }
        if m.license.starts_with("MIT")
            || m.license.starts_with("Apache")
            || m.license.starts_with("BSD")
        {
            commercial += 2;
        }
        if m.stars >= 500 {
            commercial += 4;
        } else if m.stars >= 50 {
            commercial += 2;
        }
    } else {
        notes.push("no GitHub metadata: commercial/activity scores are 0".into());
    }
    commercial = commercial.min(15);

    // ── activity (max 15) ──────────────────────────────────────────────────
    let activity = match meta.and_then(|m| m.days_since_push) {
        Some(d) if d < 7 => 15,
        Some(d) if d < 30 => 12,
        Some(d) if d < 90 => 8,
        Some(d) if d < 180 => 4,
        Some(_) => 0,
        None => 0,
    };

    // ── migration fit (max 15) ─────────────────────────────────────────────
    let strong_competitor = r
        .evidence
        .iter()
        .any(|e| e.strength == "strong" && COMPETITORS.contains(&e.tool.as_str()));
    let any_competitor = r
        .evidence
        .iter()
        .any(|e| COMPETITORS.contains(&e.tool.as_str()));
    let migration = if strong_competitor {
        15
    } else if any_competitor {
        8
    } else {
        0
    };

    let reach = 0u32; // requires issue/PR intent analysis — not implemented; weight documented
    notes.push("reach=0: issue/PR intent analysis not yet implemented".into());

    let priority = fit + pain + commercial + activity + migration + reach;

    // ── confidence ─────────────────────────────────────────────────────────
    let strong_count = r.evidence.iter().filter(|e| e.strength == "strong").count();
    let confidence = if classes.iter().any(|c| c == "NO_I18N_PROBABLE") {
        if r.coverage >= 0.8 && r.candidate_strings >= 200 && !r.surfaces.is_empty() {
            "high"
        } else {
            "medium"
        }
    } else if strong_count >= 2 {
        "high"
    } else if strong_count >= 1 {
        "high"
    } else if classes.iter().any(|c| c == "NOT_APPLICABLE") {
        if r.coverage >= 0.8 && r.files_total > 200 {
            "high"
        } else {
            "medium"
        }
    } else if r.evidence.iter().any(|e| e.strength == "medium") {
        "medium"
    } else {
        "low"
    };

    if r.partial {
        notes.push(
            "partial scan: some files skipped (size/read errors) — confidence discounted at review"
                .into(),
        );
    }

    Analysis {
        classes,
        fit,
        pain,
        commercial,
        activity,
        migration,
        reach,
        priority,
        confidence: confidence.into(),
        notes,
    }
}
