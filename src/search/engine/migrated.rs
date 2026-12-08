//! The engines webfold already had, behind the registry.
//!
//! What it is: the migration layer. Webfold could reach a search engine two
//! ways before the registry held a parser — the SERP layer, which looked the
//! page shape up by name, and the API layer, which looked the document
//! parser up by name. Both are now the registry's business: an engine's entry
//! carries its parser, its request template and its capabilities, and this
//! module holds the proof that the migration changed nothing.
//!
//! What it guarantees: for every migrated engine there is a saved answer, a
//! golden (the rows that answer is read into) and a test that reads the saved
//! answer and compares it with the golden. The test also reads the same
//! answer through the path webfold used before the migration and requires the
//! two to be identical, so a binding that points an engine at the wrong
//! parser, or a request template that changed by a character, is red.
//!
//! What it deliberately does not do: it does not reach the network. A parser
//! test runs over a saved answer; the tool that records the saved answers is
//! `tools/webfold/engine_capture.py`, and it is run by hand, one request per
//! engine.
//!
//! The scope of the migration is the engines webfold already reaches: the
//! SERP kinds (`src/serp.rs`) and the API engines (`src/search/api.rs`). The
//! registry's other 200-odd engines are scope, not reachability, and they
//! have no parser until one is written for them.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::search::engine::registry::default_registry;
use crate::search::engine::{EngineParser, EngineRegistry, EngineSpec};
use crate::serp::SerpRow;

/// The engines webfold could already reach, in registry order.
///
/// This is the migration's scope: the SERP kinds (`src/serp.rs`) and the API
/// engines (`src/search/api.rs`). The list is checked against the registry's
/// own bound engines, so it cannot drift from the table.
pub const MIGRATED: &[&str] = &[
    "bing",
    "duckduckgo",
    "google",
    "brave",
    "qwant",
    "yahoo",
    "yandex",
    "ecosia",
    "seznam",
    "naver",
    "mojeek",
    "startpage",
    "marginalia",
    "baidu",
    "wikipedia",
    "bing-news",
    "duckduckgo-news",
    "google-news",
    "brave-news",
    "qwant-news",
    "hn",
    "bing-images",
    "duckduckgo-images",
    "google-images",
    "brave-images",
    "qwant-images",
    "yandex-images",
    "ecosia-images",
    "baidu-images",
    "bing-videos",
    "duckduckgo-videos",
    "google-videos",
    "brave-videos",
    "qwant-videos",
    "yandex-videos",
    "yandex-music",
    "arxiv",
    "crossref",
    "openalex",
];

/// The query every capture used. One query, so the goldens are comparable.
pub const CAPTURE_QUERY: &str = "rust programming language";

/// What one capture of one engine recorded.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Capture {
    /// The engine the capture is of.
    pub engine: String,
    /// The query that was asked.
    pub query: String,
    /// The URL that was asked for.
    pub url: String,
    /// The HTTP status of the answer.
    pub status: u16,
    /// `captured`, `refused` or `error`. A failure is never an empty answer.
    pub outcome: String,
    /// Why it failed, when it failed.
    #[serde(default)]
    pub error: Option<String>,
    /// The saved answer, when there was one.
    #[serde(default)]
    pub fixture: Option<String>,
    /// When the capture was taken.
    #[serde(default)]
    pub captured_at: String,
}

/// The rows one saved answer is read into.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Golden {
    /// The engine the golden is of.
    pub engine: String,
    /// The query the answer was for.
    pub query: String,
    /// The URL the answer came from.
    pub url: String,
    /// The HTTP status of the answer.
    pub status: u16,
    /// What the answer was: `results`, `empty`, `captcha` or `blocked`.
    pub classification: String,
    /// The rows.
    pub rows: Vec<SerpRow>,
}

/// Where the saved answers and the goldens live.
pub fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fixtures/search/engines")
}

/// The capture record of one engine.
pub fn capture_path(engine: &str) -> PathBuf {
    fixture_dir().join(format!("{engine}.capture.json"))
}

/// The golden of one engine.
pub fn golden_path(engine: &str) -> PathBuf {
    fixture_dir().join(format!("{engine}.golden.json"))
}

/// The registry, built once.
fn registry() -> &'static EngineRegistry {
    static REGISTRY: std::sync::OnceLock<EngineRegistry> = std::sync::OnceLock::new();
    REGISTRY.get_or_init(default_registry)
}

/// The registry's entry for one migrated engine.
pub fn spec_of(engine: &str) -> Option<&'static EngineSpec> {
    registry().get(engine)
}

/// Read one engine's answer through the path webfold used before the
/// migration: the SERP layer by name, the API layer by name.
pub fn legacy_parse(
    spec: &EngineSpec,
    status: u16,
    body: &str,
    base_url: &str,
) -> crate::serp::SerpResponse {
    match spec.parser {
        Some(EngineParser::Serp(_)) => crate::serp::normalize(spec.name, body, base_url)
            .unwrap_or_else(|e| crate::serp::SerpResponse {
                engine: spec.name.to_ascii_lowercase(),
                classification: "empty".into(),
                error: Some(e),
                results: Vec::new(),
            }),
        Some(EngineParser::Api) => crate::search::api::normalize_api(spec.name, status, body),
        None => crate::serp::SerpResponse {
            engine: spec.name.to_ascii_lowercase(),
            classification: "empty".into(),
            error: Some(format!("engine {} has no parser", spec.name)),
            results: Vec::new(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::engine::EngineTab;

    fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
        let text = std::fs::read_to_string(path).ok()?;
        serde_json::from_str(&text).ok()
    }

    /// Check one migrated engine: its capture, its golden and the two paths
    /// that read its saved answer.
    fn check_engine(engine: &str) {
        let spec = spec_of(engine).unwrap_or_else(|| panic!("{engine} is not in the registry"));
        let capture: Capture = read_json(&capture_path(engine))
            .unwrap_or_else(|| panic!("{}: no capture record", capture_path(engine).display()));
        assert_eq!(
            capture.engine, engine,
            "{engine}: the capture is of another engine"
        );
        // The request the registry builds for the capture's query is the
        // request the capture was made with. Change the template by one
        // character and this is red, for every engine, refused or not.
        assert_eq!(
            spec.request_url(&capture.query),
            capture.url,
            "{engine}: the registry's request URL is not the URL that was asked for"
        );
        match capture.outcome.as_str() {
            "captured" => {
                let golden: Golden = read_json(&golden_path(engine))
                    .unwrap_or_else(|| panic!("{}: no golden", golden_path(engine).display()));
                assert_eq!(golden.engine, engine);
                assert_eq!(golden.query, capture.query);
                assert_eq!(golden.url, capture.url);
                // The request the registry builds for the golden's query is the
                // request the golden was made with. Change the template by one
                // character and this is red.
                assert_eq!(
                    spec.request_url(&golden.query),
                    golden.url,
                    "{engine}: the registry's request URL is not the golden's URL"
                );
                let fixture = capture
                    .fixture
                    .as_ref()
                    .unwrap_or_else(|| panic!("{engine}: a captured answer has a fixture"));
                let body = std::fs::read_to_string(fixture_dir().join(fixture))
                    .unwrap_or_else(|e| panic!("{engine}: cannot read {fixture}: {e}"));
                let parsed = spec
                    .parse(golden.status, &body, &golden.url)
                    .unwrap_or_else(|e| panic!("{engine}: the registry's parser failed: {e}"));
                assert_eq!(
                    parsed.classification, golden.classification,
                    "{engine}: the classification moved"
                );
                assert_eq!(parsed.results, golden.rows, "{engine}: the rows moved");
                // The path webfold used before the migration reads the same
                // answer into the same rows.
                let legacy = legacy_parse(spec, golden.status, &body, &golden.url);
                assert_eq!(
                    legacy, parsed,
                    "{engine}: the registry's parser and the old path disagree"
                );
            }
            outcome @ ("refused" | "error") => {
                // A refusal is recorded as a refusal, not as an empty answer.
                assert!(
                    capture.error.is_some(),
                    "{engine}: a {outcome} capture says why"
                );
                assert!(
                    capture.fixture.is_none(),
                    "{engine}: a refused capture has no fixture"
                );
                assert!(
                    !golden_path(engine).exists(),
                    "{engine}: a refused engine has no golden"
                );
            }
            other => panic!("{engine}: unknown capture outcome {other:?}"),
        }
    }

    macro_rules! engine_test {
        ($test_name:ident, $engine:literal) => {
            #[test]
            fn $test_name() {
                check_engine($engine);
            }
        };
    }

    engine_test!(golden_bing, "bing");
    engine_test!(golden_duckduckgo, "duckduckgo");
    engine_test!(golden_google, "google");
    engine_test!(golden_brave, "brave");
    engine_test!(golden_qwant, "qwant");
    engine_test!(golden_yahoo, "yahoo");
    engine_test!(golden_yandex, "yandex");
    engine_test!(golden_ecosia, "ecosia");
    engine_test!(golden_seznam, "seznam");
    engine_test!(golden_naver, "naver");
    engine_test!(golden_mojeek, "mojeek");
    engine_test!(golden_startpage, "startpage");
    engine_test!(golden_marginalia, "marginalia");
    engine_test!(golden_baidu, "baidu");
    engine_test!(golden_wikipedia, "wikipedia");
    engine_test!(golden_bing_news, "bing-news");
    engine_test!(golden_duckduckgo_news, "duckduckgo-news");
    engine_test!(golden_google_news, "google-news");
    engine_test!(golden_qwant_news, "qwant-news");
    engine_test!(golden_brave_news, "brave-news");
    engine_test!(golden_hn, "hn");
    engine_test!(golden_bing_images, "bing-images");
    engine_test!(golden_duckduckgo_images, "duckduckgo-images");
    engine_test!(golden_google_images, "google-images");
    engine_test!(golden_brave_images, "brave-images");
    engine_test!(golden_qwant_images, "qwant-images");
    engine_test!(golden_yandex_images, "yandex-images");
    engine_test!(golden_ecosia_images, "ecosia-images");
    engine_test!(golden_baidu_images, "baidu-images");
    engine_test!(golden_bing_videos, "bing-videos");
    engine_test!(golden_duckduckgo_videos, "duckduckgo-videos");
    engine_test!(golden_google_videos, "google-videos");
    engine_test!(golden_qwant_videos, "qwant-videos");
    engine_test!(golden_brave_videos, "brave-videos");
    engine_test!(golden_yandex_videos, "yandex-videos");
    engine_test!(golden_yandex_music, "yandex-music");
    engine_test!(golden_arxiv, "arxiv");
    engine_test!(golden_crossref, "crossref");
    engine_test!(golden_openalex, "openalex");

    #[test]
    fn the_migrated_list_is_the_registrys_bound_engines() {
        let bound: Vec<&str> = registry().migrated().iter().map(|e| e.name).collect();
        assert_eq!(bound, MIGRATED.to_vec());
    }

    #[test]
    fn a_bound_serp_parser_is_the_one_the_name_table_says() {
        // The registry and the SERP layer must name the same page shape for
        // the same engine, or one engine is in two places.
        for spec in registry().migrated() {
            if let Some(EngineParser::Serp(kind)) = spec.parser {
                assert_eq!(
                    crate::serp::serp_kind(spec.name),
                    Some(kind),
                    "{}: the registry and the SERP layer disagree",
                    spec.name
                );
            }
        }
    }

    #[test]
    fn the_api_engines_are_the_ones_the_api_layer_serves() {
        let mut bound: Vec<&str> = registry()
            .migrated()
            .iter()
            .filter(|e| e.parser == Some(EngineParser::Api))
            .map(|e| e.name)
            .collect();
        bound.sort();
        let mut served: Vec<&str> = crate::search::api::API_ENGINES.to_vec();
        served.sort();
        assert_eq!(bound, served);
    }

    #[test]
    fn every_migrated_engine_has_a_parser_and_a_capture_record() {
        for name in MIGRATED {
            let spec = spec_of(name).unwrap_or_else(|| panic!("{name} is not in the registry"));
            assert!(spec.parser.is_some(), "{name} has no parser");
            assert!(capture_path(name).exists(), "{name} has no capture record");
        }
    }

    #[test]
    fn a_migrated_engine_answers_with_its_own_parser_and_not_with_a_neighbours() {
        // Two engines, two page shapes, one body: the registry's parser
        // decides which one reads it.
        let html = r#"<html><body>
            <div class="tF2Cxc"><h3><a href="https://google.test/a">Google</a></h3>
            <div class="VwiC3b">A snippet.</div></div>
            <li class="b_algo"><h2><a href="https://bing.test/a">Bing</a></h2>
            <div class="b_caption">A snippet.</div></li>
        </body></html>"#;
        let google = spec_of("google").unwrap();
        let bing = spec_of("bing").unwrap();
        let google_rows = google.parse(200, html, "https://google.test").unwrap();
        let bing_rows = bing.parse(200, html, "https://bing.test").unwrap();
        assert_eq!(google_rows.results[0].url, "https://google.test/a");
        assert_eq!(bing_rows.results[0].url, "https://bing.test/a");
    }

    #[test]
    fn an_api_engines_request_is_the_one_the_api_layer_builds() {
        // The registry's template and the API layer's builder must be the
        // same request, or the migration changed what is asked for.
        for name in ["wikipedia", "hn", "arxiv", "crossref", "openalex"] {
            let spec = spec_of(name).unwrap();
            let count = spec.capabilities.results_per_page as usize;
            let legacy = crate::search::api::api_url(name, "rust", count)
                .unwrap_or_else(|| panic!("{name} has no API url"));
            // The API layer adds a contact address when the operator set one.
            let legacy = legacy
                .split("&mailto=")
                .next()
                .unwrap_or(&legacy)
                .to_string();
            assert_eq!(
                spec.request_url("rust"),
                legacy,
                "{name}: the registry and the API layer ask for different URLs"
            );
        }
    }

    #[test]
    fn the_generic_json_reader_and_the_api_parser_agree_on_the_saved_answers() {
        // The registry's shape metadata must describe the document the bound
        // parser reads, or the registry lies about the engine.
        for name in ["wikipedia", "crossref"] {
            let spec = spec_of(name).unwrap();
            let capture: Capture = read_json(&capture_path(name)).unwrap();
            let fixture = capture
                .fixture
                .clone()
                .expect("a captured answer has a fixture");
            let body = std::fs::read_to_string(fixture_dir().join(fixture)).expect("fixture");
            let document: serde_json::Value = serde_json::from_str(&body).expect("json");
            let shape = spec.json_shape.expect("a JSON engine has a shape");
            let generic = crate::search::engine::parse_json(shape, &document);
            let bound = crate::search::api::normalize_api(name, capture.status, &body);
            assert_eq!(
                generic, bound.results,
                "{name}: the registry's shape and the API parser read the document differently"
            );
        }
    }

    #[test]
    fn the_registry_resolves_the_alias_the_cli_accepts() {
        assert_eq!(
            registry().resolve("ddg").map(|e| e.name),
            Some("duckduckgo")
        );
        assert_eq!(
            registry().resolve("DDG").map(|e| e.name),
            Some("duckduckgo")
        );
        assert!(registry().resolve("nope").is_none());
    }

    #[test]
    fn a_scope_engine_has_no_parser_until_one_is_written_for_it() {
        let spec = registry().get("wikipedia").unwrap();
        assert_eq!(spec.tab, EngineTab::General);
        let unbound = registry().get("github").unwrap();
        assert!(unbound.parser.is_none());
        assert!(unbound.parse(200, "{}", "https://github.test").is_err());
    }

    /// Rewrite the goldens from the saved answers. Run by hand after a
    /// capture; the goldens are committed.
    #[test]
    #[ignore = "rewrites the committed goldens"]
    fn regenerate_the_goldens() {
        for name in MIGRATED {
            let spec = spec_of(name).unwrap();
            let capture: Capture = read_json(&capture_path(name))
                .unwrap_or_else(|| panic!("{name}: no capture record"));
            if capture.outcome != "captured" {
                let _ = std::fs::remove_file(golden_path(name));
                continue;
            }
            let fixture = capture
                .fixture
                .clone()
                .expect("a captured answer has a fixture");
            let body = std::fs::read_to_string(fixture_dir().join(&fixture)).expect("fixture");
            let parsed = spec
                .parse(capture.status, &body, &capture.url)
                .expect("parsed");
            let golden = Golden {
                engine: name.to_string(),
                query: capture.query.clone(),
                url: capture.url.clone(),
                status: capture.status,
                classification: parsed.classification.clone(),
                rows: parsed.results.clone(),
            };
            let text = serde_json::to_string_pretty(&golden).expect("json");
            std::fs::write(golden_path(name), format!("{text}\n")).expect("written");
        }
    }

    /// Write the registry table the capture tool reads, so the tool asks for
    /// exactly what the registry asks for.
    #[test]
    #[ignore = "rewrites the committed registry table"]
    fn write_the_registry_table() {
        let engines: Vec<serde_json::Value> = registry()
            .migrated()
            .into_iter()
            .map(|e| {
                serde_json::json!({
                    "name": e.name,
                    "tab": e.tab.name(),
                    "families": e.families,
                    "shape": match e.shape {
                        crate::search::engine::EngineShape::Serp => "serp",
                        crate::search::engine::EngineShape::Json => "json",
                    },
                    "parser": e.parser.map(|p| p.name()).unwrap_or(""),
                    "url_prefix": e.url.prefix,
                    "url_suffix": e.url.suffix,
                    "results_per_page": e.capabilities.results_per_page,
                    "timeout_ms": e.capabilities.timeout_ms,
                    "weight": e.capabilities.weight,
                })
            })
            .collect();
        let table = serde_json::json!({
            "generated_by": "cargo test --lib --no-default-features --features native,osint,secrets -- --ignored write_the_registry_table",
            "query": CAPTURE_QUERY,
            "engines": engines,
        });
        let text = serde_json::to_string_pretty(&table).expect("json");
        std::fs::write(fixture_dir().join("registry.json"), format!("{text}\n")).expect("written");
    }
}
