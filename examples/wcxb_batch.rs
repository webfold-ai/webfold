//! Experiment driver: html dir -> per-page JSON with block text and feature rows. Not shipped.
use std::{fs, path::Path};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (src, dst) = (Path::new(&a[1]), Path::new(&a[2]));
    fs::create_dir_all(dst).unwrap();
    for e in fs::read_dir(src).unwrap() {
        let p = e.unwrap().path();
        let html = fs::read_to_string(&p).unwrap_or_default();
        let (blocks, ctxs) = webfold::html_extract::to_blocks_with_ctx(&html, "");
        let rows = webfold::html_extract::main_select::features(&blocks, &ctxs);
        let out = serde_json::json!({
            "blocks": blocks.iter().map(|b| b.md.clone()).collect::<Vec<_>>(),
            "features": rows.iter().map(|r| r.to_vec()).collect::<Vec<_>>(),
            "p": webfold::html_extract::main_select::content_probabilities(&blocks, &ctxs),
        });
        fs::write(
            dst.join(p.file_stem().unwrap()).with_extension("json"),
            out.to_string(),
        )
        .unwrap();
    }
}
