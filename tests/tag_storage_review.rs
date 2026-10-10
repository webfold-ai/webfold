use std::time::Instant;
use webfold::{render, to_blocks};

#[test]
fn long_hidden_lexical_tag_requires_its_exact_close_after_mismatch() {
    let tag = "custom-element-name-longer-than-inline";
    let html = format!("<main><{tag} aria-hidden='true'>secret</unrelated-long-tag>still secret</{tag}><p>visible tail</p></main>");
    let blocks = to_blocks(&html, "https://example.com/tag-storage");
    let (markdown, _, _) = render(&blocks, None, 1);
    assert!(
        !markdown.contains("secret"),
        "hidden text leaked: {markdown}"
    );
    assert!(
        markdown.contains("visible tail"),
        "exact close did not release containment: {markdown}"
    );
}

#[test]
#[ignore = "manual repeated timing receipt for the existing real_world_stress 5 MB workload"]
fn repeated_five_megabyte_repetitive_table_measurements() {
    let row_template = "<tr><td>A1</td><td>B2</td><td>C3</td><td>D4</td></tr>\n";
    let mut html = String::with_capacity(5_200_000);
    html.push_str("<table><tbody>\n");
    while html.len() + row_template.len() < 5_000_050 {
        html.push_str(row_template);
    }
    html.push_str("</tbody></table>\n");
    assert!(html.len() >= 5_000_000);

    for iteration in 1..=5 {
        let start = Instant::now();
        let blocks = to_blocks(&html, "https://example.com/5mb");
        let elapsed = start.elapsed();
        assert!(!blocks.is_empty());
        eprintln!(
            "iteration={iteration} input_bytes={} elapsed_ns={} blocks={}",
            html.len(),
            elapsed.as_nanos(),
            blocks.len()
        );
    }
}
