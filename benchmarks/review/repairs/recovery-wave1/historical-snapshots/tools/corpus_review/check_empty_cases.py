#!/usr/bin/env python3
"""Track the original 58 empty outputs without dropping unavailable pages."""
import argparse
import copy
import hashlib
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[2]
BASELINE = ROOT / 'benchmarks/review/repairs/live-replay-verified/manifest.json'
CURRENT = ROOT / 'benchmarks/review/repairs/coordinator-wave1/cut/live-replay/manifest.json'


def require(condition, message):
    if not condition:
        raise ValueError(message)


def descriptor(path):
    data = path.read_bytes()
    return dict(path=str(path.relative_to(ROOT)), bytes=len(data),
                sha256=hashlib.sha256(data).hexdigest())


def read_artifact(path, record):
    require(path.resolve().is_relative_to(ROOT), 'artifact outside repository')
    data = path.read_bytes()
    require(len(data) == record['bytes'] and hashlib.sha256(data).hexdigest() == record['sha256'],
            f'artifact bytes/hash differ: {path}')
    return data


def check(baseline_path, current_path, overrides=None):
    overrides = overrides or {}
    def load(path):
        return overrides[path] if path in overrides else json.loads(path.read_text())
    baseline = load(baseline_path)
    current = load(current_path)
    old_rows = [r for r in baseline['records'] if r['track'] == 'static']
    new_rows = [r for r in current['records'] if r['track'] == 'static']
    require(len(old_rows) == len(new_rows) == 1000, 'static row denominator changed')
    old = {r['id']: r for r in old_rows}
    new = {r['id']: r for r in new_rows}
    require(len(old) == len(new) == 1000 and old.keys() == new.keys(), 'static denominator changed')
    original = [r for r in old.values() if r.get('arms', {}).get('webfold', {}).get('baseline_empty')]
    require(len(original) == 58, 'original empty-output membership differs')
    triage = {}
    triage_descriptors = []
    for name, key in [('sol', 'cases'), ('luna', 'findings')]:
        path = ROOT / f'benchmarks/review/repairs/empty-triage-{name}.json'
        report = load(path)
        triage_descriptors.append(descriptor(path))
        for row in report[key]:
            require(row['id'] not in triage, 'duplicate triage ID')
            require(row['input'] == old[row['id']]['input'], 'triage input identity differs')
            require(isinstance(row['classification'], str) and row['classification'], 'missing classification')
            triage[row['id']] = row
    previously_empty = {r['id'] for r in original if r['arms']['webfold']['empty']}
    require(len(previously_empty) == 53 and set(triage) == previously_empty, '53-case triage coverage differs')
    rows = []
    for before in sorted(original, key=lambda r: int(r['id'])):
        record = new[before['id']]
        require(record.get('input') == before['input'], 'frozen input changed')
        require(record['acquisition_status'] == before['acquisition_status'] == 'converted', 'acquisition status changed')
        read_artifact(ROOT / record['input']['path'], record['input'])
        arm = record['arms']['webfold']
        output = arm['output']
        data = read_artifact(current_path.parent / output['path'], output)
        empty = not data.strip()
        require(arm['status'] == 'ok' and arm['exit_code'] == 0 and not arm['timed_out'], 'converter invocation failed')
        require(empty == arm['empty'], 'empty-output label differs from complete bytes')
        require(arm['baseline_empty'] is True, 'original empty-output identity lost')
        rows.append(dict(id=record['id'], url=record['base_url'], input=record['input'],
            output=dict(output, path=str((current_path.parent / output['path']).relative_to(ROOT))),
            remaining_empty=empty, previously_empty=before['arms']['webfold']['empty'],
            source_review=triage.get(record['id'], {}).get('classification', 'prior-nonempty-recovery'),
            quality_grade='anchor: source classification; output integrity tested; no independent gold'))
    remaining = [r['id'] for r in rows if r['remaining_empty']]
    newly_empty = [r['id'] for r in rows if r['remaining_empty'] and not r['previously_empty']]
    require(not newly_empty, 'a previous recovery became empty')
    return dict(schema=1, original_count=58, previous_remaining=53,
        remaining_empty_count=len(remaining), recovered_nonempty_count=58-len(remaining),
        remaining_empty_ids=remaining,
        newly_recovered_ids=[r['id'] for r in rows if r['previously_empty'] and not r['remaining_empty']],
        baseline_manifest=descriptor(baseline_path), current_manifest=descriptor(current_path),
        triage_reports=triage_descriptors, rows=rows,
        zero_empty_target_met=not remaining,
        interpretation='No unavailable, login, challenge, shell or blank input is removed from the original 58. Nonempty output is not proof of requested-content recovery.',
        quality_or_accuracy_score=None)


def controls(baseline_path, current_path):
    clean = json.loads(current_path.read_text())
    before = check(baseline_path, current_path)
    mutants = []
    for name in ('missing-row', 'duplicate-row', 'changed-input', 'empty-label', 'lost-original-membership'):
        mutant = copy.deepcopy(clean)
        selected = next(r for r in mutant['records'] if r['track'] == 'static'
                        and r.get('arms', {}).get('webfold', {}).get('baseline_empty'))
        if name == 'missing-row':
            mutant['records'].remove(selected)
        elif name == 'duplicate-row':
            mutant['records'].append(copy.deepcopy(selected))
        elif name == 'changed-input':
            selected['input']['sha256'] = '0' * 64
        elif name == 'empty-label':
            selected['arms']['webfold']['empty'] = not selected['arms']['webfold']['empty']
        else:
            selected['arms']['webfold']['baseline_empty'] = False
        mutants.append((name, {current_path: mutant}))
    path = ROOT / 'benchmarks/review/repairs/empty-triage-sol.json'
    report = json.loads(path.read_text())
    report['cases'].pop()
    mutants.append(('missing-triage-case', {path: report}))
    results = []
    for name, overrides in mutants:
        try:
            check(baseline_path, current_path, overrides)
        except ValueError as error:
            results.append(dict(control=name, rejected=True, reason=str(error)))
        else:
            raise ValueError(f'corruption survived: {name}')
    require(check(baseline_path, current_path) == before, 'restored result differs')
    return dict(controls=results, clean_and_restored_equal=True,
                meaning='In-memory manifest corruption; complete source/output artifacts still read on the real path.')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--baseline', type=Path, default=BASELINE)
    parser.add_argument('--current', type=Path, default=CURRENT)
    parser.add_argument('--report', type=Path)
    parser.add_argument('--require-zero-empty', action='store_true')
    parser.add_argument('--controls', action='store_true')
    args = parser.parse_args()
    try:
        result = check(args.baseline.resolve(), args.current.resolve())
        if args.controls:
            result['negative_controls'] = controls(args.baseline.resolve(), args.current.resolve())
        if args.report:
            require(not args.report.exists(), 'report destination already exists')
            args.report.write_text(json.dumps(result, indent=2) + '\n')
        print(json.dumps({k:v for k,v in result.items() if k not in ('rows',)}, indent=2))
        require(not args.require_zero_empty or result['zero_empty_target_met'],
                f"zero-empty target unmet: {result['remaining_empty_count']}/58 remain")
    except (ValueError, KeyError, OSError) as error:
        print(f'FAIL: {error}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
