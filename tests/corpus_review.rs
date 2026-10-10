//! Source-shaped contracts for table extraction on the public conversion path.

use webfold::{links, render, to_blocks, Template};

fn markdown(html: &str) -> String {
    render(&to_blocks(html, "https://example.test/"), None, 1).0
}

#[test]
fn column_headers_and_rows_form_one_contiguous_table_block() {
    let blocks = to_blocks(
        "<p>Before</p><table><thead><tr><th>Feature</th><th>Status</th></tr></thead><tbody><tr><td>Speed</td><td>High</td></tr><tr><td>Memory</td><td>Low</td></tr></tbody></table><p>After</p>",
        "https://example.test/",
    );
    assert_eq!(blocks.len(), 3);
    assert_eq!(
        blocks[1].md,
        "| Feature | Status |\n| --- | --- |\n| Speed | High |\n| Memory | Low |"
    );
    assert_eq!(
        render(&blocks, None, 1).0,
        "Before\n\n| Feature | Status |\n| --- | --- |\n| Speed | High |\n| Memory | Low |\n\nAfter"
    );
}

#[test]
fn row_keys_and_headerless_rows_stay_in_the_body() {
    for first in [
        "<th>Material</th><td>Stoneware</td>",
        "<td>Material</td><td>Stoneware</td>",
    ] {
        let html = format!(
            "<table><tr>{first}</tr><tr><th>Color</th><td>Slate</td></tr><tr><th>Weight</th><td>320g</td></tr></table>"
        );
        assert_eq!(
            markdown(&html),
            "|  |  |\n| --- | --- |\n| Material | Stoneware |\n| Color | Slate |\n| Weight | 320g |"
        );
    }
    let mut html = String::from("<table>");
    let mut expected = String::from("|  |  |\n| --- | --- |");
    for i in 0..20 {
        html.push_str(&format!("<tr><td>cell {i} a</td><td>cell {i} b</td></tr>"));
        expected.push_str(&format!("\n| cell {i} a | cell {i} b |"));
    }
    html.push_str("</table>");
    assert_eq!(markdown(&html), expected);
}

#[test]
fn ragged_rows_and_empty_cells_keep_source_positions() {
    assert_eq!(
        markdown("<table><tr><th>A</th><th>B</th></tr><tr><td></td><td>right</td><td>extra</td></tr><tr><td>left</td></tr><tr><td></td><td></td></tr></table>"),
        "| A | B |  |\n| --- | --- | --- |\n|  | right | extra |\n| left |  |  |\n|  |  |  |"
    );
    assert_eq!(markdown("<table><tr></tr></table>"), "");
    assert_eq!(
        markdown("<table><tr><td></td></tr></table>"),
        "|  |\n| --- |\n|  |"
    );
}

#[test]
fn excessive_rectangular_padding_keeps_unpadded_rows_and_links() {
    let mut html = String::from("<table><tr><th>Wide</th>");
    let mut first = String::from("| Wide");
    for _ in 1..100 {
        html.push_str("<th></th>");
        first.push_str(" | ");
    }
    html.push_str("</tr><tr><td><a href='/path'>Link</a></td></tr>");
    first.push_str(" |");
    let mut expected = format!("{first}\n| [Link](https://example.test/path) |");
    for _ in 0..99 {
        html.push_str("<tr><td>value</td></tr>");
        expected.push_str("\n| value |");
    }
    html.push_str("</table>");
    let blocks = to_blocks(&html, "https://example.test/");
    assert_eq!(blocks.len(), 1);
    assert_eq!(render(&blocks, None, 1).0, expected);
    assert_eq!(links(&blocks), vec!["https://example.test/path"]);
    let boundary = "<table><tr><th>H</th></tr><tr><td>a</td><td>b</td><td>c</td></tr><tr><td>d</td></tr><tr><td>e</td></tr>";
    assert_eq!(
        markdown(&format!("{boundary}</table>")),
        "| H |  |  |\n| --- | --- | --- |\n| a | b | c |\n| d |  |  |\n| e |  |  |"
    );
    assert_eq!(
        markdown(&format!("{boundary}<tr><td>f</td></tr></table>")),
        "| H |\n| a | b | c |\n| d |\n| e |\n| f |"
    );
}

#[test]
fn inline_markup_and_links_survive_cell_boundaries() {
    let blocks = to_blocks(
        "<table><tr><th>Label</th><th>Value</th></tr><tr><td><strong>Bold</strong> <em>soft</em></td><td><a href='path'>Link</a> <code>x + y</code></td></tr></table>",
        "https://example.test/",
    );
    assert_eq!(
        render(&blocks, None, 1).0,
        "| Label | Value |\n| --- | --- |\n| **Bold** *soft* | [Link](https://example.test/path) `x + y` |"
    );
    assert_eq!(links(&blocks), vec!["https://example.test/path"]);
}

#[test]
fn literal_pipes_and_backslashes_do_not_create_columns() {
    assert_eq!(
        markdown(
            r"<table><tr><th>Text</th><th>Code</th></tr><tr><td>a|b \ c \| d</td><td><code>x|y\z</code></td></tr></table>"
        ),
        "| Text | Code |\n| --- | --- |\n| a\\|b \\\\ c \\\\\\| d | `x\\|y\\z` |"
    );
    let blocks = to_blocks(
        r"<table><tr><th>Markup</th></tr><tr><td><a href='/a|b'>a|b</a> <img src='/x|y' alt='x|y'></td></tr></table>",
        "https://example.test/",
    );
    assert_eq!(
        render(&blocks, None, 1).0,
        "| Markup |\n| --- |\n| [a\\|b](https://example.test/a\\|b) ![x\\|y](https://example.test/x\\|y) |"
    );
    assert_eq!(links(&blocks), vec!["https://example.test/a|b"]);
}

#[test]
fn block_content_stays_inside_its_cell() {
    assert_eq!(
        markdown("<table><tr><th>Item</th><th>Details</th></tr><tr><td>One</td><td><p>First</p><div>Second<br>Third</div></td></tr></table>"),
        "| Item | Details |\n| --- | --- |\n| One | First<br>Second<br>Third |"
    );
}

#[test]
fn headings_inside_cells_keep_markers_without_reclassifying_tables() {
    let html = "<form id='aspnetForm'><input type='hidden' value='SECRET'><table><tr><td><img src='/spacer.gif' width='1' alt=''></td><td><h1>Enterprise ASP.NET Portal</h1><p>Corporate data.</p></td><td><img src='/pixel.gif' width='1' alt=''></td></tr></table></form>";
    assert_eq!(
        markdown(html),
        "|  |  |  |\n| --- | --- | --- |\n|  | # Enterprise ASP.NET Portal<br>Corporate data. |  |"
    );
    for level in 1..=6 {
        let html =
            format!("<table><tr><td><h{level}>Title</h{level}><p>Text</p></td></tr></table>");
        assert_eq!(
            markdown(&html),
            format!("|  |\n| --- |\n| {} Title<br>Text |", "#".repeat(level))
        );
    }
}

#[test]
fn cell_list_markers_follow_local_ordered_context() {
    assert_eq!(
        markdown("<table><tr><th>Steps</th><th>Notes</th></tr><tr><td><ol><li>First<ul><li>Child</li></ul></li><li>Second</li></ol></td><td><ul><li>Note</li></ul></td></tr></table><ol><li>Outside</li></ol>"),
        "| Steps | Notes |\n| --- | --- |\n| 1. First<br>- Child<br>1. Second | - Note |\n\n1. Outside"
    );
    assert_eq!(
        markdown("<table><tr><td><ol><li>First<td><li>Next</li></td></tr></table>"),
        "|  |  |\n| --- | --- |\n| 1. First | - Next |"
    );
    assert_eq!(
        markdown("<ol><li>Before<table><tr><td><ul><li>Inside</li></ul></td></tr></table></li><li>After</li></ol>"),
        "1. Before\n\n|  |\n| --- |\n| - Inside |\n\n1. After"
    );
}

#[test]
fn nested_tables_keep_content_without_claiming_nested_grid_fidelity() {
    assert_eq!(
        markdown("<table><tr><th>Outer</th></tr><tr><td>Before<table><tr><td>inner a</td><td>inner b</td></tr><tr><td>inner c</td></tr></table>After</td></tr></table><p>Tail</p>"),
        "| Outer |\n| --- |\n| Before<br>inner a / inner b<br>inner c<br>After |\n\nTail"
    );
}

#[test]
fn structural_openers_and_eof_finish_unclosed_cells_and_rows() {
    for html in [
        "<table><tr><th>A<th>B<tr><td>one<td>two</table>",
        "<table><tr><th>A</th><th>B</th></tr><tr><td>one</td><td>two",
        "<TABLE><TR><TH>A</TH><TH>B</TH></TR><TR><TD>one</TD><TD>two</TD></TR></TABLE>",
    ] {
        assert_eq!(
            markdown(html),
            "| A | B |\n| --- | --- |\n| one | two |",
            "{html}"
        );
    }
}

#[test]
fn hidden_rows_cells_and_tables_follow_exclusion_policy() {
    let html = "<table hidden><tr><td>SECRET</td></tr></table><table><tr><th>A</th><th>B</th></tr><tr hidden><td>SECRET</td><td>SECRET</td></tr><tr><td hidden><div>SECRET</div>SECRET</td><td>right</td></tr><tr><td>left<span hidden>SECRET</span></td><td>tail</td></tr></table><p>After</p>";
    assert_eq!(
        markdown(html),
        "| A | B |\n| --- | --- |\n|  | right |\n| left | tail |\n\nAfter"
    );
}

#[test]
fn spans_retain_source_cells_without_inventing_expanded_values() {
    assert_eq!(
        markdown("<table><tr><th>A</th><th>B</th></tr><tr><td colspan='2'>wide</td></tr><tr><td rowspan='2'>tall</td><td>one</td></tr><tr><td>two</td></tr></table>"),
        "| A | B |\n| --- | --- |\n| wide |  |\n| tall | one |\n| two |  |"
    );
}

#[test]
fn ordinary_blocks_are_unchanged_and_tables_are_template_units() {
    let html = "<h2>Title</h2><p><strong>Bold</strong> <a href='/path'>Link</a></p><ul><li>Item</li></ul><blockquote><p>Quote</p></blockquote><pre><code>literal</code></pre>";
    assert_eq!(
        markdown(html),
        "## Title\n\n**Bold** [Link](https://example.test/path)\n\n- Item\n\n> Quote\n\n```\nliteral\n```"
    );
    let blocks = to_blocks(
        "<table><tr><th>A</th></tr><tr><td>one</td></tr></table>",
        "",
    );
    assert_eq!(blocks.len(), 1);
    let mut template = Template::new();
    template.fold(&blocks);
    template.fold(&blocks);
    assert_eq!(render(&blocks, Some(&template), 2), (String::new(), 0, 1));
}
