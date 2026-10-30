use super::*;
use crate::dataset::record::{Access, DatasetRecord, Licence, Provenance};

fn archive_rec(id: &str, title: &str) -> DatasetRecord {
    DatasetRecord {
        source: "schema-org".into(),
        id: id.into(),
        kind: "dataset".into(),
        title: Some(title.into()),
        description: None,
        url: None,
        licence: Licence {
            raw: None,
            spdx: None,
            class: "unknown".into(),
        },
        access: Access::default(),
        revision: None,
        size_bytes: None,
        files: None,
        formats: None,
        modalities: None,
        languages: None,
        tags: None,
        downloads: None,
        likes: None,
        updated_at: None,
        retrieved_at: Some("2025-01-01".into()),
        discovered_via: None,
        provenance: Provenance {
            response_sha256: Some(format!("sha-{id}")),
            ..Default::default()
        },
    }
}

fn external(source: &str, id: &str) -> Value {
    json!({"schema": 1, "source": source, "id": id, "kind": "dataset", "title": id,
           "licence": {"raw": null, "spdx": null, "class": "unknown"}, "future_field": 7})
}

fn store(tag: &str) -> (DatasetStore, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "webfold-dataset-search-{tag}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let s = DatasetStore::in_dir(&dir);
    s.append(&[
        archive_rec("so:1", "Climate archive one"),
        archive_rec("so:2", "Climate archive two"),
    ])
    .unwrap();
    (s, dir)
}

#[test]
fn merges_archive_and_corpusforge_and_passes_records_through() {
    let (s, dir) = store("merge");
    let run = |_q: &str, src: Option<&str>, _l: usize| {
        assert_eq!(src, None);
        External::Ran {
            records: vec![
                external("huggingface", "hf:a/b"),
                external("kaggle", "kg:c/d"),
            ],
            rejected: 1,
        }
    };
    let out = federated(&s, "climate", &[], 10, &run).unwrap();
    assert_eq!(out.corpusforge, "ok");
    let ids: Vec<_> = out
        .records
        .iter()
        .map(|v| v["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["so:1", "hf:a/b", "so:2", "kg:c/d"], "interleaved");
    assert_eq!(out.records[1]["future_field"], 7, "unknown fields survive");
    assert!(out.notes.iter().any(|n| n.contains("dropped 1")));
    assert_eq!(
        federated(&s, "climate", &[], 3, &run)
            .unwrap()
            .records
            .len(),
        3
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn absent_corpusforge_returns_archive_results_and_says_so() {
    let (s, dir) = store("absent");
    let run = |_: &str, _: Option<&str>, _: usize| {
        External::Unavailable("No such file or directory".into())
    };
    let out = federated(&s, "climate", &[], 10, &run).unwrap();
    assert_eq!(out.corpusforge, "unavailable");
    assert_eq!(out.records.len(), 2);
    let note = out.notes.join(" ");
    assert!(
        note.contains("not on PATH") && note.contains("only webfold's own archive"),
        "{note}"
    );
    let v = out.to_json("climate");
    assert_eq!(v["corpusforge"], "unavailable");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn source_filter_routes_to_archive_or_providers() {
    let (s, dir) = store("route");
    let calls = std::cell::RefCell::new(Vec::new());
    let run = |_: &str, src: Option<&str>, _: usize| {
        calls.borrow_mut().push(src.map(str::to_string));
        External::Ran {
            records: vec![external(src.unwrap(), &format!("{}:x", src.unwrap()))],
            rejected: 0,
        }
    };
    let only_archive = federated(&s, "climate", &["schema-org".into()], 10, &run).unwrap();
    assert!(calls.borrow().is_empty() && only_archive.corpusforge == "not requested");
    assert!(only_archive
        .records
        .iter()
        .all(|v| v["source"] == "schema-org"));
    let out = federated(
        &s,
        "climate",
        &["kaggle".into(), "nvidia-hf".into()],
        10,
        &run,
    )
    .unwrap();
    assert_eq!(
        *calls.borrow(),
        [Some("kaggle".to_string()), Some("nvidia-hf".to_string())]
    );
    assert_eq!(out.archive_hits, 0, "archive not asked");
    assert_eq!(out.records.len(), 2);
    assert!(federated(&s, "climate", &["nope".into()], 10, &run).is_err());
    assert!(federated(&s, "  ", &[], 10, &run).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn flag_like_queries_never_reach_corpusforge() {
    let (s, dir) = store("flag");
    let run = |_: &str, _: Option<&str>, _: usize| -> External { panic!("must not run") };
    let out = federated(&s, "--help", &[], 5, &run).unwrap();
    assert_eq!(out.corpusforge, "skipped");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn parses_the_output_shapes() {
    let rec = external("kaggle", "kg:a/b").to_string();
    for text in [
        format!("[{rec}]"),
        format!("{{\"records\":[{rec}]}}"),
        format!("{{\"results\":[{rec}]}}"),
        format!("{rec}\n{rec}\n"),
        rec.clone(),
    ] {
        match parse_records(&text) {
            External::Ran { records, rejected } => {
                assert!(!records.is_empty() && rejected == 0, "{text}")
            }
            other => panic!("{text}: {other:?}"),
        }
    }
    assert!(matches!(
        parse_records("Traceback: boom"),
        External::Failed(_)
    ));
    assert!(matches!(
        parse_records("{\"error\":\"x\"}"),
        External::Failed(_)
    ));
    assert!(matches!(
        parse_records("[]"),
        External::Ran { rejected: 0, .. }
    ));
}

#[cfg(unix)]
mod cli {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn script(tag: &str, body: &str) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("fake-corpusforge-{tag}-{}", std::process::id()));
        std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[test]
    fn invokes_search_query_source_json() {
        // The fake echoes its argv as the record title, so the call shape is observable.
        let p = script(
            "argv",
            r#"printf '[{"schema":1,"source":"kaggle","id":"kg:argv","kind":"dataset","title":"%s"}]' "$*""#,
        );
        match corpusforge_cli(p.to_str().unwrap(), "sea level", Some("kaggle"), 5) {
            External::Ran { records, .. } => assert_eq!(
                records[0]["title"],
                "search sea level --source kaggle --json"
            ),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn missing_binary_is_unavailable_and_failure_is_reported() {
        assert!(matches!(
            corpusforge_cli("/nonexistent/corpusforge-xyz", "q", None, 5),
            External::Unavailable(_)
        ));
        let p = script("fail", "echo boom >&2; exit 3");
        match corpusforge_cli(p.to_str().unwrap(), "q", None, 5) {
            External::Failed(m) => assert!(m.contains("boom"), "{m}"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_file(p);
    }
}
