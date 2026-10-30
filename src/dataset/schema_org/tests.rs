use super::*;
use crate::dataset::record::{validate_v1, DatasetRecord};

fn page(url: &str) -> PageCapture {
    PageCapture {
        page_url: url.into(),
        retrieved_at: Some("2025-01-02T03:04:05+00:00".into()),
        http_status: Some(200),
        response_sha256: Some("cd".repeat(32)),
        record_id: Some("<urn:uuid:11111111-2222-3333-4444-555555555555>".into()),
        warc_file: Some("coll one/20250102T030405Z-abcdef.warc.gz".into()),
        offset: Some(412),
        length: Some(9001),
        payload_digest: Some("sha256:ABCDEF".into()),
    }
}

fn run(html: &str) -> Extraction {
    extract_datasets(html, &page("https://example.org/p"))
}

#[test]
fn zenodo_style_dataset() {
    let x = run(include_str!("../../../tests/fixtures/dataset/zenodo.html"));
    assert_eq!(x.records.len(), 1);
    let r = &x.records[0];
    assert_eq!(r.source, "schema-org");
    assert_eq!(r.id, "so:doi:10.5281/zenodo.1234567");
    assert_eq!(r.title.as_deref(), Some("Sea level records 1900-2020"));
    assert_eq!(r.url.as_deref(), Some("https://zenodo.org/records/1234567"));
    assert_eq!(r.licence.spdx.as_deref(), Some("CC-BY-4.0"));
    assert_eq!(r.licence.class, "open");
    assert_eq!(r.size_bytes, Some(48_213_007 + 2048));
    let files = r.files.as_ref().unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].size, Some(48_213_007));
    assert_eq!(
        r.formats.as_deref(),
        Some(&["csv".to_string(), "md".to_string()][..])
    );
    assert_eq!(r.languages.as_deref(), Some(&["English".to_string()][..]));
    let tags = r.tags.as_ref().unwrap();
    assert!(
        tags.contains(&"tide gauge".to_string()) && tags.contains(&"creator:Doe, Jane".to_string())
    );
    assert_eq!(r.updated_at.as_deref(), Some("2023-06-12"));
    // unstated fields stay null
    assert!(r.modalities.is_none() && r.downloads.is_none() && r.revision.is_none());
    assert!(r.description.as_deref().unwrap().contains("120 stations"));
    // provenance names the page and the capture, and parses back
    assert_eq!(
        r.provenance.endpoint.as_deref(),
        Some("https://example.org/p")
    );
    assert_eq!(r.provenance.http_status, Some(200));
    let via = r.discovered_via.as_deref().unwrap();
    assert!(via.starts_with("webfold-capture page=https://example.org/p record=<urn:uuid:"));
    assert!(via.contains("warc=coll%20one/"));
    let archived = PageCapture {
        retrieved_at: None,
        http_status: None,
        response_sha256: None,
        ..page("https://example.org/p")
    };
    assert_eq!(PageCapture::parse_discovered_via(via), Some(archived));
    validate_v1(&r.to_json()).unwrap();
}

#[test]
fn kaggle_style_dataset() {
    let x = run(include_str!("../../../tests/fixtures/dataset/kaggle.html"));
    assert_eq!(x.records.len(), 1);
    let r = &x.records[0];
    // a bare numeric identifier is not globally unique, so the id falls back to the URL
    assert_eq!(
        r.id,
        "so:https://www.kaggle.com/datasets/example-owner/heart-failure-prediction"
    );
    assert_eq!(r.licence.spdx.as_deref(), Some("CC-BY-SA-4.0"));
    assert_eq!(r.licence.class, "open");
    assert_eq!(r.size_bytes, Some(12_500));
    assert_eq!(
        r.formats.as_deref(),
        Some(&["application/zip".to_string()][..])
    );
    assert!(r
        .tags
        .as_ref()
        .unwrap()
        .contains(&"subject > people and society > health".to_string()));
    assert_eq!(r.updated_at.as_deref(), Some("2021-06-09T00:00:00Z"));
}

#[test]
fn datagov_schema_org_and_dcat_blocks() {
    let x = run(include_str!("../../../tests/fixtures/dataset/datagov.html"));
    assert_eq!(x.report.jsonld_blocks, 2);
    assert_eq!(x.records.len(), 2);
    let fuel = &x.records[0];
    assert_eq!(fuel.licence.spdx.as_deref(), Some("CC0-1.0"));
    assert_eq!(
        fuel.tags.as_ref().unwrap()[..4],
        ["vehicles", "fuel", "epa", "mpg"]
    );
    assert!(fuel
        .tags
        .as_ref()
        .unwrap()
        .contains(&"temporal:1984-01-01/2024-12-31".to_string()));
    assert_eq!(fuel.size_bytes, None, "no contentSize stated");
    assert_eq!(fuel.formats.as_ref().unwrap(), &["CSV", "XML"]);

    let aqi = &x.records[1];
    assert_eq!(
        aqi.id,
        "so:https://catalog.example.gov/dataset/air-quality-2023"
    );
    assert_eq!(aqi.title.as_deref(), Some("Air Quality Index 2023"));
    assert_eq!(aqi.licence.spdx.as_deref(), Some("ODC-By-1.0"));
    assert_eq!(aqi.updated_at.as_deref(), Some("2024-01-15"));
    assert_eq!(aqi.tags.as_ref().unwrap(), &["air", "aqi"]);
    let f = &aqi.files.as_ref().unwrap()[0];
    assert_eq!(f.path, "https://catalog.example.gov/files/aqi2023.csv");
    assert_eq!(f.size, Some(2048));
    assert_eq!(aqi.formats.as_ref().unwrap(), &["text/csv"]);
}

#[test]
fn graph_with_several_types_and_id_references() {
    let x = run(include_str!("../../../tests/fixtures/dataset/graph.html"));
    assert_eq!(
        x.records.len(),
        2,
        "only the two Dataset nodes: {:?}",
        x.records.iter().map(|r| &r.id).collect::<Vec<_>>()
    );
    let road = x
        .records
        .iter()
        .find(|r| r.title.as_deref() == Some("Road Safety"))
        .unwrap();
    let schools = x
        .records
        .iter()
        .find(|r| r.title.as_deref() == Some("School Locations"))
        .unwrap();
    // DataCatalog.dataset nested one is found, its distribution resolved by @id
    assert_eq!(
        road.files.as_ref().unwrap()[0].path,
        "https://data.example.org/files/crashes.csv"
    );
    assert_eq!(road.size_bytes, None, "contentSize 'unknown' is not a size");
    assert_eq!(road.files.as_ref().unwrap()[0].size, None);
    // @type array, @id references for licence, distribution and creator
    assert_eq!(schools.id, "so:https://data.example.org/dataset/schools");
    assert_eq!(schools.size_bytes, Some(3_000_000));
    assert_eq!(schools.formats.as_ref().unwrap(), &["application/geo+json"]);
    assert!(schools
        .licence
        .raw
        .as_deref()
        .unwrap()
        .contains("open-government-licence"));
    assert_eq!(schools.licence.class, "unknown");
    assert!(schools
        .tags
        .as_ref()
        .unwrap()
        .contains(&"creator:Example Agency".to_string()));
}

#[test]
fn page_with_two_datasets_and_a_microdata_duplicate() {
    let x = run(include_str!("../../../tests/fixtures/dataset/two.html"));
    assert_eq!(x.report.microdata_items, 2);
    let titles: Vec<_> = x.records.iter().map(|r| r.title.clone().unwrap()).collect();
    // SST appears in JSON-LD and microdata with the same DOI (case differs): kept once
    assert_eq!(
        titles,
        [
            "Sea Surface Temperature",
            "Salinity Profiles",
            "Tidal Constituents"
        ]
    );
    assert_eq!(x.records[0].id, "so:doi:10.1234/sst.1");
    assert_eq!(
        x.records[0].url.as_deref(),
        Some("https://example.org/d/sst")
    );
    let tides = &x.records[2];
    assert_eq!(tides.licence.class, "noncommercial");
    assert_eq!(tides.licence.spdx.as_deref(), Some("CC-BY-NC-4.0"));
    assert_eq!(
        tides.files.as_ref().unwrap()[0].path,
        "https://example.org/d/tides.csv"
    );
    assert_eq!(tides.tags.as_ref().unwrap(), &["tides", "harmonics"]);
    assert_eq!(
        tides.id, "so:https://example.org/p#tidal-constituents",
        "no id or url of its own: page + name"
    );
}

#[test]
fn malformed_blocks_are_reported_not_fatal() {
    let x = run(include_str!(
        "../../../tests/fixtures/dataset/malformed.html"
    ));
    assert_eq!(x.report.jsonld_blocks, 5);
    assert_eq!(x.report.jsonld_malformed, 4);
    assert_eq!(x.report.errors.len(), 4);
    assert_eq!(x.records.len(), 1);
    assert_eq!(x.records[0].title.as_deref(), Some("Survivor"));
}

#[test]
fn hostile_inputs_do_not_panic_or_blow_up() {
    let deep = format!("{}1{}", "[".repeat(5000), "]".repeat(5000));
    let html = format!(r#"<script type="application/ld+json">{deep}</script>"#);
    assert!(run(&html).records.is_empty());
    let nested = format!(
        r#"{{"@type":"Dataset","name":"n","distribution":{}}}"#,
        r#"{"contentUrl":"https://x/y"}"#
    );
    let html = format!(r#"<script type="application/ld+json">{nested}</script>"#);
    assert_eq!(run(&html).records.len(), 1);
    // many datasets in one page are capped
    let many: Vec<String> = (0..MAX_DATASETS_PER_PAGE + 50)
        .map(|i| format!(r#"{{"@type":"Dataset","name":"d{i}"}}"#))
        .collect();
    let html = format!(
        r#"<script type="application/ld+json">[{}]</script>"#,
        many.join(",")
    );
    let x = run(&html);
    assert_eq!(x.records.len(), MAX_DATASETS_PER_PAGE);
    assert!(!x.report.errors.is_empty());
    for s in [
        "",
        "<",
        "<script",
        "<script type=\"application/ld+json\"",
        "\u{0}\u{ffff}<é",
    ] {
        let _ = run(s);
    }
}

#[test]
fn records_round_trip_and_descriptions_are_cut() {
    let long = "x".repeat(5000);
    let html = format!(
        r#"<script type="application/ld+json">{{"@type":"Dataset","name":"Long","description":"{long}"}}</script>"#
    );
    let x = run(&html);
    assert_eq!(
        x.records[0].description.as_ref().unwrap().chars().count(),
        2000
    );
    for f in ["zenodo", "kaggle", "datagov", "graph", "two"] {
        let path = format!(
            "{}/tests/fixtures/dataset/{f}.html",
            env!("CARGO_MANIFEST_DIR")
        );
        let x = run(&std::fs::read_to_string(path).unwrap());
        for r in x.records {
            let text = r.to_json().to_string();
            let back = DatasetRecord::from_json(&serde_json::from_str(&text).unwrap()).unwrap();
            assert_eq!(back, r, "{f}");
        }
    }
}

#[test]
fn sizes_parse() {
    assert_eq!(parse_size("1.5 GB"), Some(1_500_000_000));
    assert_eq!(parse_size("12 KiB"), Some(12_288));
    assert_eq!(parse_size("1,024"), Some(1024));
    assert_eq!(parse_size("3MB"), Some(3_000_000));
    assert_eq!(parse_size("big"), None);
    assert_eq!(parse_size("-5"), None);
}
