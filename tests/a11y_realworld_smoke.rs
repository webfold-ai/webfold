//! Robustness smoke test over every real HTML page shipped in the repository (bench fixtures,
//! CLI examples, frozen live pages when materialised): the audit and AX tree must terminate
//! quickly, never panic, and return internally consistent results. This asserts robustness
//! and determinism, not that the pages are accessible.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use webfold::a11y::{audit_all, ax_tree, rule_catalog, ViewportParams};
use webfold::css::collect_stylesheet;
use webfold::headless::build_dom_tree;

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_some_and(|n| n == "a11y_corpus") {
                continue;
            }
            collect(&p, out);
        } else if p.extension().is_some_and(|x| x == "html") {
            out.push(p);
        }
    }
}

#[test]
fn audit_and_ax_tree_survive_every_shipped_html_page() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut pages = Vec::new();
    for d in [
        "examples/fixtures",
        "bench",
        "compat",
        "benchmarks/review/live-pages/static",
    ] {
        collect(&root.join(d), &mut pages);
    }
    pages.sort();
    assert!(
        pages.len() >= 10,
        "expected shipped HTML pages, found {}",
        pages.len()
    );
    let known: HashSet<&str> = rule_catalog().iter().map(|r| r.id).collect();
    let mut total_findings = 0usize;
    for p in &pages {
        let Ok(html) = fs::read_to_string(p) else {
            continue; // non-UTF-8 page: not this test's concern
        };
        let doc = build_dom_tree(&html, "http://smoke.test/");
        let sheet = collect_stylesheet(&doc);
        let start = Instant::now();
        let a = audit_all(&doc, &sheet, ViewportParams::default());
        let b = audit_all(&doc, &sheet, ViewportParams::default());
        let tree = ax_tree(&doc, &sheet);
        assert!(
            // Guards against non-termination, not against runner speed: this is a
            // debug build of two audits plus the AX tree over materialised live
            // pages. A shipped page measured 28.05 s on a shared GitHub runner
            // (Five-Pillar run 49469561632), so the bound is 60 s with headroom.
            start.elapsed() < Duration::from_secs(60),
            "{} took {:?}",
            p.display(),
            start.elapsed()
        );
        assert_eq!(a, b, "{}: audit is deterministic", p.display());
        for f in &a {
            assert!(
                known.contains(f.rule),
                "{}: unknown rule {}",
                p.display(),
                f.rule
            );
        }
        let ids: HashSet<&str> = tree.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids.len(), tree.len(), "{}: AX ids unique", p.display());
        for n in &tree {
            for c in &n.children {
                assert!(
                    ids.contains(c.as_str()),
                    "{}: dangling child {c}",
                    p.display()
                );
            }
        }
        total_findings += a.len();
    }
    // Real pages are not accessible by accident; a zero total would mean the rules never ran.
    assert!(
        total_findings > 0,
        "no findings at all over {} pages",
        pages.len()
    );
}
