//! Determinism of the webfold renderer (work item 3): identical input gives byte-identical
//! PNGs in-process, across threads, and against golden SHA-256 hashes committed in
//! `examples/fixtures/render/golden.txt`; the font policy keeps host fonts out; and the paint-path
//! sources contain nothing that could make the output host- or time-dependent.
//!
//! Claim scope: *stable webfold-rendered regression*. The goldens were produced on x86_64
//! Linux; the code path uses only IEEE-754 `+ - * /`, `sqrt`, `floor`, `ceil`, `min`, `max`
//! and integer arithmetic (checked by `paint_path_sources_have_no_host_dependent_calls`), so
//! other hosts are expected to match, but that expectation is not verified here.

mod render_common;
use render_common::*;
use std::collections::BTreeMap;
use webfold::render::{render_page, RenderOptions};

struct Case {
    name: String,
    html: String,
    opts: RenderOptions,
}

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fixtures/render")
}

fn cases() -> Vec<Case> {
    let text = std::fs::read_to_string(root().join("cases.txt")).expect("cases.txt");
    text.lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            let mut o = RenderOptions {
                viewport_w: f[2].parse().unwrap(),
                viewport_h: f[3].parse().unwrap(),
                ..RenderOptions::default()
            };
            for flag in &f[4..] {
                if *flag == "full" {
                    o.full_page = true;
                } else if let Some(v) = flag.strip_prefix("dsf=") {
                    o.device_scale_factor = v.parse().unwrap();
                }
            }
            Case {
                name: f[0].to_string(),
                html: std::fs::read_to_string(root().join(f[1])).unwrap(),
                opts: o,
            }
        })
        .collect()
}

fn render_case(c: &Case) -> Vec<u8> {
    let d = webfold::headless::build_dom_tree(&c.html, "http://fixtures.example/render/");
    render_page(&d, None, &c.opts).expect("render").bytes
}

#[test]
fn every_case_renders_the_same_bytes_twice_in_process() {
    for c in cases() {
        let (a, b) = (render_case(&c), render_case(&c));
        assert_eq!(a, b, "case {} differs between two renders", c.name);
        assert!(a.len() > 1000, "case {} produced a trivial image", c.name);
    }
}

#[test]
fn one_thread_and_many_threads_agree() {
    let cs = cases();
    let sequential: Vec<Vec<u8>> = cs.iter().map(render_case).collect();
    // Eight threads, each rendering every case in a different rotation, all at once.
    let results: Vec<Vec<Vec<u8>>> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..8)
            .map(|t| {
                let cs = &cs;
                s.spawn(move || {
                    let n = cs.len();
                    let mut out = vec![Vec::new(); n];
                    for k in 0..n {
                        let i = (k + t) % n;
                        out[i] = render_case(&cs[i]);
                    }
                    out
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for (t, r) in results.iter().enumerate() {
        for (i, bytes) in r.iter().enumerate() {
            assert_eq!(
                bytes, &sequential[i],
                "thread {t} case {} differs from the single-threaded render",
                cs[i].name
            );
        }
    }
}

fn golden() -> BTreeMap<String, (String, String)> {
    std::fs::read_to_string(root().join("golden.txt"))
        .expect("golden.txt (regenerate: cargo run --example render_golden)")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f[0].to_string(), (f[1].to_string(), f[2].to_string()))
        })
        .collect()
}

#[test]
fn golden_hashes_match() {
    let g = golden();
    let cs = cases();
    assert_eq!(
        g.len(),
        cs.len(),
        "golden.txt and cases.txt list different cases"
    );
    for c in cs {
        let d = webfold::headless::build_dom_tree(&c.html, "http://fixtures.example/render/");
        let s = render_page(&d, None, &c.opts).unwrap();
        let (want_hash, want_size) = g
            .get(&c.name)
            .unwrap_or_else(|| panic!("no golden for {}", c.name));
        assert_eq!(
            &format!("{}x{}", s.pixel_width, s.pixel_height),
            want_size,
            "size of {}",
            c.name
        );
        assert_eq!(
            &sha256_hex(&s.bytes),
            want_hash,
            "golden hash of {} changed; if intended run `cargo run --example render_golden > examples/fixtures/render/golden.txt`",
            c.name
        );
    }
}

#[test]
fn golden_hashes_are_sensitive_to_input() {
    // Negative control: the hash is a real function of the rendering, so any visible change
    // moves it. (If this passed with equal hashes the golden test above could not fail.)
    let base = cases().into_iter().find(|c| c.name == "text").unwrap();
    let h0 = sha256_hex(&render_case(&base));
    let tweaks: [(&str, &str, &str); 4] = [
        ("font-size", "font-size:28px", "font-size:29px"),
        ("colour", "color:#222", "color:#223"),
        ("text", "Quarterly report", "Quarterly reporT"),
        ("font family", "Georgia", "Courier"),
    ];
    for (what, from, to) in tweaks {
        assert!(base.html.contains(from), "fixture lost `{from}`");
        let changed = Case {
            name: what.into(),
            html: base.html.replacen(from, to, 1),
            opts: base.opts.clone(),
        };
        assert_ne!(
            h0,
            sha256_hex(&render_case(&changed)),
            "changing {what} must change the PNG"
        );
    }
}

// ── font policy ──────────────────────────────────────────────────────────────

fn text_page(family: &str) -> String {
    format!(
        "<html><body style=\"margin:4px;font-size:20px;font-family:{family}\">Hamburgefonstiv 0123 iiii WWWW</body></html>"
    )
}

fn hash_of(html: &str) -> String {
    sha256_hex(&render(html, &opts(420, 60)).bytes)
}

#[test]
fn font_family_resolves_only_against_the_bundle() {
    // Aliases map onto the bundled families...
    assert_eq!(
        hash_of(&text_page("Arial")),
        hash_of(&text_page("sans-serif"))
    );
    assert_eq!(
        hash_of(&text_page("'Helvetica Neue', Arial")),
        hash_of(&text_page("sans-serif"))
    );
    assert_eq!(
        hash_of(&text_page("Courier New")),
        hash_of(&text_page("monospace"))
    );
    assert_eq!(
        hash_of(&text_page("Times New Roman")),
        hash_of(&text_page("serif"))
    );
    // ...the three families really are different faces...
    let (sans, serif, mono) = (
        hash_of(&text_page("sans-serif")),
        hash_of(&text_page("serif")),
        hash_of(&text_page("monospace")),
    );
    assert!(sans != serif && serif != mono && sans != mono);
    // ...and a name that is installed on many hosts but absent from the bundle is skipped, so
    // the chain falls through to the next entry or the default serif, never to a host font.
    assert_eq!(
        hash_of(&text_page("'DejaVu Serif Condensed', Arial")),
        hash_of(&text_page("sans-serif"))
    );
    assert_eq!(
        hash_of(&text_page("'No Such Font 9000'")),
        hash_of(&text_page("serif"))
    );
    assert_eq!(
        hash_of(&text_page("Inter-Not-Bundled-Name")),
        hash_of(&text_page("serif"))
    );
}

#[test]
fn bold_and_italic_select_distinct_real_faces() {
    let regular = hash_of("<html><body style=\"font:20px Arial\">Faces</body></html>");
    let bold = hash_of("<html><body style=\"font:bold 20px Arial\">Faces</body></html>");
    let italic = hash_of("<html><body style=\"font:italic 20px Arial\">Faces</body></html>");
    let both = hash_of("<html><body style=\"font:italic bold 20px Arial\">Faces</body></html>");
    let set: std::collections::BTreeSet<_> =
        [&regular, &bold, &italic, &both].into_iter().collect();
    assert_eq!(set.len(), 4);
}

#[test]
fn unsupported_codepoints_render_as_the_same_notdef_not_a_host_fallback() {
    // CJK is outside the bundle; every such character is the font's own `.notdef` box.
    let a = hash_of("<html><body style=\"font:20px Arial\">\u{4e2d}\u{6587}</body></html>");
    let b = hash_of("<html><body style=\"font:20px Arial\">\u{65e5}\u{672c}</body></html>");
    assert_eq!(
        a, b,
        "different unsupported characters are indistinguishable tofu"
    );
    let covered = hash_of("<html><body style=\"font:20px Arial\">AB</body></html>");
    assert_ne!(a, covered);
}

// ── no host or clock dependence in the paint path ────────────────────────────

/// Tokens that would make rendering depend on the host, the clock, randomness or libm.
const FORBIDDEN: &[&str] = &[
    "std::fs",
    "std::env",
    "std::process",
    "SystemTime",
    "Instant::",
    "thread_rng",
    "rand::",
    "fontconfig",
    ".sin(",
    ".cos(",
    ".tan(",
    ".atan",
    ".asin(",
    ".acos(",
    ".powf(",
    ".exp(",
    ".ln(",
    ".log10(",
    ".log2(",
    ".cbrt(",
    ".hypot(",
    ".sinh(",
    ".cosh(",
    ".tanh(",
];

fn forbidden_in(src: &str) -> Vec<&'static str> {
    // Ignore comments so documentation may *mention* these.
    let code: String = src
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    FORBIDDEN
        .iter()
        .copied()
        .filter(|t| code.contains(t))
        .collect()
}

#[test]
fn paint_path_sources_have_no_host_dependent_calls() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/crates/webfold-view/src");
    let mut files: Vec<std::path::PathBuf> = [
        "render/canvas.rs",
        "render/font.rs",
        "render/fontbook.rs",
        "render/images.rs",
        "render/page.rs",
        "render/paint.rs",
        "render/shapes.rs",
        "render/svg.rs",
        "render/webp.rs",
        "layout.rs",
    ]
    .iter()
    .map(|f| src.join(f))
    .collect();
    for entry in std::fs::read_dir(src.join("layout")).unwrap() {
        let p = entry.unwrap().path();
        if p.extension().is_some_and(|e| e == "rs") && !p.ends_with("tests.rs") {
            files.push(p);
        }
    }
    assert!(files.len() >= 15);
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap();
        // Strip `#[cfg(test)]` modules: tests may use the filesystem.
        let prod = text.split("#[cfg(test)]").next().unwrap();
        assert!(
            forbidden_in(prod).is_empty(),
            "{} uses host-dependent calls: {:?}",
            f.display(),
            forbidden_in(prod)
        );
    }
}

#[test]
fn the_source_scanner_detects_what_it_forbids() {
    // Mutation control for the test above: the scanner must flag each category.
    assert_eq!(forbidden_in("let b = std::fs::read(p);"), vec!["std::fs"]);
    assert_eq!(
        forbidden_in("let t = std::time::SystemTime::now();"),
        vec!["SystemTime"]
    );
    assert_eq!(forbidden_in("let y = x.sin();"), vec![".sin("]);
    assert_eq!(forbidden_in("let y = (x).cos(1);"), vec![".cos("]);
    assert_eq!(forbidden_in("let y = a.powf(2.2);"), vec![".powf("]);
    assert!(forbidden_in("// std::fs is mentioned only in a comment").is_empty());
}

#[test]
fn render_does_not_read_the_clock_or_environment() {
    // Behavioural twin of the source scan: a page that looks at `Date`/timers renders the
    // same bytes no matter when it is rendered.
    let html = "<html><body><script>document.title = String(Date.now())</script><p style=\"font-size:20px\">stable</p></body></html>";
    let a = hash_of(html);
    std::thread::sleep(std::time::Duration::from_millis(1100));
    assert_eq!(a, hash_of(html));
}
