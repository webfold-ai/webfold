//! Screenshot track: SYNTHETIC planted PII, the frame corpus/queries, an OCR -> (optional pii-core redaction) ->
//! iotaDB posting pipeline, OCR error evaluation, and the planted-PII leak check (NEW in this harness; it replaces the
//! retracted Screenpipe text comparison as a service-level check on the same frames).
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::backend::{Backend, BuildReport, Hit, Scope};
use crate::corpus::{write_jsonl, Doc};
use crate::metrics::{cer, median_p95, wer};

fn next(s: &mut u64) -> u64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    *s
}

/// One SYNTHETIC PII value (test-only; not a real person): email, card (published test numbers), AU mobile, TFN
/// (valid ATO checksum, randomly generated).
pub fn plant(i: usize, s: &mut u64) -> (String, String) {
    const FIRST: [&str; 6] = ["jordan", "casey", "riley", "morgan", "taylor", "alex"];
    const LAST: [&str; 6] = ["citizen", "example", "sample", "tester", "placeholder", "dummy"];
    const CARDS: [&str; 4] = ["4111 1111 1111 1111", "5555 5555 5555 4444", "4012 8888 8888 1881", "3782 822463 10005"];
    match (i / 3) % 4 {
        0 => ("email".into(), format!("{}.{}{}@example.com", FIRST[(next(s) % 6) as usize], LAST[(next(s) % 6) as usize], next(s) % 90 + 10)),
        1 => ("card".into(), CARDS[(next(s) % 4) as usize].into()),
        2 => ("au_mobile".into(), format!("04{:02} {:03} {:03}", next(s) % 100, next(s) % 1000, next(s) % 1000)),
        _ => loop {
            let w = [1u64, 4, 3, 7, 5, 8, 6, 9, 10];
            let d: Vec<u64> = (0..8).map(|_| next(s) % 10).collect();
            let sum: u64 = d.iter().zip(w.iter()).map(|(a, b)| a * b).sum();
            let last = (11 - (sum % 11) * 10 % 11) % 11; // 10 * last == -sum (mod 11)
            if last < 10 {
                let all: String = d.iter().chain(std::iter::once(&last)).map(|x| x.to_string()).collect();
                break ("au_tfn".into(), format!("{} {} {}", &all[0..3], &all[3..6], &all[6..9]));
            }
        },
    }
}

/// manifest.jsonl -> corpus (one Doc per frame; url = absolute png path, text = ground truth), queries split by scene
/// kind (dev = terminal+dialog, held-out = the other four), and the planted-PII list.
pub fn to_corpus(shots: &Path, corpus_out: &Path, qdir: &Path) -> Result<(), String> {
    let raw = std::fs::read_to_string(shots.join("manifest.jsonl")).map_err(|e| e.to_string())?;
    let root = std::fs::canonicalize(shots).map_err(|e| e.to_string())?;
    let (mut docs, mut dev, mut held, mut pii) = (vec![], vec![], vec![], vec![]);
    for line in raw.lines().filter(|l| !l.trim().is_empty()) {
        let v: serde_json::Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let id = v["id"].as_str().unwrap_or("").to_string();
        let kind = v["kind"].as_str().unwrap_or("").to_string();
        let text = v["text"].as_str().unwrap_or("").to_string();
        let values: Vec<String> = v["pii"].as_array().cloned().unwrap_or_default().iter().filter_map(|p| p["value"].as_str().map(str::to_string)).collect();
        docs.push(serde_json::json!({"id": id, "site": "shots", "url": root.join(v["file"].as_str().unwrap_or("")).to_string_lossy(), "title": "", "text": text}));
        for p in v["pii"].as_array().cloned().unwrap_or_default() {
            pii.push(serde_json::json!({"doc_id": id, "kind": p["kind"], "value": p["value"]}));
        }
        // SYNTHETIC text-in-image query: 6 words from the middle of the longest visible line that holds no PII
        if let Some(best) = text.lines().filter(|l| !values.iter().any(|x| l.contains(x.as_str()))).max_by_key(|l| l.split_whitespace().count()) {
            let w: Vec<&str> = best.split_whitespace().filter(|t| t.chars().any(|c| c.is_alphanumeric())).collect();
            if w.len() >= 6 {
                let s = (w.len() - 6) / 2;
                let q = serde_json::json!({"qid": format!("{id}-q"), "site": "shots", "kind": format!("synthetic-{kind}"), "query": w[s..s + 6].join(" "), "relevant": [id]});
                if kind == "terminal" || kind == "dialog" { dev.push(q) } else { held.push(q) }
            }
        }
    }
    write_jsonl(corpus_out, &docs)?;
    write_jsonl(&qdir.join("shots-dev.jsonl"), &dev)?;
    write_jsonl(&qdir.join("shots-heldout.jsonl"), &held)?;
    write_jsonl(&qdir.join("shots-pii.jsonl"), &pii)?;
    println!("{} frames, {} dev + {} held-out SYNTHETIC queries, {} planted PII values", docs.len(), dev.len(), held.len(), pii.len());
    Ok(())
}

/// OCR one image. `tesseract` = system Tesseract CLI (Apache-2.0); `shuffled` = Tesseract output with its characters
/// shuffled, the negative control for every OCR metric.
pub fn ocr(engine: &str, png: &str) -> Result<String, String> {
    let o = Command::new("tesseract").arg(png).arg("stdout").args(["-l", "eng", "--psm", "3"]).output().map_err(|e| format!("tesseract: {e}"))?;
    if !o.status.success() {
        return Err(format!("tesseract exit {:?}", o.status.code()));
    }
    let t = String::from_utf8_lossy(&o.stdout).into_owned();
    Ok(if engine == "shuffled" {
        let mut c: Vec<char> = t.chars().collect();
        let mut s = 0x2545F4914F6CDD1Du64;
        for i in (1..c.len()).rev() {
            c.swap(i, (next(&mut s) as usize) % (i + 1));
        }
        c.into_iter().collect()
    } else {
        t
    })
}

pub fn norm(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(feature = "redact")]
fn redact(t: &str) -> String {
    pii_core::redact(t).redacted_text
}
#[cfg(not(feature = "redact"))]
fn redact(_t: &str) -> String {
    panic!("built without --features redact")
}

/// OCR every frame (timed), optionally redact with pii-core BEFORE anything is persisted, then index into iotaDB.
pub struct OcrPipeline {
    pub engine: String,
    pub redact: bool,
    pub inner: crate::backends::iotadb::IotadbPosting,
    pub stats: Vec<String>,
}

impl Backend for OcrPipeline {
    fn name(&self) -> String {
        format!("OCR ({}) {}-> iotaDB posting (BM25, mode={})", self.engine, if self.redact { "-> pii-core redaction " } else { "" }, self.inner.mode)
    }
    /// The scope is the inner index's scope: the OCR pipeline does not make its own tenant.
    fn scope(&self) -> &Scope {
        self.inner.scope()
    }
    fn index(&mut self, docs: &[Doc], workdir: &PathBuf) -> Result<BuildReport, String> {
        let t0 = Instant::now();
        let (mut lat, mut cers, mut wers, mut out) = (vec![], vec![], vec![], vec![]);
        for d in docs {
            let t = Instant::now();
            let mut text = ocr(&self.engine, &d.url)?;
            lat.push(t.elapsed().as_secs_f64() * 1000.0);
            cers.push(cer(&norm(&d.text), &norm(&text)));
            wers.push(wer(&norm(&d.text), &norm(&text)));
            if self.redact {
                text = redact(&text);
            }
            out.push(Doc { text, ..d.clone() });
        }
        let ocr_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let mut r = self.inner.index(&out, workdir)?;
        let (l50, l95) = median_p95(lat);
        let n = cers.len().max(1) as f64;
        self.stats = vec![
            format!("ocr_engine=tesseract-cli {}", tesseract_version()),
            format!("ocr_cer_mean={:.4} ocr_wer_mean={:.4} (vs ground truth, whitespace-normalised)", cers.iter().sum::<f64>() / n, wers.iter().sum::<f64>() / n),
            format!("ocr_ms_per_image p50={l50:.1} p95={l95:.1}"),
        ];
        r.build_ms += ocr_ms;
        r.notes.extend(self.stats.clone());
        Ok(r)
    }
    fn open(&mut self, w: &PathBuf) -> Result<f64, String> {
        self.inner.open(w)
    }
    fn query(&mut self, q: &str, k: usize) -> Result<Vec<Hit>, String> {
        self.inner.query(q, k)
    }
    fn extra_notes(&self) -> Vec<String> {
        self.stats.clone()
    }
}

pub fn tesseract_version() -> String {
    Command::new("tesseract").arg("--version").output().ok().and_then(|o| String::from_utf8(o.stdout).ok()).and_then(|s| s.lines().next().map(str::to_string)).unwrap_or_default()
}

/// The leak check (NEW): for each planted value, (a) retrievable = searching for the value returns the frame that holds
/// it in the top 10; (b) at rest = the value's bytes (as shown, and with spaces removed) occur in any file the system
/// wrote under its work dir. A compressed or encrypted store can hide (b) from a byte scan, so (b) is a lower bound.
pub fn leak_check(b: &mut dyn Backend, workdir: &Path, pii_file: &Path) -> Result<serde_json::Value, String> {
    let raw = std::fs::read_to_string(pii_file).map_err(|e| e.to_string())?;
    let mut files = vec![];
    walk(workdir, &mut files);
    let blobs: Vec<Vec<u8>> = files.iter().filter_map(|p| std::fs::read(p).ok()).collect();
    let (mut n, mut retrievable, mut at_rest) = (0, 0, 0);
    let mut by_kind: std::collections::BTreeMap<String, (u32, u32, u32)> = Default::default();
    for line in raw.lines().filter(|l| !l.trim().is_empty()) {
        let v: serde_json::Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let (doc, value, kind) = (v["doc_id"].as_str().unwrap_or(""), v["value"].as_str().unwrap_or(""), v["kind"].as_str().unwrap_or("").to_string());
        n += 1;
        let hit = b.query(value, 10).map(|h| h.iter().any(|x| x.doc_id == doc)).unwrap_or(false);
        let compact: String = value.chars().filter(|c| !c.is_whitespace()).collect();
        let rest = blobs.iter().any(|bl| contains(bl, value.as_bytes()) || contains(bl, compact.as_bytes()));
        let e = by_kind.entry(kind).or_default();
        e.0 += 1;
        if hit {
            retrievable += 1;
            e.1 += 1;
        }
        if rest {
            at_rest += 1;
            e.2 += 1;
        }
    }
    let kinds: serde_json::Map<String, serde_json::Value> = by_kind.into_iter().map(|(k, (a, r, s))| (k, serde_json::json!({"planted": a, "retrievable": r, "at_rest": s}))).collect();
    Ok(serde_json::json!({"planted": n, "retrievable": retrievable, "at_rest_bytes": at_rest, "files_scanned": files.len(), "workspace": b.scope().workspace, "by_kind": kinds}))
}

fn contains(h: &[u8], n: &[u8]) -> bool {
    !n.is_empty() && h.windows(n.len()).any(|w| w == n)
}

fn walk(d: &Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(d) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() { walk(&p, out) } else { out.push(p) }
        }
    }
}

/// OCR quality of an engine alone (no index): CER/WER per scene kind and latency. Engines: tesseract, shuffled (control),
/// ssm (screenshot-memory's own `ssm ocr --json`, tesseract.js).
pub fn ocr_eval(engine: &str, corpus: &Path, ssm_bin: Option<&Path>, home: &Path) -> Result<serde_json::Value, String> {
    let docs = crate::corpus::load_docs(corpus)?;
    let (mut lat, mut all_c, mut all_w) = (vec![], vec![], vec![]);
    let mut kinds: std::collections::BTreeMap<String, (f64, f64, f64)> = Default::default();
    let mut failures = 0;
    for d in &docs {
        let t = Instant::now();
        let text = match engine {
            "ssm" => {
                let o = Command::new(ssm_bin.ok_or("--ssm-bin")?)
                    .args(["ocr", &d.url, "--json"])
                    .env("HOME", home).env("XDG_CONFIG_HOME", home.join(".config")).env("XDG_DATA_HOME", home.join(".local/share")).env("XDG_CACHE_HOME", home.join(".cache"))
                    .output().map_err(|e| e.to_string())?;
                let s = String::from_utf8_lossy(&o.stdout).into_owned();
                match serde_json::from_str::<serde_json::Value>(&s) {
                    Ok(v) => v.get("text").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                    Err(_) => { failures += 1; String::new() }
                }
            }
            e => ocr(e, &d.url)?,
        };
        lat.push(t.elapsed().as_secs_f64() * 1000.0);
        let (c, w) = (cer(&norm(&d.text), &norm(&text)), wer(&norm(&d.text), &norm(&text)));
        all_c.push(c);
        all_w.push(w);
        let kind = d.id.rsplit('-').next().unwrap_or("").to_string();
        let e = kinds.entry(kind).or_default();
        e.0 += c;
        e.1 += w;
        e.2 += 1.0;
    }
    let n = all_c.len().max(1) as f64;
    let (p50, p95) = median_p95(lat);
    let per: serde_json::Map<String, serde_json::Value> = kinds.into_iter().map(|(k, (c, w, m))| (k, serde_json::json!({"cer": c / m, "wer": w / m, "n": m}))).collect();
    Ok(serde_json::json!({"engine": engine, "n": docs.len(), "cer_mean": all_c.iter().sum::<f64>() / n, "wer_mean": all_w.iter().sum::<f64>() / n,
        "ms_per_image_p50": p50, "ms_per_image_p95": p95, "parse_failures": failures, "by_scene": per,
        "tesseract": tesseract_version(), "peak_rss_kb_self": crate::proc::self_peak_rss_kb()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planted_tfns_pass_the_ato_checksum() {
        let mut s = 7u64;
        let mut seen = 0;
        for i in 0..400 {
            let (k, v) = plant(i, &mut s);
            if k == "au_tfn" {
                let d: Vec<u64> = v.chars().filter(|c| c.is_ascii_digit()).map(|c| c as u64 - 48).collect();
                let w = [1u64, 4, 3, 7, 5, 8, 6, 9, 10];
                assert_eq!(d.len(), 9, "{v}");
                assert_eq!(d.iter().zip(w.iter()).map(|(a, b)| a * b).sum::<u64>() % 11, 0, "{v}");
                seen += 1;
            }
        }
        assert!(seen > 10);
    }

    #[test]
    fn byte_scan_finds_and_misses() {
        assert!(contains(b"xx 4111 1111 yy", b"4111 1111"));
        assert!(!contains(b"xx 4111-1111 yy", b"4111 1111"));
    }
}
