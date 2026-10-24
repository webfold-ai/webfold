use webfold::{render, to_blocks};

const BASE: &str = "https://example.test/catalog/page";
const CASE_8: &str =
    include_str!("../tests/fixtures/review/repairs/empty-fresh1/root/atomic/0008/after.html");
const CASE_125: &str =
    include_str!("../tests/fixtures/review/repairs/empty-fresh1/root/atomic/0125/rendered.html");
const CASE_742: &str =
    include_str!("../tests/fixtures/review/repairs/empty-fresh1/root/atomic/0742/rendered.html");

fn markdown(html: &str) -> String {
    render(&to_blocks(html, BASE), None, 1).0
}

// Recognise the CommonMark inline-link subset emitted by this scanner: a
// non-empty label and destination on one physical line.
fn inline_link_count(markdown: &str) -> usize {
    let mut count = 0;
    for line in markdown.lines() {
        let mut rest = line;
        while let Some(open) = rest.find('[') {
            rest = &rest[open + 1..];
            let Some((label, after_label)) = rest.split_once("](") else {
                break;
            };
            let Some((destination, after_destination)) = after_label.split_once(')') else {
                break;
            };
            if !label.trim().is_empty() && !destination.trim().is_empty() {
                count += 1;
            }
            rest = after_destination;
        }
    }
    count
}

#[test]
fn nested_blocks_keep_the_enclosing_heading_marker() {
    let output = markdown(
        "<h1><span><div><span>What is the placement record for Manipal?</span></div></span></h1>",
    );
    assert!(
        output.starts_with("# What is the placement record for Manipal?"),
        "{output}"
    );
}

#[test]
fn paragraph_children_of_anchor_remain_inline_links() {
    let mut html = String::from("<main>");
    for index in 0..25 {
        html.push_str(&format!(
            "<a href='/tickets/{index}'><p>Wed</p><p>Sep {index}</p><p>7:01pm</p><p>Wicked Parking</p></a>"
        ));
    }
    html.push_str("<table><tr><td>Gershwin</td><td>From $36</td></tr></table></main>");

    let output = markdown(&html);
    assert_eq!(inline_link_count(&output), 25, "{output}");
    assert!(
        output.contains("Wed Sep 0 7:01pm Wicked Parking"),
        "{output}"
    );
    assert!(output.contains("| Gershwin | From $36 |"), "{output}");
}

#[test]
fn emphasis_spanning_a_block_boundary_stays_balanced() {
    let output = markdown("<em>opening<p>middle</p>ending</em><p>outside</p>");
    assert!(output.contains("*opening middle ending*"), "{output}");
    assert!(output.contains("\n\noutside"), "{output}");
    assert_eq!(output.matches('*').count(), 2, "{output}");
}

#[test]
fn meaningful_button_inside_anchor_keeps_its_label() {
    let output = markdown(
        "<center><a href='/datasets/il/il2026'><button type='button'>Click Here for FY 2026 IL Documentation</button></a></center>",
    );
    assert!(
        output.contains(
            "[Click Here for FY 2026 IL Documentation](https://example.test/datasets/il/il2026)"
        ),
        "{output}"
    );
}

#[test]
fn standalone_buttons_and_hidden_content_remain_excluded() {
    let output = markdown(
        "<button>Action-only control</button><p>Visible body</p><p hidden>Hidden body</p>",
    );
    assert!(output.contains("Visible body"), "{output}");
    assert!(!output.contains("Action-only control"), "{output}");
    assert!(!output.contains("Hidden body"), "{output}");
}

#[test]
fn complete_case_8_capture_keeps_nested_question_heading() {
    let output = markdown(CASE_8);
    assert!(
        output.lines().any(|line| {
            line.starts_with("# ")
                && line.contains("What is the placement record of Manipal University")
        }),
        "question heading missing from captured output"
    );
}

#[test]
fn complete_case_125_capture_keeps_ticket_links_and_table_rows() {
    let output = markdown(CASE_125);
    let ticket_links = output
        .lines()
        .filter(|line| line.contains("](") && line.contains("/production/"))
        .count();
    assert_eq!(
        ticket_links, 25,
        "{ticket_links} ticket links were recognized"
    );
    let table_rows = output.lines().filter(|line| line.starts_with('|')).count();
    assert_eq!(table_rows, 253, "{table_rows} Markdown table lines emitted");
    assert!(
        output.contains("Wed Sep 30 7:01pm"),
        "date/time tokens joined: {}",
        output
            .lines()
            .find(|line| line.contains("Wed") && line.contains("Sep"))
            .unwrap_or("missing")
    );
}

#[test]
fn complete_case_742_capture_keeps_document_button_link_label() {
    let output = markdown(CASE_742);
    assert!(
        output.contains(
            "[Click Here for FY 2026 IL Documentation](https://example.test/datasets/il/il2026)"
        ),
        "captured documentation link label missing: {}",
        output
            .lines()
            .find(|line| line.contains("/datasets/il/il2026"))
            .unwrap_or("missing")
    );
}
