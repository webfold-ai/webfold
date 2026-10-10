//! WCAG conformance corpus: every rule has failing and passing HTML fixtures under
//! `tests/a11y_corpus/<rule-id>/`, each with a `.expected` file holding the exact findings
//! (summary line plus evidence). `fail-*` fixtures must produce at least one finding of their
//! rule, `pass-*` fixtures none. Set `A11Y_CORPUS_BLESS=1` to (re)write the expected files
//! and review the diff by hand; a blessed file is evidence only after that review.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use webfold::a11y::{audit_all, audit_rules, rule_catalog, A11yFinding, ViewportParams};
use webfold::css::collect_stylesheet;
use webfold::headless::build_dom_tree;

fn corpus_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/a11y_corpus")
}

fn render(findings: &[A11yFinding]) -> String {
    let mut s = String::new();
    for f in findings {
        s.push_str(&f.summary_line());
        s.push('\t');
        s.push_str(&f.evidence);
        s.push('\n');
    }
    s
}

fn audit_file(path: &Path, rule: Option<&str>) -> Vec<A11yFinding> {
    let html = fs::read_to_string(path).expect("fixture readable");
    let doc = build_dom_tree(&html, "http://corpus.test/");
    let sheet = collect_stylesheet(&doc);
    let vp = ViewportParams::default();
    match rule {
        Some(r) => audit_rules(&doc, &sheet, vp, &[r]),
        None => audit_all(&doc, &sheet, vp),
    }
}

fn check_fixture(path: &Path, rule: Option<&str>, expect_fail: Option<bool>) {
    let findings = audit_file(path, rule);
    if let (Some(rule), Some(fail)) = (rule, expect_fail) {
        let own = findings.iter().filter(|f| f.rule == rule).count();
        if fail {
            assert!(
                own > 0,
                "{}: fail fixture produced no `{rule}` finding",
                path.display()
            );
        } else {
            assert_eq!(
                own,
                0,
                "{}: pass fixture produced findings:\n{}",
                path.display(),
                render(&findings)
            );
        }
    }
    let actual = render(&findings);
    let expected_path = path.with_extension("expected");
    if std::env::var_os("A11Y_CORPUS_BLESS").is_some() {
        fs::write(&expected_path, &actual).expect("write expected");
        return;
    }
    let expected = fs::read_to_string(&expected_path).unwrap_or_else(|_| {
        panic!(
            "missing {}; run with A11Y_CORPUS_BLESS=1 and review",
            expected_path.display()
        )
    });
    assert_eq!(actual, expected, "findings drifted for {}", path.display());
}

fn fixtures_in(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "html"))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

#[test]
fn every_rule_fixture_matches_its_expected_findings_exactly() {
    for info in rule_catalog() {
        let dir = corpus_dir().join(info.id);
        for fx in fixtures_in(&dir) {
            let name = fx
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            let fail = name.starts_with("fail-");
            let pass = name.starts_with("pass-");
            assert!(
                fail || pass,
                "{} must start with fail- or pass-",
                fx.display()
            );
            check_fixture(&fx, Some(info.id), Some(fail));
        }
    }
}

#[test]
fn every_rule_has_at_least_one_failing_and_one_passing_fixture() {
    for info in rule_catalog() {
        let dir = corpus_dir().join(info.id);
        let names: Vec<String> = fixtures_in(&dir)
            .iter()
            .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(str::to_string))
            .collect();
        assert!(
            names.iter().any(|n| n.starts_with("fail-")),
            "{}: no fail- fixture",
            info.id
        );
        assert!(
            names.iter().any(|n| n.starts_with("pass-")),
            "{}: no pass- fixture",
            info.id
        );
    }
}

#[test]
fn no_orphan_fixture_directories() {
    let known: BTreeSet<&str> = rule_catalog().iter().map(|r| r.id).collect();
    for entry in fs::read_dir(corpus_dir()).expect("corpus dir").flatten() {
        let p = entry.path();
        if p.is_dir() {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            assert!(
                n == "pages" || known.contains(n),
                "fixture directory `{n}` matches no rule id"
            );
        }
    }
}

#[test]
fn whole_page_fixtures_match_audit_all_exactly() {
    let dir = corpus_dir().join("pages");
    let fixtures = fixtures_in(&dir);
    assert!(!fixtures.is_empty(), "pages/ fixtures missing");
    for fx in fixtures {
        check_fixture(&fx, None, None);
    }
}

#[test]
fn the_clean_page_has_no_findings_at_all() {
    let f = audit_file(&corpus_dir().join("pages/pass-clean.html"), None);
    assert!(
        f.is_empty(),
        "clean page must be finding-free:\n{}",
        render(&f)
    );
}

#[test]
fn rule_catalog_is_consistent() {
    let ids: BTreeSet<&str> = rule_catalog().iter().map(|r| r.id).collect();
    assert_eq!(ids.len(), rule_catalog().len(), "rule ids are unique");
    for r in rule_catalog() {
        assert!(
            !r.doc.is_empty() && r.sc.split('.').count() == 3,
            "{}",
            r.id
        );
    }
}
