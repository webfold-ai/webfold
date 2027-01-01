#!/usr/bin/env python3
"""Pack, verify and materialise exact review artifacts without overwriting changes."""
from __future__ import annotations

import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import stat
import subprocess
import sys
import tempfile
import zipfile
import zlib

PREFIX = 'benchmarks/review'
CHUNK = 8 * 1024 * 1024
PART_TARGET = 72 * 1024 * 1024
PART_LIMIT = 80_000_000
JSON_LIMIT = 64 * 1024 * 1024
FILE_LIMIT = 200_000
DATA_LIMIT = 16 * 1024 ** 3
MARKER = '_bundle/manifest.sha256'
TEMP_PREFIX = '.review-'
TEMP_SUFFIX_LENGTH = 24  # os.urandom(12).hex(), so the whole name is TEMP_PREFIX + 24 hex digits.


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def file_digest(path):
    result = hashlib.sha256()
    with path.open('rb') as stream:
        for data in iter(lambda: stream.read(CHUNK), b''):
            result.update(data)
    return result.hexdigest()


def canonical(value):
    return (json.dumps(value, sort_keys=True, separators=(',', ':'), ensure_ascii=False) + '\n').encode()


def relative(value):
    require(isinstance(value, str) and value and '\\' not in value and '\0' not in value,
            'invalid bundle path')
    parts = PurePosixPath(value).parts
    require(not value.startswith('/') and all(p not in ('.', '..', '') for p in value.split('/')),
            'absolute or traversing bundle path')
    require(not (len(parts[0]) == 2 and parts[0][1] == ':'),
            'drive-qualified bundle path')
    return parts


def hash_value(value):
    require(isinstance(value, str) and len(value) == 64 and all(c in '0123456789abcdef' for c in value),
            'invalid SHA256 value')
    return value


@contextmanager
def directory(path, create=False):
    """Open every directory component without following symlinks."""
    path = Path(os.path.abspath(path))
    current = os.open('/', os.O_RDONLY | os.O_DIRECTORY)
    try:
        for name in path.parts[1:]:
            if create:
                try:
                    os.mkdir(name, dir_fd=current)
                except FileExistsError:
                    pass
            next_fd = os.open(name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=current)
            os.close(current)
            current = next_fd
        yield current
    finally:
        os.close(current)


def inventory(source):
    require(source.is_dir() and not source.is_symlink(), 'source must be a real directory')
    result = []
    for parent, dirs, names in os.walk(source, followlinks=False):
        for name in dirs:
            require(not (Path(parent) / name).is_symlink(), 'source contains a symlink directory')
        for name in names:
            path = Path(parent) / name
            require(stat.S_ISREG(path.lstat().st_mode), 'source contains a nonregular file')
            rel = path.relative_to(source).as_posix()
            relative(rel)
            result.append(rel)
    require(len(result) <= FILE_LIMIT, 'review file bound exceeded')
    return sorted(result)


def zip_info(name):
    info = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
    info.compress_type = zipfile.ZIP_DEFLATED
    info.create_system = 3
    info.external_attr = 0o100644 << 16
    return info


def pack(source, output, chunk=CHUNK, target=PART_TARGET):
    source = Path(os.path.abspath(source)); output = Path(os.path.abspath(output))
    require(not output.is_relative_to(source), 'bundle output must be outside source tree')
    with directory(source):
        pass
    with directory(output.parent, create=True):
        pass
    require(not output.exists() and not output.is_symlink(), 'bundle output already exists')
    require(0 < chunk <= CHUNK and chunk + 2048 < target <= PART_TARGET, 'invalid packing bounds')
    paths = inventory(source)
    output.mkdir()  # Reserve the destination; a second pack cannot replace it.
    with tempfile.TemporaryDirectory(prefix='.packing-', dir=output) as temporary:
        stage = Path(temporary); objects_dir = stage / 'objects'; objects_dir.mkdir()
        files = []; sizes = {}; compressed_sizes = {}
        for name in paths:
            path = source / name
            fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
            chunks = []; total = 0; full = hashlib.sha256()
            with os.fdopen(fd, 'rb') as stream:
                before = os.fstat(stream.fileno())
                require(stat.S_ISREG(before.st_mode), 'source ceased to be a regular file')
                while data := stream.read(chunk):
                    full.update(data); total += len(data); sha = digest(data)
                    chunks.append(sha)
                    if sha not in sizes:
                        sizes[sha] = len(data); (objects_dir / sha).write_bytes(data)
                        compressed_sizes[sha] = len(zlib.compress(data, 6, wbits=-15))
                    require(sizes[sha] == len(data), 'object hash/size collision')
                after = os.fstat(stream.fileno())
                require((before.st_ino, before.st_size, before.st_mtime_ns, before.st_ctime_ns) ==
                        (after.st_ino, after.st_size, after.st_mtime_ns, after.st_ctime_ns),
                        'source changed during packing')
            files.append({'path': PREFIX + '/' + name, 'bytes': total, 'sha256': full.hexdigest(), 'chunks': chunks})
        # Charge the exact raw-deflate size plus ZIP headers; enforce the final limit too.
        objects = {}; groups = []; group = []; used = 2048
        for sha, size in sorted(sizes.items()):
            charge = compressed_sizes[sha] + 256
            if group and used + charge > target:
                groups.append(group); group = []; used = 2048
            group.append(sha); used += charge
        if group or not groups:
            groups.append(group)
        require(len(groups) <= 512, 'archive part bound exceeded')
        for number, group in enumerate(groups, 1):
            part = f'part-{number:04d}.zip'
            for sha in group:
                objects[sha] = {'part': part, 'entry': 'objects/' + sha, 'bytes': sizes[sha]}
        manifest = {'schema': 1, 'prefix': PREFIX, 'chunk_bytes': chunk, 'files': files, 'objects': objects}
        data = canonical(manifest); require(len(data) <= JSON_LIMIT, 'manifest size bound exceeded')
        (stage / 'manifest.json').write_bytes(data); manifest_sha = digest(data)
        parts = []
        for number, group in enumerate(groups, 1):
            name = f'part-{number:04d}.zip'; path = stage / name
            with zipfile.ZipFile(path, 'w', compression=zipfile.ZIP_DEFLATED, compresslevel=6) as archive:
                archive.writestr(zip_info(MARKER), (manifest_sha + '\n').encode(), compresslevel=6)
                for sha in group:
                    archive.writestr(zip_info('objects/' + sha), (objects_dir / sha).read_bytes(), compresslevel=6)
            require(path.stat().st_size < PART_LIMIT, 'archive exceeds 80 MB limit')
            parts.append({'path': name, 'bytes': path.stat().st_size, 'sha256': file_digest(path)})
        require(inventory(source) == paths, 'source membership changed during packing')
        for row in files:
            path = source / row['path'][len(PREFIX) + 1:]
            require(path.stat().st_size == row['bytes'] and file_digest(path) == row['sha256'],
                    'source bytes changed before publication')
        index = {'schema': 1, 'manifest': {'path': 'manifest.json', 'bytes': len(data), 'sha256': manifest_sha},
                 'parts': parts, 'file_count': len(files), 'original_bytes': sum(row['bytes'] for row in files),
                 'unique_objects': len(objects)}
        (stage / 'index.json').write_bytes(canonical(index))
        # Publish index last. Each link refuses a concurrently created destination.
        for name in ['manifest.json', *[row['path'] for row in parts], 'index.json']:
            os.link(stage / name, output / name)
    return {'files': len(files), 'original_bytes': index['original_bytes'], 'unique_objects': len(objects),
            'parts': len(parts), 'archive_bytes': sum(row['bytes'] for row in parts),
            'index_sha256': file_digest(output / 'index.json')}


def load_json(path):
    require(path.is_file() and not path.is_symlink() and path.stat().st_size <= JSON_LIMIT,
            'missing, unsafe or oversized JSON artifact')
    def unique(pairs):
        result = {}
        for key, value in pairs:
            require(key not in result, 'duplicate JSON key')
            result[key] = value
        return result
    return json.loads(path.read_bytes(), object_pairs_hook=unique)


def checked_file(bundle, row):
    parts = relative(row['path']); require(len(parts) == 1, 'bundle member must be a direct file')
    path = bundle / row['path']
    require(path.is_file() and not path.is_symlink(), 'missing or symlink bundle artifact')
    require(path.stat().st_size == row['bytes'] and file_digest(path) == hash_value(row['sha256']),
            'bundle artifact bytes/hash differ')
    return path


def validate(bundle, expected=None):
    bundle = Path(os.path.abspath(bundle))
    with directory(bundle):
        pass
    index = load_json(bundle / 'index.json')
    if expected:
        require(file_digest(bundle / 'index.json') == hash_value(expected), 'external index pin differs')
    require(index['schema'] == 1 and 0 < len(index['parts']) <= 512, 'unsupported bundle index')
    require(index['manifest']['path'] == 'manifest.json', 'unexpected manifest filename')
    manifest = load_json(checked_file(bundle, index['manifest']))
    require(manifest['schema'] == 1 and manifest['prefix'] == PREFIX and
            0 < manifest['chunk_bytes'] <= CHUNK, 'unsupported manifest domain')
    files = manifest['files']; objects = manifest['objects']
    require(len(files) == index['file_count'] <= FILE_LIMIT and len(objects) == index['unique_objects'],
            'bundle counts differ')
    seen = set(); total = 0; referenced = set()
    for row in files:
        relative(row['path']); require(row['path'].startswith(PREFIX + '/'), 'file outside review subtree')
        require(row['path'] not in seen, 'duplicate destination path'); seen.add(row['path'])
        hash_value(row['sha256']); require(type(row['bytes']) is int and row['bytes'] >= 0, 'invalid file size')
        require(isinstance(row['chunks'], list), 'invalid chunk sequence')
        total += row['bytes']; size = 0
        for sha in row['chunks']:
            hash_value(sha); require(sha in objects, 'missing object descriptor')
            size += objects[sha]['bytes']; referenced.add(sha)
        require(size == row['bytes'], 'file/chunk byte counts differ')
        require(bool(row['chunks']) == bool(row['bytes']), 'invalid empty file representation')
    for path in seen:
        require(not any('/'.join(path.split('/')[:n]) in seen for n in range(1, len(path.split('/')))),
                'file/directory destination collision')
    require(total <= DATA_LIMIT, 'materialisation byte bound exceeded')
    require(referenced == set(objects) and total == index['original_bytes'], 'unreferenced object or total mismatch')
    parts = {}
    for row in index['parts']:
        name = row['path']; relative(name)
        require(name.startswith('part-') and name.endswith('.zip') and name not in parts, 'invalid or duplicate part')
        require(type(row['bytes']) is int and 0 < row['bytes'] < PART_LIMIT, 'archive byte bound exceeded')
        parts[name] = checked_file(bundle, row)
    grouped = {name: {} for name in parts}
    for sha, row in objects.items():
        hash_value(sha)
        require(row['part'] in parts and row['entry'] == 'objects/' + sha, 'invalid object location')
        require(type(row['bytes']) is int and 0 < row['bytes'] <= manifest['chunk_bytes'], 'invalid object size')
        grouped[row['part']][row['entry']] = (sha, row['bytes'])
    require(sum(row['bytes'] for row in objects.values()) <= DATA_LIMIT, 'object cache byte bound exceeded')
    with tempfile.TemporaryDirectory(prefix='webfold-review-objects-') as temporary:
        cache = Path(temporary)
        for name, path in parts.items():
            with zipfile.ZipFile(path) as archive:
                infos = archive.infolist(); names = [info.filename for info in infos]
                require(len(names) == len(set(names)) and set(names) == set(grouped[name]) | {MARKER},
                        'duplicate, missing or unexpected ZIP member')
                for info in infos:
                    require(info.external_attr >> 16 == 0o100644 and not info.is_dir(), 'nonregular ZIP member')
                    limit = 65 if info.filename == MARKER else grouped[name][info.filename][1]
                    require(info.file_size == limit, 'ZIP object size differs')
                    data = archive.read(info)
                    if info.filename == MARKER:
                        require(data == (index['manifest']['sha256'] + '\n').encode(), 'embedded manifest pin differs')
                    else:
                        sha, size = grouped[name][info.filename]
                        require(len(data) == size and digest(data) == sha, 'object bytes/hash differ')
                        (cache / sha).write_bytes(data)
        for row in files:
            full = hashlib.sha256()
            for sha in row['chunks']:
                full.update((cache / sha).read_bytes())
            require(full.hexdigest() == row['sha256'], 'complete file hash differs')
        yield manifest, cache


@contextmanager
def destination(root, name, create):
    parts = relative(name)
    with directory(root, create=create) as fd:
        current = os.dup(fd)
        try:
            for part in parts[:-1]:
                if create:
                    try:
                        os.mkdir(part, dir_fd=current)
                    except FileExistsError:
                        pass
                following = os.open(part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=current)
                os.close(current); current = following
            yield current, parts[-1]
        finally:
            os.close(current)


def existing_matches(fd, name, row):
    try:
        file_fd = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=fd)
    except FileNotFoundError:
        return False
    with os.fdopen(file_fd, 'rb') as stream:
        require(stat.S_ISREG(os.fstat(stream.fileno()).st_mode), 'destination is not a regular file')
        full = hashlib.sha256(); total = 0
        for data in iter(lambda: stream.read(CHUNK), b''):
            full.update(data); total += len(data)
    require(total == row['bytes'] and full.hexdigest() == row['sha256'], 'existing destination differs; refusing overwrite')
    return True


def publish(fd, temporary, name, row):
    """Link the staged bytes into place without replacement; converge on a prior publication.

    A resumed or concurrent run may have linked this exact name between `existing_matches`
    and the link below. That is success, not failure, provided the name now holds exactly
    this row's bytes; anything else keeps the overwrite refusal.
    """
    try:
        os.link(temporary, name, src_dir_fd=fd, dst_dir_fd=fd, follow_symlinks=False)
        return 'written'
    except FileExistsError:
        require(existing_matches(fd, name, row),
                'destination name appeared with differing bytes; refusing overwrite')
        return 'reused'


def reclaim_temporaries(fd, protected):
    """Remove the staging names an interrupted run abandoned in this directory.

    Only regular files named TEMP_PREFIX + 24 hex digits, and never a name this bundle
    publishes, are removed: the sweep reclaims this materializer's own output alone.
    """
    reclaimed = 0
    for entry in os.listdir(fd):
        if (not entry.startswith(TEMP_PREFIX) or
                len(entry) != len(TEMP_PREFIX) + TEMP_SUFFIX_LENGTH or entry in protected):
            continue
        if not all(c in '0123456789abcdef' for c in entry[len(TEMP_PREFIX):]):
            continue
        try:
            if not stat.S_ISREG(os.lstat(entry, dir_fd=fd).st_mode):
                continue
            os.unlink(entry, dir_fd=fd)
        except FileNotFoundError:
            continue  # A concurrent run reclaimed it first.
        reclaimed += 1
    return reclaimed


def sibling_names(manifest):
    """Map each destination directory to the names this bundle publishes inside it."""
    result = {}
    for row in manifest['files']:
        parent = PurePosixPath(row['path']).parent
        result.setdefault(parent.as_posix(), set()).add(PurePosixPath(row['path']).name)
    return result


def verify(bundle, expected=None, root=None):
    written = 0; reused = 0; reclaimed = 0
    for manifest, cache in validate(bundle, expected):
        if root is not None:
            # Preflight every existing path before creating any missing file.
            for row in manifest['files']:
                try:
                    with destination(root, row['path'], False) as (fd, name):
                        existing_matches(fd, name, row)
                except FileNotFoundError:
                    pass
            siblings = sibling_names(manifest)
            for row in manifest['files']:
                with destination(root, row['path'], True) as (fd, name):
                    reclaimed += reclaim_temporaries(fd, siblings[PurePosixPath(row['path']).parent.as_posix()])
                    if existing_matches(fd, name, row):
                        reused += 1
                        continue
                    temporary = TEMP_PREFIX + os.urandom(12).hex()
                    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW
                    output_fd = os.open(temporary, flags, 0o644, dir_fd=fd)
                    try:
                        with os.fdopen(output_fd, 'wb') as stream:
                            for sha in row['chunks']:
                                stream.write((cache / sha).read_bytes())
                            stream.flush(); os.fsync(stream.fileno())
                        # Atomic no-replacement publication, even after a concurrent writer.
                        outcome = publish(fd, temporary, name, row)
                        written += outcome == 'written'; reused += outcome == 'reused'
                    finally:
                        os.unlink(temporary, dir_fd=fd)
            for row in manifest['files']:
                with destination(root, row['path'], False) as (fd, name):
                    require(existing_matches(fd, name, row), 'materialised file is absent')
        return {'files': len(manifest['files']), 'objects': len(manifest['objects']), 'written': written,
                'reused': reused, 'reclaimed_temporaries': reclaimed,
                'index_sha256': file_digest(Path(bundle) / 'index.json')}
    raise ValueError('bundle validation did not complete')


def self_test():
    with tempfile.TemporaryDirectory(prefix='webfold-review-bundle-test-') as temporary:
        base = Path(temporary); source = base / 'source'; source.mkdir()
        (source / 'a').write_bytes(b'alpha\0\xff'); (source / 'duplicate').write_bytes((source / 'a').read_bytes())
        (source / 'empty').write_bytes(b''); (source / 'nested').mkdir()
        (source / 'nested/binary').write_bytes(b''.join(hashlib.sha256(str(i).encode()).digest() for i in range(296)))
        report = pack(source, base / 'bundle', chunk=1024, target=4096)
        pack(source, base / 'again', chunk=1024, target=4096)
        require(inventory(base / 'bundle') == inventory(base / 'again'), 'deterministic membership differs')
        for name in inventory(base / 'bundle'):
            require((base / 'bundle' / name).read_bytes() == (base / 'again' / name).read_bytes(), 'deterministic bytes differ')
        pin = report['index_sha256']; cold = base / 'cold'
        verify(base / 'bundle', pin, cold); require(verify(base / 'bundle', pin, cold)['written'] == 0, 'repeat materialisation rewrote files')
        for name in inventory(source):
            require((source / name).read_bytes() == (cold / PREFIX / name).read_bytes(), 'cold checkout bytes differ')
        controls = []
        def rejected(label, operation):
            try:
                operation()
            except (ValueError, OSError, zipfile.BadZipFile, KeyError):
                controls.append(label)
            else:
                raise AssertionError('fault survived: ' + label)
        part = next((base / 'bundle').glob('part-*.zip')); saved = part.read_bytes()
        part.unlink(); rejected('missing-part', lambda: verify(base / 'bundle')); part.write_bytes(saved)
        part.write_bytes(saved[:-1] + bytes([saved[-1] ^ 1])); rejected('corrupt-part', lambda: verify(base / 'bundle')); part.write_bytes(saved)
        rejected('external-pin', lambda: verify(base / 'bundle', '0' * 64))
        changed = cold / PREFIX / 'a'; changed.write_bytes(b'changed')
        rejected('existing-change', lambda: verify(base / 'bundle', root=cold))
        require(changed.read_bytes() == b'changed', 'changed file was overwritten')
        changed.unlink(); changed.symlink_to(source / 'a')
        rejected('destination-symlink', lambda: verify(base / 'bundle', root=cold)); changed.unlink()
        parent = base / 'link-root'; parent.symlink_to(cold, target_is_directory=True)
        rejected('ancestor-symlink', lambda: verify(base / 'bundle', root=parent))
        rejected('traversal', lambda: relative('../../outside'))
        rejected('absolute', lambda: relative('/outside'))
        # Resumption: an interrupted run leaves a partial tree and an abandoned staging
        # name. A publication landing inside this run's probe/link window is convergence.
        resumed = base / 'resumed'; verify(base / 'bundle', pin, resumed)
        raced = PREFIX + '/a'; raced_bytes = (resumed / raced).read_bytes()
        (resumed / raced).unlink(); (resumed / PREFIX / 'empty').unlink()
        (resumed / PREFIX / (TEMP_PREFIX + 'cfe717a3f17a1c9ef1bec252')).write_bytes(b'abandoned staging')
        original = existing_matches; probes = {}

        def colliding(payload):
            def probe(fd, name, row):
                probes[row['path']] = probes.get(row['path'], 0) + 1
                if row['path'] == raced and probes[row['path']] == 2:
                    # A prior run's atomic publication lands between the probe and the link.
                    out = os.open(name, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o644, dir_fd=fd)
                    os.write(out, payload); os.close(out); return False
                return original(fd, name, row)
            return probe
        for payload, label in [(raced_bytes, None), (b'foreign bytes', 'publication-race-differs')]:
            probes.clear(); (resumed / raced).unlink(missing_ok=True)
            globals()['existing_matches'] = colliding(payload)
            try:
                resumed_report = verify(base / 'bundle', pin, resumed)
            except (ValueError, OSError, zipfile.BadZipFile, KeyError) as error:
                require(label is not None, 'exact resumed publication was refused: ' + str(error))
                controls.append(label)
                require((resumed / raced).read_bytes() == payload, 'refused publication was overwritten')
            else:
                require(label is None, 'differing publication was accepted')
                require(resumed_report['reclaimed_temporaries'] == 1, 'abandoned staging name not reclaimed')
                require(resumed_report['written'] + resumed_report['reused'] == resumed_report['files'],
                        'resume accounting is incomplete')
                require((resumed / raced).read_bytes() == raced_bytes, 'converged publication lost bytes')
            finally:
                globals()['existing_matches'] = original
        (resumed / raced).write_bytes(raced_bytes)
        require(verify(base / 'bundle', pin, resumed)['written'] == 0, 'resumed materialisation rewrote files')
        # Rebind descriptors to an internally changed manifest: path guards must
        # still reject it without relying solely on the external index pin.
        index_path = base / 'bundle/index.json'; manifest_path = base / 'bundle/manifest.json'
        index_saved = index_path.read_bytes(); manifest_saved = manifest_path.read_bytes()
        for label, alteration in [('manifest-traversal', lambda rows: rows[0].update(path=PREFIX+'/../escape')),
                                   ('duplicate-destination', lambda rows: rows.append(dict(rows[0]))),
                                   ('file-directory-collision', lambda rows: rows[0].update(path=PREFIX+'/nested'))]:
            manifest = json.loads(manifest_saved); alteration(manifest['files'])
            data = canonical(manifest); manifest_path.write_bytes(data); index = json.loads(index_saved)
            index['manifest'].update(bytes=len(data), sha256=digest(data)); index['file_count'] = len(manifest['files'])
            index_path.write_bytes(canonical(index)); rejected(label, lambda: verify(base / 'bundle'))
            manifest_path.write_bytes(manifest_saved); index_path.write_bytes(index_saved)
        verify(base / 'bundle', pin)
        require(report['parts'] > 1, 'split archive boundary not exercised')
        return {'grade': 'tested', 'cold_exact_files': 4, 'deterministic': True, 'restored_verified': True,
                'negative_controls': controls, 'network': False}


def inventory_index(bundle, expected, output, executable, reuse_pin=None):
    """Publish a shared immutable index only from an externally pinned verified bundle."""
    require(expected is not None, 'inventory requires external bundle pin')
    require(output is not None and executable is not None, 'inventory requires output and Wirefold executable')
    require(not output.resolve().is_relative_to(bundle.resolve()), 'index output must be outside bundle')
    for manifest, _ in validate(bundle, expected):
        if reuse_pin is not None:
            result = subprocess.run([str(executable.resolve()), 'check', str(output), hash_value(reuse_pin)],
                                    text=True, capture_output=True, check=True)
        else:
            payload = ''.join(sha + '\n' for sha in sorted(manifest['objects']))
            result = subprocess.run([str(executable.resolve()), 'build', str(output)],
                                    input=payload, text=True, capture_output=True, check=True)
        root = hash_value(result.stdout.strip())
        packed = output / 'inventory.pack'
        require(not packed.is_symlink(), 'unsafe inventory pack')
        command = 'pack-check' if packed.exists() else 'pack'
        receipt = subprocess.check_output([str(executable.resolve()), command, str(output), root, str(packed)],
                                          text=True).split()
        require(len(receipt) == 2 and int(receipt[1]) == packed.stat().st_size, 'invalid pack receipt')
        # A valid root from a different bundle is not this bundle's inventory.
        with packed.open('rb') as stream:
            require(all(stream.read(32) == bytes.fromhex(sha) for sha in sorted(manifest['objects']))
                    and not stream.read(1), 'inventory does not match verified bundle')
        return {'bundle_sha256': expected, 'inventory_sha256': root,
                'inventory_pack_sha256': hash_value(receipt[0]), 'inventory_pack_bytes': int(receipt[1]),
                'unique_objects': len(manifest['objects']), 'inventory_reused': reuse_pin is not None}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument('--pack', type=Path); mode.add_argument('--verify', type=Path)
    mode.add_argument('--inventory-index', type=Path); mode.add_argument('--materialize', type=Path); mode.add_argument('--self-test', action='store_true')
    parser.add_argument('--output', type=Path); parser.add_argument('--root', type=Path)
    parser.add_argument('--expected-index-sha256'); parser.add_argument('--wirefold-inventory', type=Path); parser.add_argument('--reuse-inventory-sha256')
    args = parser.parse_args()
    if args.pack:
        require(args.output is not None, '--pack requires --output')
        result = pack(args.pack, args.output)
    elif args.self_test:
        result = self_test()
    elif args.inventory_index:
        result = inventory_index(args.inventory_index, args.expected_index_sha256, args.output, args.wirefold_inventory, args.reuse_inventory_sha256)
    elif args.materialize:
        require(args.root is not None, '--materialize requires --root')
        result = verify(args.materialize, args.expected_index_sha256, args.root)
    else:
        result = verify(args.verify, args.expected_index_sha256)
    print(json.dumps(result, indent=2))


if __name__ == '__main__':
    try:
        main()
    except (ValueError, OSError, KeyError, TypeError, zipfile.BadZipFile, subprocess.CalledProcessError) as error:
        print('FAIL: ' + str(error), file=sys.stderr)
        raise SystemExit(1)

