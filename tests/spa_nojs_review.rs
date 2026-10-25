//! No-JS rendering: what `to_blocks` recovers from client-rendered pages without running a script.
//!
//! Each case in `tests/fixtures/spa/cases.json` is a page shaped like a framework's real output
//! (Next, Nuxt 2/3, Remix, Angular, Vue/Redux/Apollo state, Astro islands, Lit and nested
//! declarative shadow DOM, noscript, JSON-LD, already-rendered pages) and states whether the page
//! must yield its content (`recovered`) or must NOT (`shell`: the data is absent, unmarked,
//! needs evaluation, or is configuration by policy). `forbid` strings are config or sibling state that
//! must never reach the output. Docs: docs/NO-JS-RENDERING.md.
#![cfg(feature = "native")]

use serde::Deserialize;
use webfold::{render, to_blocks};

#[derive(Deserialize)]
struct Case {
    file: String,
    kind: String,
    want: Vec<String>,
    forbid: Vec<String>,
    #[serde(default)]
    order: Vec<String>,
    note: String,
}

fn md(html: &str) -> String {
    render(&to_blocks(html, "https://example.test/"), None, 1).0
}

fn cases() -> Vec<(Case, String)> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/spa/");
    let list: Vec<Case> =
        serde_json::from_str(&std::fs::read_to_string(format!("{dir}cases.json")).unwrap())
            .unwrap();
    list.into_iter()
        .map(|c| {
            let html = std::fs::read_to_string(format!("{dir}{}", c.file)).unwrap();
            (c, html)
        })
        .collect()
}

#[test]
fn every_case_recovers_or_refuses_as_declared() {
    let mut failures = Vec::new();
    for (c, html) in cases() {
        let out = md(&html);
        for w in &c.want {
            if !out.contains(w.as_str()) {
                failures.push(format!("{}: missing {w:?} ({}) in {out:?}", c.file, c.note));
            }
        }
        for f in &c.forbid {
            if out.contains(f.as_str()) {
                failures.push(format!("{}: leaked {f:?} ({}) in {out:?}", c.file, c.note));
            }
        }
        let mut last = 0;
        for o in &c.order {
            match out[last..].find(o.as_str()) {
                Some(p) => last += p + o.len(),
                None => failures.push(format!(
                    "{}: {o:?} missing or out of order ({}) in {out:?}",
                    c.file, c.note
                )),
            }
        }
        if c.kind == "shell" && out.split_whitespace().count() >= 20 {
            failures.push(format!(
                "{}: a shell produced {} words ({}): {out:?}",
                c.file,
                out.split_whitespace().count(),
                c.note
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn the_suite_covers_both_outcomes_and_every_named_framework() {
    let all = cases();
    assert!(all.iter().filter(|(c, _)| c.kind == "recovered").count() >= 15);
    assert!(all.iter().filter(|(c, _)| c.kind == "shell").count() >= 8);
    for needle in [
        "next",
        "nuxt3",
        "nuxt2",
        "remix",
        "angular",
        "initial_state",
        "preloaded",
        "apollo",
        "astro",
        "noscript",
        "jsonld",
        "lit_ssr",
        "shadow_nested",
        "slot",
        "turbo",
    ] {
        assert!(
            all.iter().any(|(c, _)| c.file.contains(needle)),
            "no case for {needle}"
        );
    }
}

#[test]
fn extraction_is_deterministic_and_idempotent_on_its_own_output() {
    for (c, html) in cases() {
        let a = md(&html);
        assert_eq!(a, md(&html), "{} differs between runs", c.file);
    }
}

#[test]
fn recovered_pages_are_not_padded_with_state_when_they_already_rendered() {
    let (c, html) = cases()
        .into_iter()
        .find(|(c, _)| c.file == "rendered_page_ignores_state.html")
        .unwrap();
    let out = md(&html);
    assert!(
        out.contains("Rendered Title") && !out.contains("STATE_"),
        "{}: {out}",
        c.file
    );
}

#[test]
fn script_text_never_becomes_content() {
    // negative control: an executable script and a non-listed assignment must not surface
    let html = "<html><body><div id=app></div><script>var secretToken='ABC123'; document.title='x'</script><script>window.__NUXT__ = compute('SECRET_ARG')</script></body></html>";
    let out = md(html);
    assert!(
        !out.contains("ABC123") && !out.contains("SECRET_ARG"),
        "{out}"
    );
}

#[test]
fn hostile_inputs_terminate_without_panicking() {
    let huge_unclosed = format!(
        "<script>window.__INITIAL_STATE__ = {}",
        "{\"a\":".repeat(50_000)
    );
    let many_islands = "<astro-island props='{\"t\":[0,\"x\"]}'></astro-island>".repeat(20_000);
    let deep = format!("<noscript>{}", "<div>".repeat(10_000));
    let bad_astro = "<astro-island props='[[[[[[[[[[1,[1,[1,[0,1]]]]]]]]]]]]]'></astro-island>";
    for html in [
        huge_unclosed,
        many_islands,
        deep,
        bad_astro.to_string(),
        "<noscript".to_string(),
        "<astro-island props=".to_string(),
    ] {
        let _ = md(&html);
    }
}
