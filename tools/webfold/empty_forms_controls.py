#!/usr/bin/env python3
"""Reject removal of multipart page-wrapper recognition; restore exact bytes."""
import argparse
import fcntl
import hashlib
import json
from pathlib import Path
import re
import subprocess
import time

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / 'src/crates/webfold-core/src/html_extract/content.rs'
RECEIPT = ROOT / 'benchmarks/review/repairs/empty-wave1/forms-controls.json'
ANCHOR = 'if id.eq_ignore_ascii_case("Form")\n'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--receipt', type=Path, default=RECEIPT)
    args = parser.parse_args()
    rows = []
    command = ['cargo', 'test', '--locked', '--test', 'empty_forms_review']

    def gate(label, expected):
        start = time.monotonic()
        result = subprocess.run(command, cwd=ROOT, capture_output=True, timeout=180)
        output = (result.stdout + result.stderr).decode(errors='replace')
        green = bool(re.search(r'test result: ok\. [1-9]\d* passed; 0 failed', output))
        red = 'test result: FAILED' in output and 'panicked at ' in output and 'error[E' not in output
        passed = result.returncode == expected and (red if expected else green)
        rows.append(dict(control=label, command=command, exit_code=result.returncode,
                         expected_exit=expected, passed=passed, output=output,
                         wall_seconds=time.monotonic() - start))
        if not passed:
            raise RuntimeError(f'{label}: required exit {expected} and nonempty test result\n{output}')

    with open('/tmp/webfold-repair-cargo.lock', 'a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        original = SOURCE.read_bytes()
        clean = original.decode()
        try:
            gate('clean-before', 0)
            if clean.count(ANCHOR) != 1:
                raise ValueError('page-wrapper source anchor is not unique')
            SOURCE.write_text(clean.replace(ANCHOR, 'if false && id.eq_ignore_ascii_case("Form")\n'))
            gate('wrapper-recognition-disabled', 101)
            SOURCE.write_bytes(original)
            gate('clean-restored', 0)
        finally:
            SOURCE.write_bytes(original)
            args.receipt.parent.mkdir(parents=True, exist_ok=True)
            args.receipt.write_text(json.dumps(dict(schema=1, rows=rows,
                source_sha256=hashlib.sha256(original).hexdigest(),
                restored_byte_identical=SOURCE.read_bytes() == original), indent=2) + '\n')
    print('PASS: wrapper recognition fault rejected; exact source bytes restored')


if __name__ == '__main__':
    main()
