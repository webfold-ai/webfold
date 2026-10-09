#!/usr/bin/env python3
"""Replay the review's extraction counterexamples through the real CLI.

An exit of 1 means a counterexample remains. This is an open correctness gate,
separate from the currently passing regression suite. It performs no network I/O.
"""
import argparse
import json
from pathlib import Path
import subprocess
import tempfile

CASES = (
    ('nested_hidden', '<div hidden><div>hidden inner</div>SECRET</div><p>visible</p>', 'visible'),
    ('quoted_delimiter', '<p title="a > b">visible</p>', 'visible'),
    ('case_heading', '<H1>Title</H1><P>Text</P>', '# Title\n\nText'),
    ('rawtext_boundary', '<script>hidden</scripture>SECRET</script><p>visible</p>', 'visible'),
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, default=Path('target/release/webfold'))
    args = parser.parse_args()
    binary = args.binary.resolve()
    results = []
    with tempfile.TemporaryDirectory(prefix='webfold-parser-review-') as tmp:
        path = Path(tmp) / 'input.html'
        for name, html, expected in CASES:
            path.write_text(html)
            try:
                run = subprocess.run([str(binary), 'md', str(path)], text=True,
                                     capture_output=True, timeout=5)
                results.append(dict(case=name, html=html, expected=expected,
                                    actual=run.stdout.strip(), exit=run.returncode,
                                    passed=run.returncode == 0 and run.stdout.strip() == expected))
            except (OSError, subprocess.TimeoutExpired) as error:
                results.append(dict(case=name, passed=False, error=str(error)))
    print(json.dumps(dict(binary=str(binary), cases=results,
                         passed=sum(r['passed'] for r in results), total=len(results)), indent=2))
    return 0 if all(row['passed'] for row in results) else 1


if __name__ == '__main__':
    raise SystemExit(main())
