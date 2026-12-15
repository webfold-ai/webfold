#!/usr/bin/env python3
"""Verify frozen repaired capture references and durable binary/source archives.

SHA-256 binding provides integrity against the recorded pins, not authentication,
reproducible-build evidence, or an extraction quality score. No adapter is run.
"""
from __future__ import annotations
import argparse
import copy
import gzip
import io
import json
from pathlib import Path
import sys
import zipfile
import capture
import replay_repairs

ROOT = capture.ROOT
DEFAULT = ROOT / 'benchmarks/review/repairs/provenance.json'
CAPTURE_KEYS = ('corpus_final', 'live_replay')


def require(condition, message):
    if not condition:
        raise ValueError(message)


def archive_bytes(descriptor, overrides):
    path = descriptor['path']
    if path not in overrides:
        return capture.artifact_data(ROOT, descriptor)
    data = overrides[path]
    require(len(data) == descriptor['bytes'] and capture.sha256(data) == descriptor['sha256'],
            'archive hash or byte count mismatch')
    return data


def verify(record, overrides=None, check_current=True, repin=None):
    overrides = overrides or {}
    if repin is not None:
        bundle = repin.get('bundle') or {}
        index = ROOT / bundle.get('path', '') / 'index.json'
        require(index.is_file() and capture.sha256(index.read_bytes()) == bundle.get('index_sha256'),
                'the reviewed bundle changed since the re-pin')
        require((repin.get('normalization') or {}).get('rule'), 'the re-pin records no normalization rule')
    require(record['schema'] == 1, 'unsupported provenance schema')
    manifests = {}
    for key in CAPTURE_KEYS:
        descriptor = record['manifests'][key]
        path = Path(descriptor['path'])
        require(path.name == 'manifest.json' and not path.is_absolute()
                and '..' not in path.parts
                and path.is_relative_to('benchmarks/review/repairs'),
                f'{key} manifest must be a retained repair capture')
        manifests[key] = json.loads(capture.artifact_data(ROOT, descriptor))
    corpus, replay = manifests['corpus_final'], manifests['live_replay']
    adapter = capture.adapter_core(corpus['identities']['adapter'])
    require(record['adapter']['identity'] == adapter == capture.adapter_core(corpus['adapter'])
            == capture.adapter_core(replay['adapter']), 'adapter identities disagree')
    require(replay['source_pin'] == record['manifests']['corpus_final'], 'replay source pin differs')
    binary_descriptor = record['adapter']['archive']
    require(binary_descriptor['encoding'] == 'gzip', 'adapter archive encoding differs')
    compressed = archive_bytes(binary_descriptor, overrides)
    with gzip.GzipFile(fileobj=io.BytesIO(compressed)) as file:
        inflated = file.read(adapter['bytes'] + 1)
    require(len(inflated) == adapter['bytes'] and capture.sha256(inflated) == adapter['sha256'],
            'inflated adapter differs from capture identity')
    saved = corpus['identities']['webfold']
    capture.validate_project_identity(saved, 'webfold')
    require(record['sources']['source_set_sha256'] == saved['source_set_sha256'],
            'source-set pin differs from capture')
    members = record['sources']['members']
    require(set(members) == set(saved['source_hashes']), 'source member set differs from capture')
    archive_descriptor = record['sources']['archive']
    require(archive_descriptor['encoding'] == 'zip', 'source archive encoding differs')
    packed = archive_bytes(archive_descriptor, overrides)
    with zipfile.ZipFile(io.BytesIO(packed)) as archive:
        infos = archive.infolist()
        names = [info.filename for info in infos]
        require(len(names) == len(set(names)) and set(names) == set(members),
                'ZIP member inventory differs or contains duplicates')
        for info in infos:
            descriptor = members[info.filename]
            require(descriptor['sha256'] == saved['source_hashes'][info.filename],
                    'ZIP member hash pin differs from capture')
            require(not info.is_dir() and info.file_size == descriptor['bytes'],
                    'ZIP member byte count differs')
            data = archive.read(info)
            require(capture.sha256(data) == descriptor['sha256'], 'ZIP member content differs')
            if check_current:
                if repin is None:
                    current = capture.artifact_data(ROOT, dict(path=info.filename, **descriptor))
                    require(current == data, 'current source differs from archived member')
                else:
                    # A re-pin can only restate the two sides it finds: the
                    # reviewed hash must be the archived member's, and the
                    # current hash must be the file's hash now.
                    rows = [row for row in repin.get('members') or []
                            if row.get('captured_path') == info.filename]
                    require(len(rows) == 1 and rows[0].get('reviewed_sha256') == descriptor['sha256'],
                            f'member is not re-pinned: {info.filename}')
                    row = rows[0]
                    if row.get('current_path') is not None:
                        # artifact_data refuses a file whose hash or size is not
                        # the recorded one: that is the 'changed since the re-pin' red.
                        capture.artifact_data(ROOT, dict(path=row['current_path'],
                                                         sha256=row.get('current_sha256'),
                                                         bytes=row.get('current_bytes')))
    # Existing verifiers check every retained input, baseline, output, stderr,
    # diff and status reference; source verification also detects new source files.
    corpus_result = capture.verify(ROOT / record['manifests']['corpus_final']['path'],
                                   check_source=check_current, source_repin=repin)
    replay_result = replay_repairs.verify(ROOT / record['manifests']['live_replay']['path'])
    require(corpus_result['cases'] == 54 and replay_result['records'] == 1048
            and replay_result['html_inputs'] == 694, 'frozen denominator differs')
    result = dict(grade='tested', corpus_cases=54, replay_records=1048,
                replay_html_inputs=694, replay_failed_invocations=replay_result['failed_invocations'],
                source_members=len(members), adapter_bytes=len(inflated),
                current_source_checked=check_current,
                authenticity='not established', quality_or_accuracy_score=None)
    if 'historical' in record:
        require(check_current and 'historical' not in record['historical'],
                'historical binding must be a single archived predecessor')
        result['historical'] = verify(record['historical'], check_current=False)
    return result


def controls(record, check_current=True, repin=None):
    binary_path = record['adapter']['archive']['path']
    source_path = record['sources']['archive']['path']
    binary = capture.artifact_data(ROOT, record['adapter']['archive'])
    sources = capture.artifact_data(ROOT, record['sources']['archive'])
    mutants = []
    def changed(name):
        mutant = copy.deepcopy(record)
        mutants.append((name, mutant, {}))
        return mutant
    changed('corpus-pin')['manifests']['corpus_final']['sha256'] = '0' * 64
    changed('replay-pin')['manifests']['live_replay']['sha256'] = '0' * 64
    changed('binary-archive-hash')['adapter']['archive']['sha256'] = '0' * 64
    changed('source-archive-hash')['sources']['archive']['sha256'] = '0' * 64
    changed('source-set-pin')['sources']['source_set_sha256'] = '0' * 64
    changed('adapter-identity')['adapter']['identity']['sha256'] = '0' * 64
    first = next(iter(record['sources']['members']))
    changed('member-hash-pin')['sources']['members'][first]['sha256'] = '0' * 64
    bad_binary = gzip.compress(b'finite wrong adapter', mtime=0)
    mutant = changed('inflated-binary')
    mutant['adapter']['archive'].update(bytes=len(bad_binary), sha256=capture.sha256(bad_binary))
    mutants[-1][2][binary_path] = bad_binary
    for name in ('source-member-content', 'source-member-missing', 'source-member-duplicate'):
        buffer = io.BytesIO()
        with zipfile.ZipFile(io.BytesIO(sources)) as original, zipfile.ZipFile(buffer, 'w') as archive:
            for info in original.infolist():
                if info.filename == first and name == 'source-member-missing':
                    continue
                data = original.read(info)
                if info.filename == first and name == 'source-member-content':
                    data = bytes([data[0] ^ 1]) + data[1:]
                archive.writestr(info, data)
            if name == 'source-member-duplicate':
                # A duplicate is intentionally malformed input, without extraction.
                import warnings
                with warnings.catch_warnings():
                    warnings.simplefilter('ignore', UserWarning)
                    archive.writestr(first, original.read(first))
        data = buffer.getvalue()
        mutant = changed(name)
        mutant['sources']['archive'].update(bytes=len(data), sha256=capture.sha256(data))
        mutants[-1][2][source_path] = data
    rejected = []
    for name, mutant, overrides in mutants:
        try:
            verify(mutant, overrides, check_current=check_current, repin=repin)
        except (ValueError, capture.CaptureError, OSError, EOFError, zipfile.BadZipFile) as error:
            rejected.append(dict(control=name, rejected=True, reason=str(error)))
        else:
            raise ValueError(f'finite corruption survived: {name}')
    # The normalized check's own mutations (Orca item 543): an altered member
    # hash is red, an altered relative path is red, a differing root is green,
    # and an unlisted addition is red.
    require(repin is not None, 'the re-pin controls need the sidecar')
    saved = json.loads((ROOT / record['manifests']['corpus_final']['path']).read_text())['identities']['webfold']
    current = capture.project_identity(ROOT)
    require(capture.identity_matches(saved, current, repin), 'the real tree does not match the re-pin')
    first = next(row for row in repin['members'] if row.get('current_path'))
    altered_hash = copy.deepcopy(repin)
    next(row for row in altered_hash['members'] if row['captured_path'] == first['captured_path'])['current_sha256'] = '0' * 64
    require(not capture.identity_matches(saved, current, altered_hash), 'altered member hash was accepted')
    altered_path = copy.deepcopy(repin)
    next(row for row in altered_path['members'] if row['captured_path'] == first['captured_path'])['current_path'] += '-renamed'
    require(not capture.identity_matches(saved, current, altered_path), 'altered relative path was accepted')
    dropped_addition = copy.deepcopy(repin)
    dropped_addition['additions']['paths'].pop()
    require(not capture.identity_matches(saved, current, dropped_addition), 'an unlisted addition was accepted')
    other_root = dict(saved, root='/somewhere/else/webfold')
    require(capture.identity_matches(other_root, current, repin), 'a differing root alone was rejected')
    rejected += ['repin-member-hash', 'repin-relative-path', 'repin-unlisted-addition']
    require(len(rejected) == 14, 'control denominator differs')
    return rejected


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--provenance', type=Path, default=DEFAULT)
    parser.add_argument('--controls', action='store_true')
    parser.add_argument('--repin', type=Path, default=ROOT / 'tools/corpus_review/provenance-repin.json')
    args = parser.parse_args()
    record = json.loads(args.provenance.read_text())
    repin = json.loads(args.repin.read_text()) if args.repin.is_file() else None
    result = verify(record, repin=repin)
    if args.controls:
        result['controls'] = controls(record, repin=repin)
        result['restored'] = verify(record, repin=repin)
    print(json.dumps(result, indent=2, sort_keys=True))
    return 0


if __name__ == '__main__':
    try:
        raise SystemExit(main())
    except (ValueError, capture.CaptureError, OSError, EOFError, KeyError, TypeError,
            zipfile.BadZipFile) as error:
        print(f'FAIL: {error}', file=sys.stderr)
        raise SystemExit(1)
