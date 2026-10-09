#!/usr/bin/env python3
"""Apply one named mutation to the tokenizer sources, by exact literal replacement.

Mutation controls that are themselves fragile are worse than none: a `sed` that matches nothing
reports a false pass, and one that half-matches reports a false failure. Every mutant here is a
literal `old` → `new` pair, and the script refuses to claim success unless the literal was found
exactly once.

Usage:  mutate.py <headless|dom> <mutant-name>     # edits the file in place
        mutate.py --list                            # names, for the driver script
"""

import sys

HEADLESS = "src/headless.rs"
DOM = "src/dom.rs"

# ── headless.rs ────────────────────────────────────────────────────────────────
HEADLESS_MUTANTS = {
    # The root must be decided once. With the guard gone, a second <html> replaces the first.
    "root_last_wins": (
        'None if tag == "html" && doc.document_element.is_none() => {',
        'None if tag == "html" => {',
    ),
    # A close tag must match an open element. Unconditional pop is the original defect.
    "close_pops_blindly": (
        """    if let Some(pos) = stack.iter().rposition(|(_, open)| open == tag) {
        stack.truncate(pos);
    }""",
        """    let _ = tag;
    stack.pop();""",
    ),
    # A quoted attribute value must be able to contain '>'.
    "tag_scan_ignores_quotes": (
        """            None => match c {
                b'"' | b'\\'' => quote = Some(c),
                b'>' => return Some((&b[start..j], j)),
                _ => {}
            },""",
        """            None => match c {
                b'>' => return Some((&b[start..j], j)),
                _ => {}
            },""",
    ),
    # Optional end tags: <li>a<li>b must be siblings.
    "no_implied_end_tags": (
        '        "li" => start == "li",',
        '        "li" => false,',
    ),
    "no_implied_p_close": (
        'if implied_end_tag(tag, open) || (open == "p" && closes_open_p(tag)) {',
        'if false {',
    ),
    # Character references.
    "no_entity_decoding": (
        "    if !input.contains('&') {\n        return input.to_string();\n    }",
        "    if true {\n        return input.to_string();\n    }",
    ),
    # Raw-text elements.
    "raw_text_as_markup": (
        "        if !self_close && is_raw_text(&tag) {",
        "        if false {",
    ),
    # The end of a raw-text region must respect the tag-name terminator.
    "raw_text_end_any_name": (
        "        if matches!(after, None | Some(b' ') | Some(b'\\t') | Some(b'\\n') | Some(b'\\r') | Some(b'/') | Some(b'>')) {",
        "        if true {",
    ),
    # Duplicate attributes: first wins.
    "duplicate_attrs_last_wins": (
        "            if el.attributes.get(&key).is_none() {",
        "            if true {",
    ),
    # The implied <html> root, where a top-level element arrives with no document yet.
    "no_implied_html_root": (
        """            if doc.document_element.is_none() {
                let html = doc.create_element("html");
                doc.document_element = Some(html);
            }""",
        "",
    ),
    # The implied <body>: without it, <p>a<p>b nests the second inside the first.
    "no_implied_body": (
        """    let body = doc.create_element("body");
    doc.append_child(root, body);
    body""",
        """    let _ = root;
    root""",
    ),
    # Whitespace collapsing.
    "no_whitespace_collapse": (
        """        if c.is_whitespace() {
            if !in_run {
                out.push(' ');
                in_run = true;
            }""",
        """        if c.is_whitespace() {
            if true {
                out.push(c);
                in_run = true;
            }""",
    ),
    # A response may be gzip even when the request said `identity`; python.org does exactly that.
    "no_content_decoding": (
        "    let body = decode_body(&body, &content_encoding)",
        "    let _ = &content_encoding;\n    let body = decode_body(&body, \"\")",
    ),
    # The literal <body> must not find itself when it is adopted.
    "body_finds_itself": (
        "fn last_element_with_tag_except(doc: &Document, tag: &str, skip: usize) -> Option<usize> {\n    doc.elements\n        .iter()\n        .enumerate()\n        .rev()\n        .find(|(idx, el)| *idx != skip && el.tag_name == tag)",
        "fn last_element_with_tag_except(doc: &Document, tag: &str, _skip: usize) -> Option<usize> {\n    doc.elements\n        .iter()\n        .enumerate()\n        .rev()\n        .find(|(_, el)| el.tag_name == tag)",
    ),
    # A '<' with no tag name after it is text, not the start of a tag.
    "bare_lt_starts_a_tag": (
        """        if j == name_start {
            // `<` that starts no tag — `a < b` in prose. Browsers emit the character; treating it
            // as the start of a tag eats the rest of the document.
            add_text(&mut doc, &stack, "<");
            i += 1;
            continue;
        }""",
        """        let _ = j;""",
    ),
}

# ── dom.rs ─────────────────────────────────────────────────────────────────────
DOM_MUTANTS = {
    # inner_text must not report the stylesheet and the bundles as page text.
    "inner_text_includes_non_rendered": (
        ".map(|c| !is_non_rendered(&c.tag_name))",
        ".map(|_| true)",
    ),
    # A block boundary is a word boundary.
    "no_block_separator": (
        "                        let is_block = child.map(|c| is_block_level(&c.tag_name)).unwrap_or(false);",
        "                        let is_block = false;",
    ),
    # The non-rendered list itself.
    "non_rendered_list_empty": (
        '''    matches!(
        tag,
        "script" | "style" | "template" | "head" | "title" | "meta" | "link" | "base"
    )''',
        "    let _ = tag;\n    false",
    ),
}

MUTANTS = {HEADLESS: HEADLESS_MUTANTS, DOM: DOM_MUTANTS}


def main() -> int:
    args = sys.argv[1:]
    if args == ["--list"]:
        for path, table in MUTANTS.items():
            for name in table:
                print(f"{path} {name}")
        return 0
    if len(args) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    path, name = args
    table = MUTANTS[path]
    if name not in table:
        print(f"unknown mutant {name!r}; known: {sorted(table)}", file=sys.stderr)
        return 2
    old, new = table[name]
    source = open(path, encoding="utf-8").read()
    count = source.count(old)
    if count != 1:
        print(f"mutant {name!r} matches {count} places; it must match exactly 1", file=sys.stderr)
        return 1
    open(path, "w", encoding="utf-8").write(source.replace(old, new, 1))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
