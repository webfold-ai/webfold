"""The fixture server: one fixture directory, served on loopback over plain HTTP.

The sibling benchmark's `FixtureServer` does the work (routes, headers, `__BASE__`, 404s,
gzip); this module only starts it without TLS and gives the bench a context manager:

    with serve_fixture(FIXTURES / "image-alt") as srv:
        url = srv.base + "/"

Plain HTTP on 127.0.0.1: no certificate is involved, and no tool is run with certificate
verification changed. The second origin (`__ORIGIN2__`) is not needed here: every fixture is
served from one origin.
"""
from __future__ import annotations

import sys
from contextlib import contextmanager
from pathlib import Path

BENCH_DIR = Path(__file__).resolve().parent
SIBLING = BENCH_DIR.parent / "seo-audit-bench"
sys.path.append(str(SIBLING))  # appended, as in the sibling benches

from serve import FixtureServer  # noqa: E402  (sibling benchmark, reused by import)


@contextmanager
def serve_fixture(site_dir):
    """Serve one fixture directory on 127.0.0.1 over plain HTTP."""
    server = FixtureServer(Path(site_dir), port=0, tls=False)
    server.start()
    try:
        yield server
    finally:
        server.stop()
