#!/usr/bin/env python3
"""Isolated real-adapter fault injection and restored-source verification."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[2]
TOOL = ROOT / 'tools/corpus_review'


def run_controls(receipt):
    rows = []
    with tempfile.TemporaryDirectory(prefix='webfold-corpus-adapter-controls-') as directory:
        copy = Path(directory)
        for name in ('Cargo.toml', 'Cargo.lock', 'main.rs'):
            shutil.copy2(TOOL / name, copy / name)
        manifest = copy / 'Cargo.toml'
        manifest.write_text(manifest.read_text().replace('path = "../.."', f'path = "{ROOT}"'))
        (copy / '.cargo').mkdir()
        shutil.copy2(ROOT / '.cargo/config.toml', copy / '.cargo/config.toml')
        source = copy / 'main.rs'
        clean = source.read_bytes()
        command = ['cargo', 'test', '--offline', '--locked', '--manifest-path', str(manifest)]
        env = dict(os.environ, CARGO_TARGET_DIR=str(ROOT / 'target/corpus-controls'))

        def run(name, expected_exit, assertion=None):
            start = time.monotonic()
            try:
                result = subprocess.run(command, cwd=ROOT, env=env, capture_output=True, text=True, timeout=180)
            except subprocess.TimeoutExpired as error:
                raise RuntimeError(f'{name}: timeout is inconclusive') from error
            output = result.stdout + result.stderr
            passed = result.returncode == expected_exit
            if expected_exit:
                passed = passed and 'assertion `left == right` failed' in output and assertion in output
            else:
                passed = passed and '3 passed; 0 failed' in output
            rows.append(dict(control=name, command=command, expected_exit=expected_exit,
                             exit=result.returncode, elapsed_seconds=time.monotonic() - start,
                             passed=passed, output=output))
            print(f'{"PASS" if passed else "FAIL"}: {name}, exit {result.returncode}', flush=True)
            if not passed:
                raise RuntimeError(f'{name}: required finite test result missing\n{output[-5000:]}')

        try:
            run('clean-before', 0)
            mutants = [
                ('length-only-output', '.write_all(converted.markdown.as_bytes())',
                 '.write_all(converted.markdown.len().to_string().as_bytes())',
                 'complete_markdown_bytes_and_explicit_base_are_preserved'),
                ('missing-diagnostic', 'diagnostic: result.error_reason.map(|reason| reason.to_string()),',
                 'diagnostic: None,',
                 'comparator_uses_real_extraction_and_preserves_successful_empty_results'),
            ]
            for name, before, after, assertion in mutants:
                text = clean.decode()
                if text.count(before) != 1:
                    raise RuntimeError(f'{name}: source mutation anchor changed')
                source.write_text(text.replace(before, after))
                try:
                    run(name, 101, assertion)
                finally:
                    source.write_bytes(clean)
            run('clean-after', 0)
        finally:
            source.write_bytes(clean)
            if source.read_bytes() != clean:
                raise RuntimeError('source restoration failed')
            if receipt:
                receipt.parent.mkdir(parents=True, exist_ok=True)
                receipt.write_text(json.dumps(dict(schema=1, rows=rows,
                    adapter_source_sha256=hashlib.sha256(clean).hexdigest()), indent=2) + '\n')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--receipt', type=Path)
    args = parser.parse_args()
    try:
        run_controls(args.receipt)
    except (OSError, RuntimeError) as error:
        print(f'ADAPTER CONTROL FAIL: {error}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
