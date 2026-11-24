//! SYNTHETIC screenshot corpus: deterministic HTML scenes (terminal, error dialog, editor, docs page, table, chat)
//! filled with real sentences from the frozen text corpus, rendered by headless Chromium at 1280x800. Ground truth
//! is the exact visible text per image, so OCR error is measured, not guessed. Every number from this set is
//! labelled SYNTHETIC in the report; it says nothing about real screenshots.
use std::path::Path;
use std::process::Command;

use crate::corpus::Doc;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() as usize) % n.max(1)
    }
}

fn sentences(docs: &[Doc]) -> Vec<String> {
    let mut out = Vec::new();
    for d in docs {
        for s in d.text.split(['.', '?', '!']) {
            let w: Vec<&str> = s.split_whitespace().collect();
            if (6..=14).contains(&w.len()) && w.iter().all(|x| x.chars().all(|c| c.is_ascii() && !c.is_control()) && x.len() < 20) {
                out.push(w.join(" "));
            }
        }
    }
    out
}

pub const KINDS: [&str; 6] = ["terminal", "dialog", "editor", "docs", "table", "chat"];

/// Returns (html, visible lines in reading order).
fn scene(kind: &str, lines: &[String], r: &mut Rng) -> (String, Vec<String>) {
    let mut vis = Vec::new();
    let mut body = String::new();
    let css = match kind {
        "terminal" => "body{margin:0;background:#0c0c0c;color:#d0d0d0;font:15px/22px 'DejaVu Sans Mono',monospace;padding:18px}",
        "dialog" => "body{margin:0;background:#cfd8e3;font:16px/24px 'DejaVu Sans',sans-serif}.d{position:absolute;left:220px;top:150px;width:840px;background:#fff;border:1px solid #888;padding:24px}",
        "editor" => "body{margin:0;background:#1e1e1e;color:#dcdcdc;font:15px/22px 'DejaVu Sans Mono',monospace;padding:12px}",
        "docs" => "body{margin:0;background:#fff;color:#222;font:18px/28px 'DejaVu Serif',serif;padding:40px 120px}",
        "table" => "body{margin:0;background:#fff;color:#111;font:15px/20px 'DejaVu Sans',sans-serif;padding:16px}table{border-collapse:collapse}td{border:1px solid #999;padding:6px 10px}",
        _ => "body{margin:0;background:#e9edf2;font:16px/24px 'DejaVu Sans',sans-serif;padding:30px}.b{max-width:700px;margin:10px 0;padding:10px 14px;border-radius:12px;background:#fff}.m{margin-left:400px;background:#cfe8ff}",
    };
    match kind {
        "terminal" => {
            for (i, l) in lines.iter().take(18).enumerate() {
                let t = if i % 5 == 0 { format!("$ {l}") } else { format!("error: {l}") };
                body.push_str(&format!("<div>{}</div>", esc(&t)));
                vis.push(t);
            }
        }
        "dialog" => {
            let title = "Something went wrong".to_string();
            body.push_str(&format!("<div class=d><h2>{}</h2>", esc(&title)));
            vis.push(title);
            for l in lines.iter().take(4) {
                body.push_str(&format!("<p>{}</p>", esc(l)));
                vis.push(l.clone());
            }
            body.push_str("<p><button>OK</button></p></div>");
            vis.push("OK".into());
        }
        "editor" => {
            for (i, l) in lines.iter().take(20).enumerate() {
                let t = format!("{:>3}  // {}", i + 1, l);
                body.push_str(&format!("<div style='white-space:pre'>{}</div>", esc(&t)));
                vis.push(t);
            }
        }
        "docs" => {
            let h = lines[0].split_whitespace().take(5).collect::<Vec<_>>().join(" ");
            body.push_str(&format!("<h1>{}</h1>", esc(&h)));
            vis.push(h);
            for l in lines.iter().skip(1).take(10) {
                body.push_str(&format!("<p>{}.</p>", esc(l)));
                vis.push(format!("{l}."));
            }
        }
        "table" => {
            body.push_str("<table>");
            for row in lines.chunks(3).take(10) {
                body.push_str("<tr>");
                for c in row {
                    let cell: String = c.split_whitespace().take(3).collect::<Vec<_>>().join(" ");
                    body.push_str(&format!("<td>{}</td>", esc(&cell)));
                    vis.push(cell);
                }
                body.push_str("</tr>");
            }
            body.push_str("</table>");
        }
        _ => {
            for l in lines.iter().take(8) {
                let me = r.below(2) == 0;
                body.push_str(&format!("<div class='b{}'>{}</div>", if me { " m" } else { "" }, esc(l)));
                vis.push(l.clone());
            }
        }
    }
    (format!("<!doctype html><meta charset=utf-8><style>{css}</style><body>{body}</body>"), vis)
}

pub fn generate(docs: &[Doc], out: &Path, n: usize, seed: u64, chromium: &str) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let out = &std::fs::canonicalize(out).map_err(|e| e.to_string())?; // chromium needs absolute file:// and --screenshot paths
    let sents = sentences(docs);
    if sents.len() < 200 {
        return Err("corpus has too few clean sentences".into());
    }
    let mut r = Rng(seed | 1);
    let mut manifest = Vec::new();
    for i in 0..n {
        let kind = KINDS[i % KINDS.len()];
        let mut lines: Vec<String> = (0..24).map(|_| sents[r.below(sents.len())].clone()).collect();
        // SYNTHETIC planted PII in every third frame (value first, so the 3-word table cells keep it whole)
        let planted = if i % 3 == 0 { Some(crate::screens::plant(i, &mut r.0)) } else { None };
        if let Some((_, v)) = &planted {
            lines[2] = format!("{v} is listed in the account record");
        }
        let (html, vis) = scene(kind, &lines, &mut r);
        let joined = vis.join(" ");
        let pii: Vec<serde_json::Value> = planted
            .into_iter()
            .filter(|(_, v)| joined.contains(v.as_str()))
            .map(|(k, v)| serde_json::json!({"kind": k, "value": v}))
            .collect();
        let id = format!("shot-{i:03}-{kind}");
        let hp = out.join(format!("{id}.html"));
        let pp = out.join(format!("{id}.png"));
        std::fs::write(&hp, html).map_err(|e| e.to_string())?;
        let st = Command::new(chromium)
            .args(["--headless=new", "--no-sandbox", "--disable-gpu", "--hide-scrollbars", "--force-device-scale-factor=1", "--window-size=1280,800"])
            .arg(format!("--screenshot={}", pp.display()))
            .arg(format!("file://{}", hp.display()))
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|e| format!("chromium: {e}"))?;
        if !st.success() || !pp.exists() {
            return Err(format!("render failed for {id}"));
        }
        std::fs::remove_file(&hp).ok();
        manifest.push(serde_json::json!({"id": id, "kind": kind, "file": format!("{id}.png"), "text": vis.join("\n"), "pii": pii}));
    }
    crate::corpus::write_jsonl(&out.join("manifest.jsonl"), &manifest)
}
