use webfold::document::{convert_bytes, convert_streaming, DocumentCache};

fn assert_paths(input: &[u8], expected: &str) {
    assert_eq!(convert_bytes("csv", input).unwrap(), expected);
    let mut streamed = Vec::new();
    convert_streaming("csv", input, &mut streamed).unwrap();
    assert_eq!(String::from_utf8(streamed).unwrap(), expected);
    let mut cache = DocumentCache::new();
    for _ in 0..2 {
        let mut cached = Vec::new();
        cache.convert(7, "csv", input, &mut cached).unwrap();
        assert_eq!(String::from_utf8(cached).unwrap(), expected);
    }
    assert_eq!(cache.hits(), 1);
}

#[test]
fn multiline_cells_are_single_markdown_cells() {
    assert_paths(
        b"a,b\n\"one\ntwo\r\nthree\rfour|five\",x\n",
        "| a | b |\n| --- | --- |\n| one<br>two<br>three<br>four\\|five | x |\n",
    );
}

#[test]
fn lone_cr_is_a_record_boundary_and_limits_delimiter_detection() {
    assert_paths(
        b"a;b\rx,y,z;q\r",
        "| a | b |\n| --- | --- |\n| x,y,z | q |\n",
    );
}

#[test]
fn cached_empty_cells_and_rows_keep_their_positions() {
    assert_paths(
        b"a,b,c\nx,,z\n,,\n,y,\n",
        "| a | b | c |\n| --- | --- | --- |\n| x |  | z |\n|  |  |  |\n|  | y |  |\n",
    );
}

#[test]
fn header_only_and_empty_quoted_cell_have_complete_rows() {
    assert_paths(b"a,b", "| a | b |\n| --- | --- |\n");
    assert_paths(b"\"\"", "|  |\n| --- |\n");
    assert_paths(b"", "");
}

#[test]
fn ragged_rows_do_not_expand_to_a_cartesian_grid() {
    let header = vec!["h"; 128].join(",");
    let input = format!("{header}\n{}", "x\n".repeat(128));
    let expected = format!(
        "| {} |\n{}",
        vec!["h"; 128].join(" | "),
        "| x |\n".repeat(128)
    );
    assert_paths(input.as_bytes(), &expected);
    assert!(expected.len() <= input.len() * 4);
}
