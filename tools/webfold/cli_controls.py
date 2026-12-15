#!/usr/bin/env python3
"""Check CLI transport failures and reject a finite ignored-status mutant."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

root = Path(__file__).resolve().parents[2]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--receipt', type=Path)
receipt = parser.parse_args().receipt
rows = []
with tempfile.TemporaryDirectory(prefix='webfold-cli-controls-') as directory:
    copy = Path(directory)
    for name in ('Cargo.toml', 'Cargo.lock', 'build.rs'):
        shutil.copy2(root / name, copy / name)
    for name in ('src', 'crates', 'assets', 'proof', 'tests', 'tools'):
        shutil.copytree(root / name, copy / name, ignore=shutil.ignore_patterns('.lake', '__pycache__'))
    (copy / '.cargo').mkdir()
    shutil.copy2(root / '.cargo/config.toml', copy / '.cargo/config.toml')
    source = copy / 'src/cli/document.rs'
    clean = source.read_text()
    command = ['cargo', 'test', '--locked', '--test', 'cli_review']
    env = dict(os.environ, CARGO_TARGET_DIR=str(root / 'target' / 'review-controls'))

    def run(name, expected):
        result = subprocess.run(command, cwd=copy, env=env, capture_output=True, text=True, timeout=180)
        output = result.stdout + result.stderr
        passed = result.returncode == expected and (
            'assertion `left == right` failed' in output if expected else '3 passed; 0 failed' in output)
        rows.append(dict(control=name, command=command, exit=result.returncode, output=output, passed=passed))
        if not passed:
            raise RuntimeError(f'{name} failed: {output}')
        print(f'PASS: {name}, exit {result.returncode}', flush=True)

    run('clean-before', 0)
    old = 'if !out.status.success() {'
    assert clean.count(old) == 1, 'unique transport status guard required'
    source.write_text(clean.replace(old, 'if false {'))
    try:
        run('ignored-curl-status', 101)
    finally:
        source.write_text(clean)
    run('clean-after', 0)
    if receipt:
        receipt.write_text(json.dumps(dict(schema=1, rows=rows,
            source_sha256=hashlib.sha256(source.read_bytes()).hexdigest()), indent=2) + '\n')
print('PASS: CLI transport status mutant rejected; clean restored', flush=True)
