#!/usr/bin/env python3
"""Replay repaired extraction against frozen pages without fetching or relabelling.

All 1,000 acquisition outcomes remain in the denominator. Only saved complete
HTML inputs are re-executed. Changed output, empty output and a successful
process exit are diagnostics; none is a general quality or accuracy score.
"""
from __future__ import annotations
import argparse
from collections import Counter
import json
from pathlib import Path
import sys
import capture

ROOT = capture.ROOT
LIVE = ROOT / 'benchmarks/review/live-pages'


def reference(path: Path) -> dict:
    path = path.resolve()
    if not path.is_relative_to(ROOT):
        raise ValueError('reference must remain within repository')
    data = path.read_bytes()
    return {'path': str(path.relative_to(ROOT)), 'bytes': len(data), 'sha256': capture.sha256(data)}


def read_reference(item: dict) -> bytes:
    return capture.artifact_data(ROOT, item)


def jobs():
    static_path = LIVE / 'static/manifest.json'
    static = json.loads(static_path.read_text())
    if not static['complete'] or len(static['cases']) != 1000:
        raise ValueError('static manifest must retain all 1,000 outcomes')
    if {int(row['id']) for row in static['cases']} != set(range(1, 1001)):
        raise ValueError('static IDs must retain every upstream row')
    result = []
    for row in static['cases']:
        job = {'track': 'static', 'id': row['id'], 'stage': 'captured',
               'acquisition_status': row['status']}
        if row['status'] == 'converted':
            html = LIVE / 'static' / row['input']['path']
            capture.artifact_data(LIVE / 'static', row['input'])
            old = row['arms']
            job.update(input=reference(html), base_url=row['http']['final_url'],
                       baseline={arm: reference(LIVE / 'static' / old[arm]['output']['path'])
                                 for arm in ('webfold', 'html-extractor')})
        result.append(job)
    for name, analysis in [('visual-v4', 'analysis'), ('visual-harsh', 'analysis-harsh')]:
        source = json.loads((LIVE / analysis / 'analysis.json').read_text())
        for row in source['records']:
            case = LIVE / name / str(row['id']).zfill(4)
            receipt = json.loads((case / 'receipt.json').read_text())
            for stage, html_name in [('before', 'rendered.html'), ('after', 'after.html')]:
                if not receipt['completeness'][stage]['html']:
                    raise ValueError('incomplete visual HTML is not replayable')
                capture.artifact_data(case, receipt['artifacts'][html_name])
                old_root = LIVE / analysis / 'visual' / str(row['id']).zfill(4) / stage
                result.append({'track': name, 'id': row['id'], 'stage': stage,
                               'acquisition_status': 'observed', 'input': reference(case / html_name),
                               'base_url': receipt['final_url'],
                               'baseline': {arm: reference(old_root / f'{arm}.md')
                                            for arm in ('webfold', 'html-extractor')}})
    if len(result) != 1048 or sum('input' in row for row in result) != 694:
        raise ValueError('replay inventory changed; inspect and explicitly revise protocol')
    return result


def verify(path: Path) -> dict:
    manifest = json.loads(path.read_text())
    expected = jobs()
    rows = manifest['records']
    if len(rows) != len(expected):
        raise ValueError('replay record denominator changed')
    if manifest['source_pin']['sha256'] != capture.sha256(read_reference(manifest['source_pin'])):
        raise ValueError('source pin changed')
    pin = json.loads(read_reference(manifest['source_pin']))
    capture.verify(ROOT / manifest['source_pin']['path'])
    # A frozen run pins the script version it executed. New checkout paths or
    # later verifier fixes must not require rewriting that historical receipt.
    try:
        read_reference(manifest['script'])
    except capture.CaptureError:
        script = manifest['script']
        capture.require_digest(script['sha256'], 'archived replay script')
        archived = dict(script, path='benchmarks/review/verification-scripts/' + script['sha256'] + '.py')
        read_reference(archived)
    if manifest['adapter']['sha256'] != pin['identities']['adapter']['sha256']:
        raise ValueError('adapter differs from source-bound checkpoint')
    failed = 0
    for actual, original in zip(rows, expected):
        for key, value in original.items():
            if actual.get(key) != value:
                raise ValueError(f'input/baseline/identity changed for {original["id"]}: {key}')
        if 'input' not in original:
            if 'arms' in actual:
                raise ValueError('failed acquisition was silently converted')
            continue
        read_reference(actual['input'])
        for arm in ('webfold', 'html-extractor'):
            old = read_reference(actual['baseline'][arm])
            outcome = actual['arms'][arm]
            expected_command = [manifest['adapter']['path'], arm, str(Path(pin['identities']['webfold']['root']) / actual['input']['path']), actual['base_url']]
            if outcome['command'] != expected_command:
                raise ValueError('replay command differs from input/arm/base identity')
            if outcome['status'] == 'ok' and (outcome['exit_code'] != 0 or outcome['timed_out']):
                raise ValueError('successful status disagrees with process result')
            output = capture.artifact_data(path.parent, outcome['output'])
            capture.artifact_data(path.parent, outcome['stderr'])
            if outcome['changed'] != (output != old) or outcome['empty'] != (not output.strip()):
                raise ValueError('output diagnostic differs from saved bytes')
            if outcome['status'] != 'ok':
                failed += 1
            if arm == 'html-extractor' and outcome['status'] == 'ok' and output != old:
                raise ValueError('unchanged comparator differs on frozen input')
    if manifest['quality_or_accuracy_score'] is not None:
        raise ValueError('replay is not an independent quality score')
    return {'records': len(rows), 'html_inputs': 694, 'failed_invocations': failed}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--adapter', type=Path)
    parser.add_argument('--source-pin', type=Path)
    parser.add_argument('--out', type=Path)
    parser.add_argument('--verify', type=Path)
    parser.add_argument('--controls', action='store_true')
    args = parser.parse_args()
    if args.verify:
        summary = verify(args.verify)
        if args.controls:
            import copy
            import tempfile
            data = json.loads(args.verify.read_text())
            mutants = []
            changed = copy.deepcopy(data); changed['records'].pop(); mutants.append(changed)
            changed = copy.deepcopy(data); changed['records'][0]['input']['sha256'] = '0'*64; mutants.append(changed)
            changed = copy.deepcopy(data); changed['adapter']['sha256'] = '0'*64; mutants.append(changed)
            changed = copy.deepcopy(data); changed['quality_or_accuracy_score'] = 1; mutants.append(changed)
            changed = copy.deepcopy(data); changed['script']['sha256'] = '0'*64; mutants.append(changed)
            changed = copy.deepcopy(data); changed['records'][0]['arms']['webfold']['command'][3] = 'https://wrong.test/'; mutants.append(changed)
            for mutant in mutants:
                with tempfile.NamedTemporaryFile(mode='w', suffix='.json', dir=args.verify.parent) as file:
                    json.dump(mutant, file); file.flush()
                    try:
                        verify(Path(file.name))
                    except (ValueError, capture.CaptureError):
                        continue
                    raise ValueError('replay identity/denominator mutant survived')
            summary['integrity_mutants_rejected'] = len(mutants)
        print(json.dumps(summary))
        return int(bool(summary['failed_invocations']))
    if not (args.adapter and args.source_pin and args.out):
        parser.error('--adapter, --source-pin and --out are required for a new replay')
    pin = args.source_pin.resolve()
    capture.verify(pin, check_source=True)
    adapter = args.adapter.resolve()
    identity = capture.binary_identity(adapter)
    saved_pin = json.loads(pin.read_text())
    if identity['sha256'] != saved_pin['identities']['adapter']['sha256']:
        raise ValueError('adapter is not the source-bound checkpoint binary')
    out = args.out.resolve()
    if out.exists() and any(out.iterdir()):
        raise ValueError('replay output must be new; historical evidence is immutable')
    out.mkdir(parents=True, exist_ok=True)
    records = jobs()
    report = {'schema': 1, 'adapter': identity, 'source_pin': reference(pin),
              'script': reference(Path(__file__)), 'records': records,
              'quality_or_accuracy_score': None,
              'meaning': 'Frozen-source repair replay; converter diagnostics only, no independent gold score.'}
    for index, row in enumerate(records, 1):
        if 'input' not in row:
            continue
        row['arms'] = {}
        html_path = ROOT / row['input']['path']
        read_reference(row['input'])
        for arm in ('webfold', 'html-extractor'):
            invocation = capture.invoke(adapter, arm, html_path, row['base_url'], 30)
            old = read_reference(row['baseline'][arm])
            prefix = f'{row["track"]}/{str(row["id"]).zfill(4)}/{row["stage"]}/{arm}'
            row['arms'][arm] = {'status': invocation['status'], 'exit_code': invocation['exit_code'],
                'timed_out': invocation['timed_out'], 'command': invocation['command'],
                'output': capture.artifact(out, prefix+'.md', invocation['stdout']),
                'stderr': capture.artifact(out, prefix+'.stderr', invocation['stderr']),
                'changed': invocation['stdout'] != old, 'empty': not invocation['stdout'].strip(),
                'baseline_empty': not old.strip()}
        if index % 50 == 0:
            print(f'REPLAY {index}/{len(records)}', flush=True)
    converted = [r for r in records if r['track']=='static' and 'arms' in r]
    report['summary'] = {'static_outcomes': dict(Counter(r['acquisition_status'] for r in records if r['track']=='static')),
        'static_converted': len(converted), 'visual_inputs': 48,
        'changed_static_webfold': sum(r['arms']['webfold']['changed'] for r in converted),
        'baseline_empty_static_webfold': sum(r['arms']['webfold']['baseline_empty'] for r in converted),
        'repaired_empty_static_webfold': sum(r['arms']['webfold']['empty'] for r in converted),
        'newly_empty_static_ids': [r['id'] for r in converted if not r['arms']['webfold']['baseline_empty'] and r['arms']['webfold']['empty']],
        'recovered_nonempty_static_ids': [r['id'] for r in converted if r['arms']['webfold']['baseline_empty'] and not r['arms']['webfold']['empty']]}
    path = out / 'manifest.json'
    path.write_text(json.dumps(report, indent=2, ensure_ascii=False)+'\n')
    print(json.dumps(report['summary'], indent=2))
    verified = verify(path)
    return int(bool(verified['failed_invocations']))


if __name__ == '__main__':
    try:
        raise SystemExit(main())
    except (ValueError, capture.CaptureError) as error:
        print(f'FAIL: {error}', file=sys.stderr)
        raise SystemExit(1)
