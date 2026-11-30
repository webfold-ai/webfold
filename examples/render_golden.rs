//! Regenerate `examples/fixtures/render/golden.txt`: render every case in `examples/fixtures/render/cases.txt`
//! and print `name sha256 WxH`. Used when the renderer changes on purpose:
//!
//! ```text
//! cargo run --example render_golden > examples/fixtures/render/golden.txt
//! ```
//!
//! Pass `--png <dir>` to also write each screenshot for eyeballing.

use sha2::{Digest, Sha256};
use webfold::render::{render_page, RenderOptions};

fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/fixtures/render");
    let args: Vec<String> = std::env::args().collect();
    let png_dir = args
        .iter()
        .position(|a| a == "--png")
        .and_then(|i| args.get(i + 1));
    let cases = std::fs::read_to_string(root.join("cases.txt")).expect("cases.txt");
    for line in cases
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
    {
        let f: Vec<&str> = line.split_whitespace().collect();
        let html = std::fs::read_to_string(root.join(f[1])).expect("fixture html");
        let doc = webfold::headless::build_dom_tree(&html, "http://fixtures.example/render/");
        let mut o = RenderOptions {
            viewport_w: f[2].parse().expect("w"),
            viewport_h: f[3].parse().expect("h"),
            ..RenderOptions::default()
        };
        for flag in &f[4..] {
            if *flag == "full" {
                o.full_page = true;
            } else if let Some(v) = flag.strip_prefix("dsf=") {
                o.device_scale_factor = v.parse().expect("dsf");
            }
        }
        let s = render_page(&doc, None, &o).expect("render");
        let hash: String = Sha256::digest(&s.bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        println!("{} {} {}x{}", f[0], hash, s.pixel_width, s.pixel_height);
        if let Some(dir) = png_dir {
            std::fs::write(format!("{dir}/{}.png", f[0]), &s.bytes).expect("write png");
        }
    }
}
