use super::rank::{search_weighted, Weights};
#[cfg(feature = "native")]
use super::serve::{serve_stream, Shared};
use super::*;
#[cfg(feature = "native")]
use std::io::Cursor;
use std::time::Duration;

fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("webfold-folder-ix-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// A cache directory per test (the environment is process-global, so tests that save use `Engine::open_at`).
fn open_saved(root: &Path, cache: &Path) -> Engine {
    let data = Data::map(cache).unwrap_or(Data::Owned(Vec::new()));
    let mut e = Engine {
        root: root.to_path_buf(),
        cache: Some(cache.to_path_buf()),
        data,
        stats: RefreshStats::default(),
        times: BuildTimes::default(),
    };
    let walked = build::walk(root).unwrap();
    e.update(&walked).unwrap();
    e
}

fn paths(hits: &[Hit]) -> Vec<String> {
    hits.iter()
        .map(|h| h.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn varints_round_trip_and_can_be_skipped() {
    let mut buf = Vec::new();
    let vals = [0u64, 1, 127, 128, 300, 16_383, 16_384, u32::MAX as u64];
    for v in vals {
        put_varint(&mut buf, v);
    }
    let mut i = 0;
    for v in vals {
        assert_eq!(read_varint(&buf, &mut i), Some(v));
    }
    assert_eq!(read_varint(&buf, &mut i), None);
    let mut j = 0;
    skip_varints(&buf, &mut j, 5);
    assert_eq!(read_varint(&buf, &mut j), Some(16_383));
}

#[test]
fn an_index_answers_from_its_bytes_and_keeps_line_ranges() {
    let d = scratch("roundtrip");
    let mut body = String::new();
    for i in 0..60 {
        body.push_str(&format!("filler line {i}\n"));
    }
    body.push_str("zebra quagga\n");
    fs::write(d.join("big.txt"), body).unwrap();
    fs::write(d.join("small.txt"), "alpha beta\n").unwrap();
    let e = Engine::open(&d, false).unwrap();
    assert_eq!(e.passages(), 4);
    let hits = e.query("quagga", 3).unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].path.ends_with("big.txt"));
    assert_eq!((hits[0].first_line, hits[0].last_line), (51, 61));
    assert_eq!(hits[0].snippet, "filler line 50");
    assert!(e.query("a", 3).is_err(), "a query with no term is an error");
    assert!(e.query("nowhere", 3).unwrap().is_empty());
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn a_truncated_or_foreign_file_is_not_an_index() {
    let d = scratch("corrupt");
    let cache = d.join("cache").join("x.wfx");
    let root = d.join("root");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("a.txt"), "alpha beta\n").unwrap();
    let e = open_saved(&root, &cache);
    assert_eq!(e.stats().read, 1);
    let good = fs::read(&cache).unwrap();
    assert!(Reader::new(&good).is_some());
    assert!(Reader::new(&good[..good.len() - 1]).is_none(), "truncated");
    let mut wrong_version = good.clone();
    wrong_version[4] = 99;
    assert!(Reader::new(&wrong_version).is_none());
    assert!(Reader::new(b"not an index at all, just bytes").is_none());
    // A damaged saved file is replaced by a rebuild, not an error.
    fs::write(&cache, &good[..good.len() / 2]).unwrap();
    let e = open_saved(&root, &cache);
    assert_eq!((e.stats().reused, e.stats().read), (0, 1));
    assert_eq!(e.query("alpha", 3).unwrap().len(), 1);
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn a_saved_index_rereads_only_the_files_that_changed_and_keeps_positions() {
    let d = scratch("refresh");
    let cache = d.join("cache").join("x.wfx");
    let root = d.join("root");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("a.txt"), "the quick brown fox jumps over\n").unwrap();
    fs::write(root.join("b.txt"), "omega\n").unwrap();
    let e = open_saved(&root, &cache);
    assert_eq!(
        e.stats(),
        RefreshStats {
            reused: 0,
            read: 2,
            removed: 0
        }
    );
    let e = open_saved(&root, &cache);
    assert_eq!(
        e.stats(),
        RefreshStats {
            reused: 2,
            read: 0,
            removed: 0
        }
    );
    std::thread::sleep(Duration::from_millis(20));
    fs::write(root.join("c.txt"), "sigma tau\n").unwrap();
    fs::remove_file(root.join("b.txt")).unwrap();
    let mut e = open_saved(&root, &cache);
    assert_eq!(
        e.stats(),
        RefreshStats {
            reused: 1,
            read: 1,
            removed: 1
        }
    );
    // a.txt came back out of the old index: its positions must have survived, so the phrase still aligns.
    let r = Reader::new(&e.data).unwrap();
    let ranked = search_weighted(&r, "quick brown fox", 3, Weights::DEFAULT).unwrap();
    let plain = search_weighted(&r, "quick brown fox", 3, Weights::BM25_ONLY).unwrap();
    assert!(
        ranked[0].1 > plain[0].1,
        "the phrase boost applies to a reused file"
    );
    assert!(e.query("omega", 3).unwrap().is_empty());
    // refresh() on an unchanged folder is a no-op that reuses everything.
    assert_eq!(
        e.refresh().unwrap(),
        RefreshStats {
            reused: 2,
            read: 0,
            removed: 0
        }
    );
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn an_exact_phrase_outranks_the_same_words_scattered() {
    let d = scratch("phrase");
    // "a_" sorts first, so with no positional evidence the tie goes to it; the repeated words give it a higher BM25 too.
    fs::write(
        d.join("a_bag.txt"),
        "fox fox fox\nbrown brown brown\nquick quick quick\nover over jumps jumps\nthe the the\n",
    )
    .unwrap();
    fs::write(d.join("b_phrase.txt"), "the quick brown fox jumps over\n").unwrap();
    let e = Engine::open(&d, false).unwrap();
    let r = Reader::new(&e.data).unwrap();
    let q = "quick brown fox jumps over";
    let bm25 = search_weighted(&r, q, 2, Weights::BM25_ONLY).unwrap();
    let file = |doc: u32| r.file(r.chunk(doc as usize).file as usize).path_len;
    // Without positions the bag of words wins (control: the test is not vacuous).
    assert_eq!(file(bm25[0].0), "a_bag.txt".len() as u32);
    let hits = e.query(q, 2).unwrap();
    assert_eq!(paths(&hits), ["b_phrase.txt", "a_bag.txt"]);
    // A partial run of the phrase counts too, and the order of words matters.
    let hits = e.query("fox brown quick", 2).unwrap();
    assert_eq!(hits.len(), 2);
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn words_close_together_outrank_the_same_words_far_apart() {
    let d = scratch("prox");
    let filler = |n: usize| "pad pad pad\n".repeat(n);
    fs::write(
        d.join("a_apart.txt"),
        format!("alpha\n{}beta\n{}gamma\n", filler(5), filler(5)),
    )
    .unwrap();
    fs::write(
        d.join("b_together.txt"),
        format!("alpha beta gamma\n{}", filler(10)),
    )
    .unwrap();
    let e = Engine::open(&d, false).unwrap();
    let r = Reader::new(&e.data).unwrap();
    let bm25 = search_weighted(&r, "alpha beta gamma", 2, Weights::BM25_ONLY).unwrap();
    assert!(
        (bm25[0].1 - bm25[1].1).abs() < 1e-4,
        "same words, same length: BM25 cannot tell them apart ({bm25:?})"
    );
    let hits = e.query("alpha beta gamma", 2).unwrap();
    assert_eq!(paths(&hits), ["b_together.txt", "a_apart.txt"]);
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn a_file_that_is_not_utf8_has_no_passages_and_breaks_nothing() {
    let d = scratch("binary");
    fs::write(d.join("blob.bin"), [0xff, 0xfe, 0x00, 0x80]).unwrap();
    fs::write(d.join("ok.txt"), "needle\n").unwrap();
    let e = Engine::open(&d, false).unwrap();
    assert_eq!(e.passages(), 1);
    assert_eq!(paths(&e.query("needle", 3).unwrap()), ["ok.txt"]);
    let _ = fs::remove_dir_all(&d);
}

#[cfg(feature = "native")]
#[test]
fn serve_answers_json_and_plain_lines_and_survives_bad_ones() {
    let d = scratch("serve");
    fs::write(d.join("a.txt"), "alpha beta\n").unwrap();
    fs::write(d.join("b.txt"), "omega\n").unwrap();
    let shared = Shared::new(Engine::open(&d, false).unwrap(), Duration::from_secs(3600));
    let long = format!("{}\n", "x".repeat(200_000));
    let input = format!(
        "{{\"q\": \"alpha\", \"n\": 1}}\nomega\n\n{{\"q\": \"a\"}}\n{{bad json\n{{\"nope\": 1}}\n{long}{{\"q\": \"beta\"}}\n"
    );
    let mut out = Vec::new();
    serve_stream(&shared, Cursor::new(input), &mut out).unwrap();
    let lines: Vec<serde_json::Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 7, "{lines:?}");
    assert!(lines[0]["hits"][0]["path"]
        .as_str()
        .unwrap()
        .ends_with("a.txt"));
    assert_eq!(lines[0]["hits"][0]["first_line"], 1);
    assert!(lines[1]["hits"][0]["path"]
        .as_str()
        .unwrap()
        .ends_with("b.txt"));
    assert!(lines[2]["error"].as_str().unwrap().contains("searchable"));
    assert!(lines[3]["error"].as_str().unwrap().contains("bad request"));
    assert!(lines[4]["error"].as_str().unwrap().contains("\"q\""));
    assert!(lines[5]["error"].as_str().unwrap().contains("longer than"));
    assert!(lines[6]["hits"][0]["path"]
        .as_str()
        .unwrap()
        .ends_with("a.txt"));
    let _ = fs::remove_dir_all(&d);
}

#[cfg(feature = "native")]
#[test]
fn serve_picks_up_a_changed_file_when_the_refresh_interval_has_passed() {
    let d = scratch("serve-refresh");
    fs::write(d.join("a.txt"), "alpha\n").unwrap();
    let shared = Shared::new(Engine::open(&d, false).unwrap(), Duration::ZERO);
    assert!(shared.answer("zulu")["hits"].as_array().unwrap().is_empty());
    std::thread::sleep(Duration::from_millis(20));
    fs::write(d.join("b.txt"), "zulu\n").unwrap();
    let hits = &shared.answer("zulu")["hits"];
    assert_eq!(hits.as_array().unwrap().len(), 1);
    let _ = fs::remove_dir_all(&d);
}
