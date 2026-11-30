#!/usr/bin/env python3
"""Validate dataset receipts and split separation; does not verify gold semantics."""
import argparse
from collections import Counter
from datetime import datetime
import hashlib
import json
import math
import ipaddress
from pathlib import Path
import re
import subprocess
import sys
import tempfile
from urllib.parse import urlparse

STRATA = {'articles', 'documentation', 'products', 'forums', 'tables', 'hydrated'}
PSL_REV = 'a179a48c465e818cfd8d626691cb317985da87fb'
PSL_SHA = '1b640832cadf2566a80c1846984f763e66045cbfb396989fb40ceb284f09bc6e'
KINDS = {'heading', 'paragraph', 'list', 'table', 'code', 'link', 'caption'}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def url(value):
    parsed = urlparse(value)
    require(parsed.scheme in {'http', 'https'} and parsed.hostname, 'HTTP URL required')
    return parsed.hostname.rstrip('.').encode('idna').decode('ascii').lower()


def artifact(root, entry):
    path = (root / entry['path']).resolve()
    require(path.is_relative_to(root.resolve()), 'artifact outside manifest directory')
    require(re.fullmatch('[0-9a-f]{64}', entry['sha256']), 'invalid SHA-256')
    data = path.read_bytes()
    require(hashlib.sha256(data).hexdigest() == entry['sha256'], 'artifact hash mismatch')
    return data


def suffix_rules(text):
    rules = set()
    for line in text.splitlines():
        if not line or line.startswith('//'):
            continue
        prefix = '!' if line.startswith('!') else '*.' if line.startswith('*.') else ''
        bare = line[len(prefix):]
        rules.add(prefix + bare.encode('idna').decode('ascii').lower())
    return rules


def registrable(host, rules):
    try:
        ipaddress.ip_address(host)
    except ValueError:
        pass
    else:
        raise ValueError('IP literal is not a dataset domain')
    labels = host.split('.')
    suffix = 1
    for i in range(len(labels)):
        candidate = '.'.join(labels[i:])
        if '!' + candidate in rules:
            suffix = len(labels) - i - 1
            break
        if candidate in rules:
            suffix = max(suffix, len(labels) - i)
        if i > 0 and '*.' + candidate in rules:
            suffix = max(suffix, len(labels) - i + 1)
    require(len(labels) > suffix and all(labels), 'registrable domain required')
    return '.'.join(labels[-suffix - 1:])


def validate_blocks(blocks):
    require(isinstance(blocks, list) and blocks, 'ordered nonempty blocks required')
    for block in blocks:
        require(block['kind'] in KINDS and isinstance(block['text'], str), 'invalid gold block')
        if block['kind'] == 'heading':
            require(type(block['level']) is int and 1 <= block['level'] <= 6, 'invalid heading level')
        if block['kind'] == 'link':
            require(isinstance(block['target'], str) and block['target'], 'missing link target')
        if block['kind'] == 'code':
            require(isinstance(block['language'], str), 'code language field required')
        if block['kind'] == 'list':
            require(type(block['ordered']) is bool and isinstance(block['items'], list) and block['items'] and all(isinstance(item, str) for item in block['items']), 'invalid list')
        if block['kind'] == 'table':
            cells = block['rows']
            require(cells and len(cells[0]) > 0 and all(isinstance(r, list) and len(r) == len(cells[0]) and all(isinstance(c, str) for c in r) for r in cells), 'invalid table')


def check(path, release=False):
    manifest = json.loads(path.read_text())
    require(manifest['schema'] == 1 and manifest['target_pages'] == 1200, 'protocol mismatch')
    require(manifest['status'] in {'planned', 'collecting', 'frozen'}, 'invalid status')
    require(manifest['public_suffix_version'] == PSL_REV, 'suffix-list revision changed')
    require(manifest['public_suffix_list']['sha256'] == PSL_SHA, 'suffix-list pin changed')
    rules = suffix_rules(artifact(path.parent, manifest['public_suffix_list']).decode())
    rows = manifest['records']
    require(isinstance(rows, list), 'records must be a list')
    ids, hashes, groups, domains = set(), set(), {}, {}
    counts, splits, languages, scripts = Counter(), Counter(), set(), set()
    for row in rows:
        require(isinstance(row['id'], str) and row['id'] and row['id'] not in ids, 'empty or duplicate page ID')
        ids.add(row['id'])
        require(row['stratum'] in STRATA, 'invalid stratum')
        require(row['split'] in {'development', 'test'}, 'invalid split')
        require(row['track'] in {'static', 'rendered'}, 'invalid track')
        require(row['stratum'] != 'hydrated' or row['track'] == 'rendered', 'hydrated page needs rendered input')
        host = url(row['url'])
        url(row['final_url'])
        require(row['domain'] == registrable(host, rules), 'domain must equal PSL-derived registrable domain')
        final_host = url(row['final_url'])
        require(registrable(final_host, rules) == row['domain'], 'cross-domain redirect needs a separate receipt')
        require(row['domain'] and row['group'], 'domain and group required')
        for field, table in [('domain', domains), ('group', groups)]:
            key = row[field]
            require(key not in table or table[key] == row['split'], 'domain or group split leakage')
            table[key] = row['split']
        require(type(row['seen_by_developers']) is bool, 'exposure must be explicit')
        require(row['split'] != 'test' or not row['seen_by_developers'], 'test page already inspected by developers')
        captured = datetime.fromisoformat(row['captured_utc'].replace('Z', '+00:00'))
        require(captured.utcoffset() is not None and captured.utcoffset().total_seconds() == 0, 'UTC capture time required')
        require(type(row['http_status']) is int and row['http_status'] == 200, 'successful capture required')
        require(row['language'] and row['script'], 'language and writing system required')
        languages.add(row['language']); scripts.add(row['script'])
        url(row['permission']['source_url'])
        require(isinstance(row['permission']['basis'], str) and row['permission']['basis'], 'permission basis required')
        require(type(row['permission']['redistributable']) is bool, 'redistribution decision required')
        if release:
            require(row['permission']['redistributable'], 'non-redistributable source')
        data = artifact(path.parent, row['input'])
        data.decode('utf-8', errors='strict')
        require(type(row['input']['bytes']) is int and len(data) == row['input']['bytes'] and len(data) > 0, 'input size mismatch or empty capture')
        require(row['input']['sha256'] not in hashes, 'duplicate input bytes')
        hashes.add(row['input']['sha256'])
        if row['track'] == 'rendered':
            require(all(isinstance(row['render'].get(k), str) and row['render'][k] for k in ('browser_version', 'readiness_rule')), 'render receipt missing')
            duration = row['render']['capture_seconds']
            require(type(duration) in (int, float) and math.isfinite(duration) and duration >= 0, 'render duration must be finite and nonnegative')
        labels = row['annotations']
        require(len(labels) == 2 and all(isinstance(r['role_id'], str) and r['role_id'] for r in labels) and len({r['role_id'] for r in labels}) == 2, 'two distinct annotation roles required')
        annotation_blocks = []
        for label in labels:
            annotation = json.loads(artifact(path.parent, label))
            require(annotation['role_id'] == label['role_id'] and annotation['page_id'] == row['id'], 'annotation identity missing')
            validate_blocks(annotation['blocks'])
            annotation_blocks.append(annotation['blocks'])
        agreement = row['agreement']
        require(agreement['metric'] == 'ordered-block-exact-fraction', 'agreement metric mismatch')
        score = agreement['score']
        require(type(score) in (int, float) and math.isfinite(score) and 0 <= score <= 1, 'invalid agreement score')
        first, second = annotation_blocks
        measured = sum(a == b for a, b in zip(first, second)) / max(len(first), len(second))
        require(math.isclose(score, measured, rel_tol=0, abs_tol=1e-12), 'reported agreement does not match annotation blocks')
        require(row['gold_status'] in {'agreed', 'adjudicated'}, 'gold approval missing')
        if row['gold_status'] == 'adjudicated':
            require(row['adjudicator_role_id'] not in {r['role_id'] for r in labels} and row['adjudicator_role_id'], 'independent adjudicator required')
        if row['gold_status'] == 'agreed':
            require(score == 1, 'disagreement requires adjudication')
        gold = json.loads(artifact(path.parent, row['gold']))
        require(isinstance(gold['blocks'], list) and gold['blocks'], 'ordered nonempty gold blocks required')
        validate_blocks(gold['blocks'])
        if row['gold_status'] == 'agreed':
            require(gold['blocks'] == first, 'agreed gold differs from annotations')
        counts[row['stratum']] += 1
        splits[(row['stratum'], row['split'])] += 1
    domain_counts = Counter(row['domain'] for row in rows)
    require(all(n <= 10 for n in domain_counts.values()), 'more than ten pages per domain')
    require(len(rows) <= 1200, 'target exceeded')
    if release:
        require(manifest['status'] == 'frozen' and manifest['public_suffix_version'], 'release must be frozen with suffix-list version')
        require(len(rows) == 1200 and len(domains) >= 120, 'release size or domain target incomplete')
        require(len(languages) >= 3 and len(scripts) >= 2, 'language or writing-system target incomplete')
        for stratum in STRATA:
            require(counts[stratum] == 200 and splits[(stratum, 'development')] == 50 and splits[(stratum, 'test')] == 150, 'stratum or split target incomplete')
    return {'pages': len(rows), 'domains': len(domains), 'release': release}


def controls():
    # Synthetic records exercise receipt validation only; they are not corpus data.
    with tempfile.TemporaryDirectory(prefix='webfold-dataset-control-') as directory:
        root = Path(directory)
        def write(name, value):
            data = value.encode(); (root / name).write_bytes(data)
            return {'path': name, 'sha256': hashlib.sha256(data).hexdigest(), 'bytes': len(data)}
        suffix_file = Path(__file__).resolve().parents[2] / 'bench/webfold/benchmarks/dataset/public_suffix_list.dat'
        (root / 'suffix.dat').write_bytes(suffix_file.read_bytes())
        rules = suffix_rules(suffix_file.read_text())
        for host, domain in [('a.b.example.co.uk', 'example.co.uk'), ('a.www.ck', 'www.ck'), ('a.b.ck', 'a.b.ck'), ('xn--85x722f.xn--55qx5d.cn', 'xn--85x722f.xn--55qx5d.cn')]:
            require(registrable(host, rules) == domain, 'suffix rule, wildcard, exception or IDNA regression')
        row = dict(id='synthetic', stratum='articles', split='development', track='static', url='https://example.test/page', final_url='https://example.test/page', domain='example.test', group='synthetic', seen_by_developers=True, captured_utc='2026-09-30T00:00:00Z', http_status=200, language='en', script='Latn', permission={'source_url': 'https://example.test/permission', 'basis': 'synthetic control', 'redistributable': True}, input=write('input.html', '<p>Text</p>'), annotations=[dict(write('a.json', '{"role_id":"role-a","page_id":"synthetic","blocks":[{"kind":"paragraph","text":"Text"}]}'), role_id='role-a'), dict(write('b.json', '{"role_id":"role-b","page_id":"synthetic","blocks":[{"kind":"paragraph","text":"Text"}]}'), role_id='role-b')], gold=write('gold.json', '{"blocks":[{"kind":"paragraph","text":"Text"}]}'), gold_status='agreed', agreement={'metric': 'ordered-block-exact-fraction', 'score': 1})
        clean = {'schema': 1, 'status': 'collecting', 'target_pages': 1200, 'public_suffix_version': PSL_REV, 'public_suffix_list': {'path': 'suffix.dat', 'sha256': PSL_SHA}, 'records': [row]}
        path = root / 'manifest.json'
        def run(value, args, expected):
            path.write_text(json.dumps(value))
            result = subprocess.run([sys.executable, str(Path(__file__).resolve()), str(path), *args], capture_output=True, text=True, timeout=10)
            require(result.returncode == expected, f'control exit {result.returncode}, expected {expected}: {result.stdout}{result.stderr}')
        run(clean, [], 0)
        run(clean, ['--release'], 1)
        for name in ('hash', 'leak', 'exposure', 'annotation', 'path', 'duplicate', 'subdomain', 'render', 'disagreement', 'suffix-pin', 'false-agreement'):
            mutant = json.loads(json.dumps(clean)); record = mutant['records'][0]
            if name == 'hash': record['input']['sha256'] = '0' * 64
            if name == 'leak':
                other = dict(record, id='other', split='test', seen_by_developers=False); mutant['records'].append(other)
            if name == 'exposure': record['split'] = 'test'
            if name == 'annotation': record['annotations'][1]['role_id'] = 'role-a'
            if name == 'path': record['input']['path'] = '../outside.html'
            if name == 'duplicate': mutant['records'].append(record)
            if name == 'subdomain': record['url'] = record['final_url'] = 'https://a.example.com/page'; record['domain'] = 'a.example.com'
            if name == 'render': record['track'] = 'rendered'; record['render'] = {'browser_version': 'control', 'readiness_rule': 'control', 'capture_seconds': 'immediate'}
            if name == 'disagreement': record['agreement']['score'] = 0.5
            if name == 'suffix-pin': mutant['public_suffix_list']['sha256'] = '0' * 64
            if name == 'false-agreement': record['annotations'][1] = dict(write('b-different.json', '{"role_id":"role-b","page_id":"synthetic","blocks":[{"kind":"paragraph","text":"Different"}]}'), role_id='role-b')
            run(mutant, [], 1)
            print(f'PASS: {name} receipt rejected', flush=True)
        run(clean, [], 0)
        # Exercise a complete synthetic release; all files are disposable controls.
        release = json.loads(json.dumps(clean))
        release['status'] = 'frozen'; release['records'] = []
        for stratum in sorted(STRATA):
            for index in range(200):
                ident = f'{stratum}-{index}'
                record = json.loads(json.dumps(row))
                record.update(id=ident, stratum=stratum, split='development' if index < 50 else 'test', seen_by_developers=index < 50, domain=f'd{stratum}{index//10}.test', group=f'g{stratum}{index//10}', language=('en', 'ja', 'ar')[index % 3], script=('Latn', 'Arab')[index % 2])
                record['url'] = record['final_url'] = f"https://{record['domain']}/{index}"
                record['input'] = write(ident + '.html', f'<p>{ident}</p>')
                record['gold'] = write(ident + '-gold.json', json.dumps({'blocks': [{'kind': 'paragraph', 'text': ident}]}))
                record['annotations'] = [dict(write(ident + role + '.json', json.dumps({'role_id': role, 'page_id': ident, 'blocks': [{'kind': 'paragraph', 'text': ident}]})), role_id=role) for role in ('role-a', 'role-b')]
                if stratum == 'hydrated':
                    record['track'] = 'rendered'; record['render'] = {'browser_version': 'synthetic', 'readiness_rule': 'synthetic', 'capture_seconds': 0.1}
                release['records'].append(record)
        run(release, ['--release'], 0)
        incomplete = json.loads(json.dumps(release)); incomplete['records'].pop()
        run(incomplete, ['--release'], 1)
        run(clean, [], 0)
        print('PASS: eleven mutants rejected; complete synthetic release passes; incomplete release fails; clean restored')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('manifest', nargs='?', type=Path, default=Path('bench/webfold/benchmarks/dataset/manifest.json'))
    parser.add_argument('--release', action='store_true')
    parser.add_argument('--controls', action='store_true')
    args = parser.parse_args()
    try:
        if args.controls:
            controls()
        else:
            print('DATASET RECEIPTS PASS: ' + json.dumps(check(args.manifest, args.release)))
    except (ValueError, KeyError, TypeError, OSError) as error:
        print(f'DATASET FAIL: {error}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
