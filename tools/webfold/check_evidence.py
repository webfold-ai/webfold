#!/usr/bin/env python3
"""Fail-closed consistency gate for the pinned 54-fixture HTML receipt.

This validates recorded counters and samples, not the converter outputs. The
upstream substring oracle and the provenance trust boundary remain explicit.
"""
import argparse
import copy
import hashlib
import json
import math
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
DEFAULT = ROOT / 'proof/verification.json'
CONTRACT = '24ae05a9a3396c990ffb00a0175a384b4e51b1256adae08e88d8874eb982e2f8'


def require(ok, message):
    if not ok:
        raise ValueError(message)


def median(values):
    return sorted(values)[(len(values) - 1) // 2]


def validate(payload):
    report = payload.get('benchmark', {}).get('report', payload)
    require(report['schema'] == 2, 'schema must be 2')
    require(report['fixtures'] == 54, 'expected 54 fixtures')
    require(report['warmup'] == 2 and report['samples'] == 7 and
            report['hot_iterations_per_sample'] == 50, 'sampling contract changed')
    rows = report['rows']
    require(len(rows) == 108, 'expected 108 paired rows')
    seen = set()
    by_tool = {tool: [] for tool in ('webfold', 'html-extractor')}
    for row in rows:
        tool, fixture = row['tool'], row['fixture']
        require(tool in by_tool and isinstance(fixture, str), 'unknown tool/fixture')
        require((tool, fixture) not in seen, 'duplicate row')
        seen.add((tool, fixture))
        by_tool[tool].append(row)
        for key in ('input_bytes', 'output_bytes'):
            require(type(row[key]) is int and row[key] >= 0, 'invalid byte count')
        q = row['quality']
        for key in ('expected_found', 'expected_total', 'forbidden_absent', 'forbidden_total'):
            require(type(q[key]) is int and q[key] >= 0, 'invalid quality counter')
        require(q['expected_found'] == q['expected_total'] and
                q['forbidden_absent'] == q['forbidden_total'], 'quality assertion failed')
        total = q['expected_total'] + q['forbidden_total']
        require(q['score'] == 1.0 if total else q['score'] is None, 'invalid score/coverage')
        for samples, summary in (('hot_us_per_conversion', 'hot_median_us'),
                                 ('cold_ms_per_process', 'cold_median_ms')):
            values = row[samples]
            require(len(values) == 7, 'sample count changed')
            require(all(type(v) in (int, float) and math.isfinite(v) and v > 0
                        for v in values), 'invalid timing sample')
            require(row[summary] == median(values), 'median does not match raw samples')
    summary = {}
    for tool, selected in by_tool.items():
        contract = sorted((r['fixture'], r['input_bytes'], r['quality']['expected_total'],
                           r['quality']['forbidden_total']) for r in selected)
        digest = hashlib.sha256(json.dumps(contract, separators=(',', ':')).encode()).hexdigest()
        require(digest == CONTRACT, 'fixture identity/denominators changed')
        scored = sum(r['quality']['score'] is not None for r in selected)
        require(scored == 52, 'expected 52 scored fixtures')
        require(sum(r['quality']['expected_total'] for r in selected) == 121 and
                sum(r['quality']['forbidden_total'] for r in selected) == 90,
                'expected 211 assertions')
        summary[tool] = dict(fixtures=len(selected), scored=scored,
                            hot_us=median([r['hot_median_us'] for r in selected]),
                            fresh_process_ms=median([r['cold_median_ms'] for r in selected]))
    return summary


def controls(payload):
    validate(payload)
    mutations = []
    for name in ('missing', 'duplicate', 'failed', 'unscored', 'counter', 'timing', 'nan', 'fixture'):
        bad = copy.deepcopy(payload)
        report = bad['benchmark']['report']
        row = report['rows'][0]
        if name == 'missing': report['rows'].pop()
        elif name == 'duplicate': report['rows'][1] = copy.deepcopy(row)
        elif name == 'failed': row['quality']['expected_found'] -= 1
        elif name == 'unscored': row['quality']['score'] = None
        elif name == 'counter': row['quality']['expected_total'] = -1
        elif name == 'timing': row['hot_median_us'] *= 2
        elif name == 'nan': row['hot_us_per_conversion'][0] = float('nan')
        elif name == 'fixture': row['fixture'] = 'invented.html'
        mutations.append((name, bad))
    with tempfile.TemporaryDirectory(prefix='webfold-evidence-controls-') as tmp:
        path = Path(tmp) / 'receipt.json'
        for name, bad in mutations:
            path.write_text(json.dumps(bad))
            result = subprocess.run([sys.executable, __file__, '--receipt', str(path)],
                                    capture_output=True, text=True, timeout=5)
            require(result.returncode == 1 and 'EVIDENCE FAIL:' in result.stderr,
                    f'{name} mutant was not rejected by the gate')
            print(f'PASS: {name} receipt mutant RED')
    validate(payload)
    print('PASS: clean receipt restored GREEN')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--receipt', type=Path, default=DEFAULT)
    parser.add_argument('--controls', action='store_true')
    args = parser.parse_args()
    try:
        payload = json.loads(args.receipt.read_text())
        if args.controls:
            controls(payload)
        else:
            print('EVIDENCE PASS:', json.dumps(validate(payload), sort_keys=True))
    except (ValueError, KeyError, TypeError, OSError) as error:
        print(f'EVIDENCE FAIL: {error}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
