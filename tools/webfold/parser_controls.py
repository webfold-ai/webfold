#!/usr/bin/env python3
"""Disposable parser fault injection; every mutant must reach a regression assertion."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

root = Path(__file__).resolve().parents[2]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--receipt', type=Path)
receipt = parser.parse_args().receipt
rows = []
with tempfile.TemporaryDirectory(prefix='webfold-parser-controls-') as directory:
    copy = Path(directory)
    for name in ('Cargo.toml', 'Cargo.lock', 'build.rs'):
        shutil.copy2(root / name, copy / name)
    for name in ('src', 'crates', 'assets', 'proof', 'tests', 'tools'):
        shutil.copytree(root / name, copy / name, ignore=shutil.ignore_patterns('.lake', '__pycache__'))
    (copy / '.cargo').mkdir()
    shutil.copy2(root / '.cargo/config.toml', copy / '.cargo/config.toml')
    source = copy / 'src/crates/webfold-core/src/html_extract.rs'
    scanner = copy / 'src/crates/webfold-core/src/html_extract/scan.rs'
    content = copy / 'src/crates/webfold-core/src/html_extract/content.rs'
    url = copy / 'src/crates/webfold-core/src/html_extract/url.rs'
    originals = {path: path.read_bytes() for path in (source, scanner, content, url)}
    env = dict(os.environ, CARGO_TARGET_DIR=str(root / 'target' / 'review-controls'))
    command = ['cargo', 'test', '--locked', '--test', 'parser_review']
    def run(name, expected, assertion=None):
        start = time.monotonic()
        result = subprocess.run(command, cwd=copy, env=env, text=True, capture_output=True, timeout=180)
        elapsed = time.monotonic() - start
        log = Path('/tmp') / f'webfold-parser-{name}.log'
        output = result.stdout + result.stderr
        log.write_text(output)
        passed = result.returncode == expected and (
            f'test {assertion} ... FAILED' in output
            and 'panicked at tests/parser_review.rs:' in output
            and 'assertion `left == right` failed' in output
            if expected else '8 passed; 0 failed' in output)
        row = dict(control=name, command=command, cwd=str(copy), exit=result.returncode, expected_exit=expected, elapsed_seconds=elapsed, passed=passed, log=str(log))
        rows.append(row)
        print(f'{"PASS" if passed else "FAIL"}: {name}, exit {result.returncode}', flush=True)
        if not passed:
            raise RuntimeError(f'{name} did not produce the required result: {log}')
    run('copy-clean-before', 0)
    cases = [
        ('hidden-descendant', content,
         '.rposition(|frame| eqi(frame.tag.as_bytes(), tag))?', '.position(|frame| eqi(frame.tag.as_bytes(), tag))?',
         'hidden_subtrees_keep_same_tag_descendants_contained'),
        ('quoted-terminator', scanner, '    let mut quote = None;', "    return bytes[from..].iter().position(|&byte| byte == b'>').map(|pos| from + pos);\n    let mut quote = None;",
         'tag_terminators_respect_quoted_attribute_values'),
        ('tag-case', source, '.any(u8::is_ascii_uppercase)', '.any(|_| false)',
         'tag_names_preserve_structure_without_ascii_case_differences'),
        ('rawtext-boundary', source, 'rawtext_end(b, i, end).unwrap_or(n)', "b[i..].windows(end.len()).position(|w| w == end).map(|p| i + p).unwrap_or(n)",
         'raw_text_close_requires_a_tag_name_delimiter'),
        ('hidden-hydration', source, '''if eqi(tag, b"script")
                        && allow_hydration
                        && w.containment.allows_hydration()
                        && !is_hidden_element(attr_region)''', 'if eqi(tag, b"script")',
         'hidden_scripts_do_not_supply_hydration_content'),
        ('hidden-form', content, '                tag == b"body" || tag == b"html",',
         '                true,',
         'hidden_subtrees_keep_same_tag_descendants_contained'),
        ('origin-root-join', url, '.rfind(\'/\').map_or("/", |p| &base.path[..=p]);',
         '.rfind(\'/\').map_or("/", |p| if p == 0 { "//" } else { &base.path[..=p] });',
         'relative_references_join_the_base_directory_once'),
        ('query-reference', url, "let (path, query) = without_fragment\n        .split_once('?')\n        .map_or((without_fragment, None), |(p, q)| (p, Some(q)));",
         "let (path, query) = without_fragment\n        .split_once('\\0')\n        .map_or((without_fragment, None), |(p, q)| (p, Some(q)));",
         'query_fragment_and_explicit_scheme_references_keep_their_contract'),
        ('scheme-preservation', url, ' || scheme(href).is_some()', ' || false',
         'query_fragment_and_explicit_scheme_references_keep_their_contract'),
    ]
    for name, path, before, after, assertion in cases:
        clean = originals[path].decode()
        assert clean.count(before) == 1, (name, clean.count(before))
        path.write_text(clean.replace(before, after))
        try:
            run(name, 101, assertion)
        finally:
            path.write_bytes(originals[path])
        assert path.read_bytes() == originals[path], 'restored source bytes changed'
        run(name + '-restored', 0)
    run('copy-clean-after', 0)
    for row in rows:
        row['output'] = Path(row['log']).read_text()
    assert all(path.read_bytes() == clean for path, clean in originals.items())
    if receipt:
        receipt.parent.mkdir(parents=True, exist_ok=True)
        receipt.write_text(json.dumps(dict(schema=1, rows=rows, source_sha256={str(path.relative_to(copy)): hashlib.sha256(path.read_bytes()).hexdigest() for path in originals}), indent=2) + '\n')
print('PASS: nine parser mutants rejected and clean restored', flush=True)
