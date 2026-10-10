//! Report writers: record.json, evidence.jsonl, brief.md.

use crate::scanner::analyze::Analysis;
use crate::scanner::ghfetch::RepoMeta;
use crate::scanner::scan::ScanResult;
use std::fs;
use std::path::{Path, PathBuf};

pub fn write_all(
    r: &ScanResult,
    a: &Analysis,
    out: &Path,
    meta: Option<&RepoMeta>,
) -> anyhow::Result<PathBuf> {
    let name = match meta {
        Some(m) => m.full_name.replace('/', "__"),
        None => Path::new(&r.root_display)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "repo".into()),
    };
    let dir = out.join(&name);
    fs::create_dir_all(&dir)?;

    let meta_json = meta
        .map(|m| serde_json::to_value(m).unwrap_or(serde_json::json!({})))
        .unwrap_or(serde_json::json!(null));

    let record = serde_json::json!({
        "root": r.root_display,
        "packs": r.pack_summaries,
        "files_total": r.files_total,
        "files_scanned": r.files_scanned,
        "coverage": r.coverage,
        "partial_scan": r.partial,
        "surfaces": r.surfaces,
        "catalog_files": r.catalogs,
        "candidate_strings": r.candidate_strings,
        "classes": a.classes,
        "scores": {
            "fit": a.fit, "pain": a.pain, "commercial": a.commercial,
            "activity": a.activity, "migration": a.migration, "reach": a.reach,
            "priority": a.priority,
        },
        "confidence": a.confidence,
        "notes": a.notes,
        "meta": meta_json,
        "evidence_count": r.evidence.len(),
    });
    fs::write(
        dir.join("record.json"),
        serde_json::to_string_pretty(&record)?,
    )?;

    let mut ev = String::new();
    for e in &r.evidence {
        ev.push_str(&serde_json::to_string(e)?);
        ev.push('\n');
    }
    fs::write(dir.join("evidence.jsonl"), ev)?;

    let mut brief = String::new();
    brief.push_str(&format!(
        "# Account brief — {}\n\n",
        name.replace("__", "/")
    ));
    if let Some(m) = meta {
        brief.push_str(&format!(
            "- stars: {} · forks: {} · pushed {}d ago · license {} · owner {}\n",
            m.stars,
            m.forks,
            m.days_since_push
                .map(|d| d.to_string())
                .unwrap_or("?".into()),
            m.license,
            m.owner_type
        ));
    }
    brief.push_str(&format!(
        "- surfaces: {} · catalogs: {} · candidate UI strings: {}\n",
        if r.surfaces.is_empty() {
            "-".into()
        } else {
            r.surfaces.join(", ")
        },
        r.catalogs,
        r.candidate_strings
    ));
    brief.push_str(&format!(
        "- classes: **{}**\n- priority: **{}** ({}) · confidence: {}\n- coverage: {:.2}{} · evidence: {}\n\n",
        a.classes.join(" + "),
        a.priority,
        format!("fit {} pain {} comm {} act {} mig {} reach {}", a.fit, a.pain, a.commercial, a.activity, a.migration, a.reach),
        a.confidence,
        r.coverage,
        if r.partial { ", PARTIAL" } else { "" },
        r.evidence.len()
    ));
    for n in &a.notes {
        brief.push_str(&format!("- note: {n}\n"));
    }
    brief.push_str("\n## Evidence\n\n| id | strength | signal | path:line | excerpt |\n|---|---|---|---|---|\n");
    for e in r.evidence.iter().take(20) {
        let loc = match e.line {
            Some(l) => format!("{}:{l}", e.path),
            None => e.path.clone(),
        };
        let exc: String = e.excerpt.chars().take(80).collect();
        brief.push_str(&format!(
            "| {} | {} | {} | {} | `{}` |\n",
            e.id, e.strength, e.signal, loc, exc
        ));
    }
    brief.push_str(
        "\n- do_not_contact: true (default; human review required before any outreach)\n",
    );
    fs::write(dir.join("brief.md"), brief)?;

    Ok(dir)
}

pub fn summary_line(r: &ScanResult, a: &Analysis) -> String {
    format!(
        "classes=[{}] priority={} ({}) confidence={} coverage={:.2} evidence={}",
        a.classes.join("+"),
        a.priority,
        format!(
            "f{} p{} c{} a{} m{}",
            a.fit, a.pain, a.commercial, a.activity, a.migration
        ),
        a.confidence,
        r.coverage,
        r.evidence.len()
    )
}
