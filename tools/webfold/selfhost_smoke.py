#!/usr/bin/env python3
"""Native standalone smoke. Requires real binaries and live Wikipedia/example.com.
All child state/logs stay in --work-dir; children are killed in finally. No cloud env inherited.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import time
import urllib.error
import urllib.request


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--api-bin', required=True, type=Path)
    parser.add_argument('--iotadb-bin', required=True, type=Path)
    parser.add_argument('--work-dir', required=True, type=Path)
    args = parser.parse_args()
    root = args.work_dir.resolve()
    root.mkdir(parents=True, exist_ok=False)
    api = root / 'webfold-api'
    shutil.copy2(args.api_bin, api)
    ports = []
    for _ in range(4):
        with socket.socket() as sock:
            sock.bind(('127.0.0.1', 0))
            ports.append(sock.getsockname()[1])
    http, resp, pg, app = ports
    token = 'smoke-only-token-012345678901234567890'
    base = {'PATH': os.environ['PATH'], 'HOME': os.environ['HOME']}
    children, logs = [], []

    def start():
        log = open(root / 'iotadb.log', 'ab')
        logs.append(log)
        children.append(subprocess.Popen(
            [str(args.iotadb_bin.resolve()), str(http), str(resp), str(pg)],
            env=base | {'SANGDB_DATA_DIR': str(root / 'data')}, stdout=log, stderr=log))
        for _ in range(100):
            try:
                with socket.create_connection(('127.0.0.1', resp), timeout=.2) as sock:
                    sock.sendall(b'*1\r\n$4\r\nPING\r\n')
                    assert sock.recv(100).startswith(b'+')
                break
            except (OSError, AssertionError):
                time.sleep(.05)
        else:
            raise RuntimeError('iotaDB did not become ready')
        env = base | {
            'IOTADB_HTTP_ADDR': f'127.0.0.1:{http}', 'IOTADB_RESP_ADDR': f'127.0.0.1:{resp}',
            'WEBFOLD_LISTEN': f'127.0.0.1:{app}', 'WEBFOLD_API_TOKEN': token,
            'WEBFOLD_SCOPE': 'standalone-smoke', 'WEBFOLD_SEARCH_ENGINES': 'wikipedia',
        }
        log = open(root / 'api.log', 'ab')
        logs.append(log)
        child = subprocess.Popen([str(api)], env=env, stdout=log, stderr=log)
        children.append(child)
        for _ in range(100):
            try:
                with urllib.request.urlopen(f'http://127.0.0.1:{app}/ready', timeout=1) as response:
                    assert response.status == 200
                return
            except (OSError, AssertionError):
                if child.poll() is not None:
                    raise RuntimeError('API exited; see api.log')
                time.sleep(.05)
        raise RuntimeError('API did not become ready')

    def stop():
        for child in children:
            if child.poll() is None:
                child.kill()
            child.wait()
        children.clear()

    def request(path, body, auth=True):
        headers = {'Content-Type': 'application/json'}
        if auth:
            headers['Authorization'] = 'Bearer ' + token
        req = urllib.request.Request(f'http://127.0.0.1:{app}{path}',
                                     data=json.dumps(body).encode(), headers=headers)
        try:
            with urllib.request.urlopen(req, timeout=130) as response:
                return response.status, json.load(response)
        except urllib.error.HTTPError as error:
            return error.code, json.load(error)

    try:
        start()
        security = []
        for body, auth, expected in [({'q': 'rust'}, False, 401),
                                      ({'q': 'rust', 'scope': 'victim'}, True, 400),
                                      ({'q': 'rust', 'external': ['google']}, True, 400)]:
            status, _ = request('/v1/search', body, auth)
            assert status == expected, (status, expected)
            security.append(status)
        status, crawl = request('/v1/crawl', {'url': 'https://example.com', 'max_pages': 1, 'max_depth': 0})
        assert status == 200 and crawl['indexed'] == 1, (status, crawl)
        status, blocked = request('/v1/crawl', {'url': 'http://127.0.0.1:1', 'max_pages': 1})
        assert status == 200 and blocked['indexed'] == 0 and blocked['failed'], blocked
        status, before = request('/v1/search', {'q': 'Rust programming language', 'n': 5})
        assert status == 200 and before['results'] and not before['cached'], (status, before)
        stop()
        start()
        status, after = request('/v1/search', {'q': 'Rust programming language', 'n': 5})
        assert status == 200 and after['cached'] and after['results'] == before['results'], (status, after)
        # Different query: this must read the real persisted corpus, not the cached native search.
        status, own = request('/v1/search', {'q': 'example domain', 'n': 50})
        assert status == 200 and any(r['url'].rstrip('/') == 'https://example.com' for r in own['results']), own
        result = {'security_statuses': security, 'crawl_indexed': crawl['indexed'],
                  'private_destination_refused': True, 'native_results': len(before['results']),
                  'cache_survives_SIGKILL': after['cached'], 'corpus_survives_SIGKILL': True,
                  'environment': 'no SaaS/provider credentials or cloud env inherited'}
        (root / 'result.json').write_text(json.dumps(result, indent=2) + '\n')
        print(json.dumps(result, indent=2))
    finally:
        stop()
        for log in logs:
            log.close()


if __name__ == '__main__':
    main()
