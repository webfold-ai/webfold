#!/usr/bin/env python3
"""Compile finite table mutants in a disposable crate and require named assertions.

Twelve parser faults: nine in `table.rs`, two in the `<pre>` code path of `content.rs`, and
the byline retention policy at the `content.rs` exclusion site.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--receipt', type=Path)
    args = parser.parse_args()
    rows = []
    with tempfile.TemporaryDirectory(prefix='webfold-table-controls-') as directory:
        copy = Path(directory)
        for name in ('Cargo.toml', 'Cargo.lock', 'build.rs'):
            shutil.copy2(ROOT / name, copy / name)
        for name in ('src', 'crates', 'assets', 'proof', 'tests', 'tools'):
            shutil.copytree(ROOT / name, copy / name, ignore=shutil.ignore_patterns('.lake', '__pycache__'))
        (copy / '.cargo').mkdir()
        shutil.copy2(ROOT / '.cargo/config.toml', copy / '.cargo/config.toml')
        source = copy / 'src/crates/webfold-core/src/html_extract/table.rs'
        clean = source.read_bytes()
        pre_source = copy / 'src/crates/webfold-core/src/html_extract/content.rs'
        pre_clean = pre_source.read_bytes()
        originals = {source: clean, pre_source: pre_clean}
        command = ['cargo', 'test', '--locked', '--test', 'corpus_review']
        env = dict(os.environ, CARGO_TARGET_DIR=str(ROOT / 'target/corpus-table-controls'))

        def run(name, exit_code, assertion=None):
            start = time.monotonic()
            result = subprocess.run(command, cwd=copy, env=env, text=True, capture_output=True, timeout=180)
            output = result.stdout + result.stderr
            passed = result.returncode == exit_code
            passed = passed and (f'test {assertion} ... FAILED' in output and 'assertion `left == right` failed' in output
                                if exit_code else (f'test {assertion} ... ok' in output
                                                   if assertion else '14 passed; 0 failed' in output))
            rows.append(dict(control=name, exit=result.returncode, expected_exit=exit_code,
                             command=command.copy(), elapsed_seconds=time.monotonic() - start, passed=passed, output=output))
            print(f'{"PASS" if passed else "FAIL"}: {name}, exit {result.returncode}', flush=True)
            if not passed:
                raise RuntimeError(f'{name}: finite named assertion result missing\n{output[-5000:]}')

        mutants = [
            ('separator', 'write_row(&mut output, (0..width).map(|_| "---"));', '',
             'column_headers_and_rows_form_one_contiguous_table_block'),
            ('row-key-promotion', '.all(|cell| cell.header)', '.any(|cell| cell.header)',
             'row_keys_and_headerless_rows_stay_in_the_body'),
            ('empty-cell-loss', 'table.row.push(cell);', 'if !cell.md.is_empty() { table.row.push(cell); }',
             'ragged_rows_and_empty_cells_keep_source_positions'),
            ('unbounded-padding', 'grid_slots.is_some_and(|slots| slots <= budget)', 'true',
             'excessive_rectangular_padding_keeps_unpadded_rows_and_links'),
            ('pipe-escape', "if c == '|' || (c == '\\\\' && !code)", "if false || (c == '\\\\' && !code)",
             'literal_pipes_and_backslashes_do_not_create_columns'),
            ('nested-cell-loss', '.map(|cell| cell.md.as_str())\n                .collect',
             '.map(|cell| cell.md.as_str()).take(1)\n                .collect',
             'nested_tables_keep_content_without_claiming_nested_grid_fidelity'),
            ('hidden-slot-loss', 'self.start_table_cell(tag == b"th");\n                self.finish_table_cell();', '',
             'hidden_rows_cells_and_tables_follow_exclusion_policy'),
            ('cell-heading-loss', '"#".repeat(level as usize)', '"".repeat(level as usize)',
             'headings_inside_cells_keep_markers_without_reclassifying_tables'),
            ('cell-list-order-loss', 'self.ordered.push(tag == b"ol");', 'self.ordered.push(false);',
             'cell_list_markers_follow_local_ordered_context'),
        ]
        try:
            run('clean-before', 0)
            for name, before, after, assertion in mutants:
                text = clean.decode()
                if text.count(before) != 1:
                    raise RuntimeError(f'{name}: unique mutation anchor changed')
                source.write_text(text.replace(before, after))
                try:
                    run(name, 101, assertion)
                finally:
                    source.write_bytes(clean)
                run(name + '-restored', 0)
            run('clean-after', 0)
            command[:] = ['cargo', 'test', '--locked', '--test', 'firecrawl_compat',
                          'standard_conversions::test_pre_code_source_whitespace_is_preserved', '--', '--exact']
            pre_assertion = 'standard_conversions::test_pre_code_source_whitespace_is_preserved'
            run('code-clean-before', 0, pre_assertion)
            anchor = "if !w.cur.ends_with('\\n') {"
            if pre_clean.decode().count(anchor) != 1:
                raise RuntimeError('unique pre mutation anchor changed')
            for name, replacement in [('extra-code-LF', 'if true {'), ('missing-code-LF', 'if false {')]:
                pre_source.write_text(pre_clean.decode().replace(anchor, replacement))
                try:
                    run(name, 101, pre_assertion)
                finally:
                    pre_source.write_bytes(pre_clean)
                run(name + '-restored', 0, pre_assertion)
            # `byline-retained` is the byline policy, not a repaired defect: the exclusion set
            # lists `byline` and `RETAINED_CLASS_TOKENS` vetoes it, so retiring the veto makes the
            # site drop the author line the reference extraction drops. `p.byline` carries no
            # content.rs-side witness in `corpus_review`, and the three `recorded()` cases of
            # `visibility_policy_review` read `benchmarks/review/`, which this disposable crate does
            # not hold, so the byline rows run the one named case that is self-contained. A filter
            # that matched nothing would print no `ok` line and fail `run`, so the row is not vacuous.
            command[:] = ['cargo', 'test', '--locked', '--test', 'visibility_policy_review',
                          'visibility_byline_class_is_retained', '--', '--exact']
            byline_assertion = 'visibility_byline_class_is_retained'
            run('byline-clean-before', 0, byline_assertion)
            anchor = 'const RETAINED_CLASS_TOKENS: [&str; 1] = ["byline"];'
            if pre_clean.decode().count(anchor) != 1:
                raise RuntimeError('unique byline policy anchor changed')
            pre_source.write_text(pre_clean.decode().replace(anchor, anchor.replace('"byline"', '"byline-retired"')))
            try:
                run('byline-retained', 101, byline_assertion)
            finally:
                pre_source.write_bytes(pre_clean)
            run('byline-retained-restored', 0, byline_assertion)
            command[:] = ['cargo', 'test', '--locked', '--test', 'corpus_review']
            run('all-sources-restored', 0)
        finally:
            for path, original in originals.items():
                path.write_bytes(original)
            restored = {str(path.relative_to(copy)): hashlib.sha256(path.read_bytes()).hexdigest()
                        for path in originals}
            expected = {str(path.relative_to(copy)): hashlib.sha256(original).hexdigest()
                        for path, original in originals.items()}
            if restored != expected:
                raise RuntimeError('restored source hashes differ from clean source')
            if args.receipt:
                args.receipt.parent.mkdir(parents=True, exist_ok=True)
                args.receipt.write_text(json.dumps(dict(schema=1, source_sha256=hashlib.sha256(clean).hexdigest(),
                                                       source_files_sha256=expected, restored_sha256=restored,
                                                       rows=rows), indent=2) + '\n')
    print('PASS: nine table, two code and one byline faults rejected and clean source restored')


if __name__ == '__main__':
    main()
