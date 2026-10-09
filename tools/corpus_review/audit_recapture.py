#!/usr/bin/env python3
"""Re-run the current tree's parser over an archived capture's frozen inputs.

An archived capture binds its 54 `webfold` Markdown outputs to a recorded source set,
`identities.webfold.source_hashes`. That set does not describe the current tree, so the capture
is not a witness for it. This gate closes the gap in the direction that matters: it re-converts
every frozen `input.html` with the current tree's own binary and compares the result byte for
byte with the archived output, so the corpus claim binds to the capture and is re-earned from the
sources rather than inherited from the archived revision.

Two deliberate asymmetries:

* Every frozen input receipt (`path`, `sha256`, `bytes`) is verified before conversion. A drifted
  input makes a conversion difference meaningless, so it is a precondition failure, not a drift.
* The archived `webfold` output bytes are deliberately *not* hash-checked against the manifest.
  Their identity is the property under test; a perturbed archived byte has to surface here as
  `archived_bytes_drifted`. `check_review.py --capture` is the receipt check for those bytes.

`webfold md FILE BASE` is the conversion route because it is the only CLI arm that takes an
explicit base URL, and it is the same two calls the capture adapter made
(`tools/corpus_review/main.rs:41-44`: `to_blocks(html, base)` then `render(&blocks, None, 1)`; the
CLI at `src/main.rs:301-302`). Its stdout is `markdown` plus one trailing LF, because
`emit_markdown_or_chunks` (`src/cli/document.rs:267`) writes `writeln!(stdout, "{md}")` whenever
`--chunk` is absent. So the byte statement is `produced == archived + b"\n"`, and the report
separates that framed relation from an exact stdout match instead of assuming either.

Trust boundary: the comparator arm is a replay of archived `html-extractor` outputs and is never
re-run here, because the pinned upstream checkout is not in this tree. The corpus carries no ARIA
or role markup, so nothing here speaks to those axes. This is offline conversion of frozen bytes.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parents[2]
DEFAULT_CAPTURE = 'benchmarks/review/corpus/final/manifest.json'
DEFAULT_BINARY = 'target/debug/webfold'
ARM = 'webfold'
FRAME = b'\n'
EXPECTED_CASES = 54
GIT_TIMEOUT = 5
DOCTOR_TIMEOUT = 30
DEFAULT_BUILD_TIMEOUT = 420
PARSER_SOURCES = ('src',)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def read_receipt(root, receipt, verify=True):
    """Read an artifact the capture manifest describes, verifying its path and its receipt.

    `verify=False` reads the bytes the manifest points at without checking the recorded hash or
    length. Only the archived `webfold` output is read that way: its identity against the manifest
    is the property `audit_recapture.py` exists to test, so a receipt check would hide the drift
    instead of naming it. `check_review.py --capture` is that receipt check.
    """
    path = (root / receipt['path']).resolve()
    require(path.is_relative_to(root.resolve()), f'artifact escapes capture root: {receipt["path"]}')
    require(path.is_file() and not path.is_symlink(), f'missing artifact: {receipt["path"]}')
    data = path.read_bytes()
    if verify:
        require(sha(data) == receipt['sha256'], f'input receipt hash differs: {receipt["path"]}')
        require(len(data) == receipt['bytes'], f'input receipt byte count differs: {receipt["path"]}')
    return path, data


def relation(produced, archived):
    """Name how `produced` relates to `archived`, byte for byte."""
    if produced == archived:
        return 'exact'
    if produced == archived + FRAME:
        return 'cli_lf_frame'
    return 'drift'


def first_difference(produced, archived):
    limit = min(len(produced), len(archived))
    for index in range(limit):
        if produced[index] != archived[index]:
            return index
    return limit


def parser_sources(root):
    """Every file the `webfold` binary is built from, as tree-relative paths."""
    found = set()
    for folder in PARSER_SOURCES:
        base = root / folder
        if base.is_dir():
            found.update(p for p in base.rglob('*.rs') if p.is_file())
    for name in ('Cargo.toml', 'Cargo.lock', 'build.rs'):
        if (root / name).is_file():
            found.add(root / name)
    return sorted(p.relative_to(root).as_posix() for p in found)


def run(command, cwd, timeout):
    try:
        return subprocess.run(command, cwd=cwd, capture_output=True, timeout=timeout, check=False)
    except subprocess.TimeoutExpired:
        raise ValueError(f'timed out: {" ".join(command)}')
    except OSError as error:
        raise ValueError(f'cannot execute {" ".join(command)}: {error}')


def git_head(root):
    result = run(['git', '-C', str(root), 'rev-parse', 'HEAD'], None, GIT_TIMEOUT)
    head = result.stdout.decode().strip()
    return head if result.returncode == 0 and len(head) == 40 else None


def binary_binding(root, binary):
    """Bind the executable to the sources: bytes, build staleness, and the baked git revision."""
    require(binary.is_file() and not binary.is_symlink(), f'missing conversion binary: {binary}')
    sources = parser_sources(root)
    require(sources, f'no parser sources under {root}')
    newest = max((root / name).stat().st_mtime_ns for name in sources)
    built = binary.stat().st_mtime_ns
    doctor = run([str(binary), 'doctor'], root, DOCTOR_TIMEOUT)
    baked = None
    for line in doctor.stdout.decode('utf-8', 'replace').splitlines():
        if line.strip().startswith('git HEAD:'):
            baked = line.split(':', 1)[1].strip()
            break
    head = git_head(root)
    return dict(path=str(binary.relative_to(root)), bytes=binary.stat().st_size, sha256=sha(binary.read_bytes()),
                parser_source_files=len(sources), newest_parser_source_mtime_ns=newest, binary_mtime_ns=built,
                stale_sources=[name for name in sources
                               if (root / name).stat().st_mtime_ns > built][:8],
                baked_git_sha=baked, tree_head=head,
                git_bound=baked is not None and head is not None and baked == head)


def source_binding(root, manifest):
    """Compare the archived source set with the tree, and name what the archived set never saw."""
    recorded = manifest['identities']['webfold']['source_hashes']
    require(isinstance(recorded, dict) and recorded, 'archived capture has no webfold source_hashes')
    drifted, missing = [], []
    for name, digest in sorted(recorded.items()):
        path = root / name
        if not path.is_file():
            missing.append(name)
        elif sha(path.read_bytes()) != digest:
            drifted.append(name)
    current = [name for name in parser_sources(root) if name.startswith('src/')]
    return dict(archived_files=len(recorded), same=len(recorded) - len(drifted) - len(missing),
                drifted=len(drifted), missing=len(missing), drifted_files=drifted[:80],
                missing_files=missing[:80], current_src_files=len(current),
                unrecorded_src_files=sorted(name for name in current if name not in recorded)[:80])


def convert(binary, input_path, base_url, timeout):
    result = run([str(binary), 'md', str(input_path), base_url], input_path.parent, timeout)
    require(result.returncode == 0,
            f'conversion failed: {input_path.name} exit {result.returncode}: '
            f'{result.stderr.decode("utf-8", "replace").strip()[:200]}')
    return result.stdout


def recapture(root, capture, binary, check_binding, expected=EXPECTED_CASES):
    """Re-convert every frozen input and compare with the archived webfold output bytes."""
    require(capture.is_file(), f'missing capture: {capture}')
    manifest = json.loads(capture.read_text())
    require(manifest['schema'] == 1, 'unsupported capture schema')
    cases = manifest['cases']
    require(len(cases) == expected, f'the reviewed corpus must contain {expected} cases')
    require(manifest['identities']['webfold']['git_revision'], 'archived capture has no webfold revision')
    capture_root = capture.parent
    timeout = manifest.get('timeout_seconds') or 60
    require(binary.is_file() and not binary.is_symlink(), f'missing conversion binary: {binary}')
    binding = binary_binding(root, binary) if check_binding else None
    if binding:
        require(not binding['stale_sources'],
                'binary is older than the parser sources; run: cargo build --bin webfold --offline --locked')
        require(binding['git_bound'],
                f'binary git sha {binding["baked_git_sha"]!r} is not the tree head {binding["tree_head"]!r}; '
                'run: cargo build --bin webfold --offline --locked')
    identical, drifted, relations = 0, [], {}
    stdout_bytes = archived_bytes = 0
    started = time.monotonic()
    for case in cases:
        require(ARM in case['arms'], f'case has no {ARM} arm: {case["fixture"]}')
        input_path, _ = read_receipt(capture_root, case['input'])
        _, archived = read_receipt(capture_root, case['arms'][ARM]['output'], verify=False)
        produced = convert(binary, input_path, case['base_url'], timeout)
        stdout_bytes += len(produced)
        archived_bytes += len(archived)
        kind = relation(produced, archived)
        relations[kind] = relations.get(kind, 0) + 1
        if kind == 'drift':
            drifted.append(dict(fixture=case['fixture'], produced_bytes=len(produced),
                                archived_bytes=len(archived),
                                first_difference_byte=first_difference(produced, archived)))
        else:
            identical += 1
    elapsed = time.monotonic() - started
    return dict(schema=1, evidence_grade='tested', arm=ARM,
                capture=str(capture.relative_to(root)), capture_sha256=sha(capture.read_bytes()),
                archived_identities=dict(
                    webfold_git_revision=manifest['identities']['webfold']['git_revision'],
                    webfold_git_dirty=manifest['identities']['webfold']['git_dirty'],
                    webfold_source_set_sha256=manifest['identities']['webfold']['source_set_sha256']),
                binary=binding, source_binding=source_binding(root, manifest),
                cases=len(cases), archived_bytes_identical=identical, archived_bytes_drifted=drifted,
                stdout_relation=dict(cli_lf_frame_bytes=len(FRAME), observed=relations),
                stdout_bytes=stdout_bytes, archived_bytes=archived_bytes,
                comparison='re-conversion of the archived frozen inputs by the current tree binary',
                bound_to='the capture, re-earned from the current sources; not to the archived revision',
                not_established='the comparator arm is a replay, not a fresh html-extractor run; '
                                'no ARIA, role or selector axis; not an accuracy or hold-out score',
                elapsed_seconds=round(elapsed, 3))


def build(root, timeout):
    result = run(['cargo', 'build', '--bin', 'webfold', '--offline', '--locked',
                  '--manifest-path', str(root / 'Cargo.toml')], root, timeout)
    require(result.returncode == 0,
            f'cargo build failed exit {result.returncode}: {result.stderr.decode("utf-8", "replace")[-400:]}')


def stub(root, name, body):
    path = root / name
    path.write_text('#!/bin/sh\n' + body)
    path.chmod(0o755)
    return path


def self_test():
    """Controls for the comparator and the recapture itself, on synthetic fixtures."""
    rejected = []
    with tempfile.TemporaryDirectory(prefix='webfold-recapture-control-') as temporary:
        base = Path(temporary); capture_root = base / 'capture'; truth = base / 'truth'
        for name in ('alpha_001', 'beta_001'):
            for tree in (capture_root, truth):
                case = tree / name
                case.mkdir(parents=True)
                (case / 'input.html').write_bytes(f'<p>{name}</p>'.encode())
                (case / f'{ARM}.md').write_bytes(f'# {name}'.encode())
        cases = []
        for name in ('alpha_001', 'beta_001'):
            source = (capture_root / name / 'input.html').read_bytes()
            output = (capture_root / name / f'{ARM}.md').read_bytes()
            cases.append(dict(fixture=name, base_url='https://fixture.test/',
                              input=dict(path=f'{name}/input.html', sha256=sha(source), bytes=len(source)),
                              arms={ARM: dict(output=dict(path=f'{name}/{ARM}.md', sha256=sha(output),
                                                             bytes=len(output)))}))
        capture = capture_root / 'manifest.json'
        payload = json.dumps(dict(schema=1, timeout_seconds=30,
                                  identities=dict(webfold=dict(git_revision='0' * 40, git_dirty=False,
                                                              source_set_sha256='0' * 64,
                                                              source_hashes={'src/lib.rs': '1' * 64})),
                                  cases=cases))
        capture.write_text(payload)
        # A converter stands in for the tree's binary. It reads a private copy of the archived
        # bytes, so perturbing the capture's copy is what the drift control observes.
        lookup = f'cat "{truth}/$(basename $(dirname "$2"))/{ARM}.md"'
        echo = stub(base, 'echo-binary', lookup + '; printf "\\n"\n')
        clean = recapture(base, capture, echo, False, 2)
        require(clean['archived_bytes_identical'] == 2 and clean['archived_bytes_drifted'] == [],
                'framed clean control rejected')
        require(clean['stdout_relation']['observed'] == {'cli_lf_frame': 2}, 'frame relation misreported')
        raw = stub(base, 'raw-binary', lookup + '\n')
        exact = recapture(base, capture, raw, False, 2)
        require(exact['stdout_relation']['observed'] == {'exact': 2}, 'exact relation misreported')
        (capture_root / 'alpha_001' / f'{ARM}.md').write_bytes(b'# alpha_002')
        drift = recapture(base, capture, echo, False, 2)
        require([row['fixture'] for row in drift['archived_bytes_drifted']] == ['alpha_001'],
                'drifted archived bytes accepted')
        require(drift['archived_bytes_identical'] == 1, 'drifted count misreported')
        print(f"PASS: {drift['archived_bytes_drifted'][0]['fixture']} archived-bytes drift rejected")
        (capture_root / 'alpha_001' / f'{ARM}.md').write_bytes(b'# alpha_001')
        require(recapture(base, capture, echo, False, 2)['archived_bytes_drifted'] == [],
                'restoration not accepted')
        print('PASS: archived-bytes restoration accepted')
        (capture_root / 'beta_001' / 'input.html').write_bytes(b'<p>beta_001</p> ')
        try:
            recapture(base, capture, echo, False, 2)
        except ValueError as error:
            require('input receipt' in str(error), f'unattributable input fault: {error}')
            rejected.append('input-receipt-drift')
            print('PASS: drifted frozen input receipt rejected before conversion')
        else:
            raise AssertionError('fault survived: input-receipt-drift')
        (capture_root / 'beta_001' / 'input.html').write_bytes(b'<p>beta_001</p>')
        failing = stub(base, 'failing-binary', 'echo broken >&2\nexit 3\n')
        try:
            recapture(base, capture, failing, False, 2)
        except ValueError as error:
            require('conversion failed' in str(error), f'unattributable conversion fault: {error}')
            rejected.append('conversion-nonzero')
            print('PASS: nonzero conversion exit rejected')
        else:
            raise AssertionError('fault survived: conversion-nonzero')
        try:
            recapture(base, capture, base / 'absent', False, 2)
        except ValueError as error:
            require('missing conversion binary' in str(error), f'unattributable binary fault: {error}')
            rejected.append('missing-binary')
            print('PASS: missing conversion binary rejected')
        else:
            raise AssertionError('fault survived: missing-binary')
        # Binding refusals: a stale binary and a binary from another revision are both unearned.
        (base / 'src').mkdir()
        source = base / 'src/lib.rs'
        source.write_bytes(b'// tree source, deliberately newer than the stub binary\n')
        unbound = stub(base, 'stub-binary',
                       'case "$1" in doctor) echo "  git HEAD:                ' + '0' * 40 + '";; *) cat "$2";; esac\n')
        # Timestamps are set explicitly: a same-tick write would not be a staleness fault.
        stamp = os.stat(unbound).st_mtime_ns + 10_000_000_000
        os.utime(source, ns=(stamp, stamp))
        for name, message, arrange in [('stale-binary', 'binary is older than the parser sources', False),
                                       ('foreign-revision', 'is not the tree head', True)]:
            if arrange:
                os.utime(unbound, ns=(stamp + 20_000_000_000, stamp + 20_000_000_000))  # newest file
            try:
                recapture(base, capture, unbound, True, 2)
            except ValueError as error:
                require(message in str(error), f'unattributable binding fault: {error}')
                rejected.append(name)
                print(f'PASS: {name} refused: {error}')
            else:
                raise AssertionError(f'fault survived: {name}')
        # A drifting source set is the reason this gate exists: it must be reported, never hidden.
        manifest = json.loads(capture.read_text())
        manifest['identities']['webfold']['source_hashes'] = {'src/lib.rs': '1' * 64, 'src/gone.rs': '2' * 64}
        capture.write_text(json.dumps(manifest))
        binding = source_binding(base, manifest)
        require(binding['drifted'] == 1 and binding['missing'] == 1 and binding['same'] == 0,
                'source drift misreported')
        require(binding['current_src_files'] == 1 and binding['unrecorded_src_files'] == [],
                'unrecorded source accounting misreported')
        rejected.append('source-binding-accounting')
        print('PASS: drifted, missing and unrecorded archived sources reported')
    return dict(grade='tested', rejected=rejected, clean_restored=True, network=False)


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('--capture', type=Path, default=ROOT / DEFAULT_CAPTURE)
    parser.add_argument('--root', type=Path, default=ROOT)
    parser.add_argument('--binary', type=Path)
    parser.add_argument('--report', type=Path)
    parser.add_argument('--build', action='store_true',
                        help='run cargo build --bin webfold before the conversion')
    parser.add_argument('--build-timeout', type=float, default=DEFAULT_BUILD_TIMEOUT)
    parser.add_argument('--no-binding-check', action='store_true',
                        help=argparse.SUPPRESS)  # self-test only
    parser.add_argument('--self-test', action='store_true')
    args = parser.parse_args()
    try:
        if args.self_test:
            result = self_test()
        else:
            root = args.root.resolve()
            capture = args.capture if args.capture.is_absolute() else root / args.capture
            binary = (args.binary if args.binary.is_absolute() else root / args.binary) \
                if args.binary else root / DEFAULT_BINARY
            if args.build:
                build(root, args.build_timeout)
                binary = root / 'target/debug/webfold'
            report = recapture(root, capture, binary, not args.no_binding_check)
            if args.report:
                args.report.parent.mkdir(parents=True, exist_ok=True)
                args.report.write_text(json.dumps(report, indent=2, ensure_ascii=False) + '\n')
            result = dict(cases=report['cases'], arm=report['arm'],
                          archived_bytes_identical=report['archived_bytes_identical'],
                          archived_bytes_drifted=report['archived_bytes_drifted'],
                          stdout_relation=report['stdout_relation']['observed'],
                          binary_sha256=report['binary']['sha256'] if report['binary'] else None,
                          elapsed_seconds=report['elapsed_seconds'])
            require(not report['archived_bytes_drifted'],
                    'archived_bytes_drifted: ' + '; '.join(
                        f"{row['fixture']} produced {row['produced_bytes']} bytes vs archived "
                        f"{row['archived_bytes']}, first difference at byte {row['first_difference_byte']}"
                        for row in report['archived_bytes_drifted']))
    except (ValueError, KeyError, TypeError, OSError) as error:
        print(f'RECAPTURE FAIL: {error}', file=sys.stderr)
        return 1
    print(json.dumps(result, sort_keys=True))
    return 0


if __name__ == '__main__':
    os.environ.setdefault('WEBFOLD_NO_TELEMETRY', '1')
    sys.exit(main())