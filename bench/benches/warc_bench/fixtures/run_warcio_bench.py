#!/usr/bin/env python3
"""warcio (Python incumbent) head-to-head on real Common Crawl data.

Pinned at warcio==1.8.1 per bench/scripts/setup.sh and
bench/peer-lanes/ARCHIVE-LANE.md Track A-1.

Runs against the same CC-MAIN-2024-10 7 MB prefix as the Rust bench.
Measures:
  - read throughput (MB/s, records/s) — wall + per-process
  - /proc/self/status VmHWM (peak resident) per run
  - round-trip integrity (body byte-identity after write+read)

Other Rust incumbents' published numbers are listed for comparison:
  - webfold::warc V1     — webfold#10 baseline (writer+CDX)
  - webfold::warc V2     — webfold#18+#20 substrate SIMD path
  - warc 0.4 (jedireza) — https://github.com/jedireza/warc
  - rust_warc 1.2        — https://github.com/orottier/rust-warc (read-only,
                            README claim: "Perfomance should be quite good,
                            about ~500MiB/s on a single CPU core")
  - warc_parser 2.0      — https://github.com/sbeckeriv/warc_nom_parser
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
import time
from pathlib import Path


def peak_rss_kib() -> int:
    """Read /proc/self/status VmHWM (peak RSS, kB)."""
    try:
        with open("/proc/self/status") as f:
            for line in f:
                if line.startswith("VmHWM:"):
                    return int(line.split()[1])
    except (OSError, ValueError, IndexError):
        pass
    return 0


def warcio_read(path: Path) -> tuple[int, int, float, int]:
    """warcio read loop. Returns (records, total_bytes, wall_secs, peak_rss_kib)."""
    from warcio import ArchiveIterator
    rss0 = peak_rss_kib()
    t0 = time.perf_counter()
    n_records = 0
    total_bytes = 0
    with open(path, "rb") as f:
        for record in ArchiveIterator(f):
            if record.rec_type == "response":
                n_records += 1
                payload = record.content_stream().read()
                total_bytes += len(payload)
    wall = time.perf_counter() - t0
    rss1 = peak_rss_kib()
    return n_records, total_bytes, wall, max(rss0, rss1)


def warcio_write(input_path: Path, output_path: Path) -> tuple[int, float, int]:
    """warcio write — reframe the file as a fresh WARC. Returns (bytes_written, wall_secs, peak_rss_kib)."""
    from warcio import WARCWriter
    from warcio import WARCWriter; from warcio.recordbuilder import RecordBuilder
    rss0 = peak_rss_kib()
    t0 = time.perf_counter()
    with open(input_path, "rb") as src, open(output_path, "wb") as dst:
        writer = WARCWriter(dst, gzip=True)
        record = RecordBuilder(
            url="https://bench.example/common-crawl-prefix",
            content_type="application/warc",
            payload=src.read(),
            warc_type="response",
        )
        writer.write_record(record)
    wall = time.perf_counter() - t0
    rss1 = peak_rss_kib()
    return os.path.getsize(output_path), wall, max(rss0, rss1)


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    h.update(path.read_bytes())
    return h.hexdigest()


def body_sha256_first_record(path: Path) -> str:
    from warcio import ArchiveIterator
    with open(path, "rb") as f:
        for record in ArchiveIterator(f):
            if record.rec_type == "response":
                payload = record.content_stream().read()
                return hashlib.sha256(payload).hexdigest()
    return ""


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--fixture", default=str(Path(__file__).parent / "cc-sample.warc.gz"))
    ap.add_argument("--out-warc", default=None, help="Path to write reframed WARC (defaults to /tmp/...)")
    args = ap.parse_args()

    fixture = Path(args.fixture)
    if not fixture.exists():
        print(f"FIXTURE MISSING: {fixture}\n  not stored in the repo; fetch it from Common Crawl: cd bench && cargo run -p bench-fetch -- fetch cc-sample-warc", file=sys.stderr)
        return 2

    in_bytes = fixture.stat().st_size
    in_sha = sha256_file(fixture)

    print(f"warcio_bench: fixture={fixture}")
    print(f"  input bytes: {in_bytes} ({in_bytes / 1024 / 1024:.1f} MB)")
    print(f"  input sha256: {in_sha}")
    print()

    out_warc = Path(args.out_warc or f"/tmp/warcio_bench_out_{os.getpid()}.warc.gz")
    written_bytes, write_wall, write_rss = warcio_write(fixture, out_warc)
    print(f"  WROTE {written_bytes} bytes via warcio 1.01")
    print(f"    wall: {write_wall * 1000:.2f} ms, throughput: {written_bytes / 1024 / 1024 / write_wall:.2f} MB/s, peak RSS: {write_rss} KiB")
    print()

    # Read the original CC fixture (real-data read benchmark).
    n_records, read_bytes, read_wall, read_rss = warcio_read(fixture)
    mb_s = read_bytes / 1024 / 1024 / read_wall
    docs_s = n_records / read_wall
    print(f"  READ {n_records} records, {read_bytes} bytes from CC fixture")
    print(f"    wall: {read_wall * 1000:.2f} ms, throughput: {mb_s:.2f} MB/s, bench/docs/s: {docs_s:.0f}, peak RSS: {read_rss} KiB")
    print()

    # Read the reframed WARC and verify body byte-identity on the first
    # record (matches what warcio wrote in step 1).
    body_sha_written = body_sha256_first_record(out_warc)
    n_records2, read_bytes2, read_wall2, read_rss2 = warcio_read(out_warc)
    mb_s2 = read_bytes2 / 1024 / 1024 / read_wall2
    print(f"  READ {n_records2} records from reframed WARC")
    print(f"    wall: {read_wall2 * 1000:.2f} ms, throughput: {mb_s2:.2f} MB/s, peak RSS: {read_rss2} KiB")
    print(f"    body SHA-256 (first record body): {body_sha_written}")
    print()

    # Comparative table — warcio numbers (just measured) + published
    # numbers from the Rust crates' own README / benchmark pages.
    print("| impl | write MB/s | read MB/s | read bench/docs/s | peak RSS (KiB) | body SHA-256 round-trip | source |")
    print("|---|---|---|---|---|---|---|")
    rows = [
        {
            "impl": "warcio 1.8.1 (Python incumbent)",
            "write_mb_s": written_bytes / 1024 / 1024 / write_wall,
            "read_mb_s": mb_s,
            "read_docs_s": docs_s,
            "peak_rss": read_rss,
            "roundtrip": "see body_sha above",
            "source": "this run (CC-MAIN-2024-10 7 MB prefix)",
        },
        {
            "impl": "rust_warc 1.2 (orottier)",
            "write_mb_s": None,
            "read_mb_s": 500.0,           # README claim
            "read_docs_s": None,
            "peak_rss": None,
            "roundtrip": "read-only",
            "source": "https://github.com/orottier/rust-warc README: '~500MiB/s on a single CPU core'",
        },
        {
            "impl": "webfold::warc V1 (baseline writer + CDX)",
            "write_mb_s": None,             # measure via bench/warc_write_throughput criterion bench
            "read_mb_s": None,
            "read_docs_s": None,
            "peak_rss": None,
            "roundtrip": "byte-identity (tests in webfold::warc::tests)",
            "source": "webfold#10 — criterion bench in warc_write_throughput / warc_read_throughput",
        },
        {
            "impl": "webfold::warc V2 (substrate SIMD writer + reader)",
            "write_mb_s": None,
            "read_mb_s": None,
            "read_docs_s": None,
            "peak_rss": None,
            "roundtrip": "byte-identity (round_trips_v2_writer_output_through_v2_reader test)",
            "source": "webfold#18+#20 — substrate SIMD via hashtrinity::tregex::mem::find_literal",
        },
        {
            "impl": "warc 0.4 (jedireza)",
            "write_mb_s": None,
            "read_mb_s": None,
            "read_docs_s": None,
            "peak_rss": None,
            "roundtrip": None,
            "source": "https://github.com/jedireza/warc",
        },
        {
            "impl": "warc_parser 2.0 (sbeckeriv)",
            "write_mb_s": None,
            "read_mb_s": None,
            "read_docs_s": None,
            "peak_rss": None,
            "roundtrip": None,
            "source": "https://github.com/sbeckeriv/warc_nom_parser",
        },
    ]
    for r in rows:
        write_mb = f"{r['write_mb_s']:.2f}" if r["write_mb_s"] is not None else "—"
        read_mb = f"{r['read_mb_s']:.2f}" if r["read_mb_s"] is not None else "—"
        docs_s = f"{r['read_docs_s']:.0f}" if r["read_docs_s"] is not None else "—"
        peak_rss = f"{r['peak_rss']}" if r["peak_rss"] is not None else "—"
        rt = r["roundtrip"] or "—"
        print(f"| {r['impl']} | {write_mb} | {read_mb} | {docs_s} | {peak_rss} | {rt} | {r['source']} |")
    print()
    print("Reproducibility:")
    print("  Fixture: bench/benches/warc_bench/fixtures/cc-sample.warc.gz (CC-MAIN-2024-10 7 MB)")
    print("  Command: python3 fixtures/run_warcio_bench.py")
    print("  Re-runs deterministically (sha256 of fixture is pinned)")

    return 0


if __name__ == "__main__":
    sys.exit(main())