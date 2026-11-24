#!/usr/bin/env python3
"""Capture a raw TLS ClientHello on localhost and compute its JA3 fingerprint.

No TLS handshake is completed — the server just accepts the TCP connection,
reads exactly one ClientHello record, and closes. This measures what a client
ACTUALLY sends on the wire, independent of any TLS-fingerprinting service
(no third party involved, fully local and reproducible).

Usage: python3 capture_clienthello.py <port> <label> [--timeout SECONDS]
Writes results/<label>.clienthello.json and prints the JA3 string + md5.
"""
import hashlib
import json
import socket
import sys
from pathlib import Path

RESULTS_DIR = Path(__file__).parent / "results"
RESULTS_DIR.mkdir(exist_ok=True)

GREASE = {
    0x0A0A, 0x1A1A, 0x2A2A, 0x3A3A, 0x4A4A, 0x5A5A, 0x6A6A, 0x7A7A,
    0x8A8A, 0x9A9A, 0xAAAA, 0xBABA, 0xCACA, 0xDADA, 0xEAEA, 0xFAFA,
}


def recv_record(conn) -> bytes:
    header = b""
    while len(header) < 5:
        chunk = conn.recv(5 - len(header))
        if not chunk:
            raise ConnectionError("peer closed before sending a full TLS record header")
        header += chunk
    if header[0] != 0x16:
        raise ValueError(f"not a TLS handshake record (content type {header[0]:#x})")
    rec_len = int.from_bytes(header[3:5], "big")
    body = b""
    while len(body) < rec_len:
        chunk = conn.recv(rec_len - len(body))
        if not chunk:
            raise ConnectionError("peer closed mid-record")
        body += chunk
    return header + body


def parse_client_hello(record: bytes) -> dict:
    body = record[5:]
    assert body[0] == 0x01, "not a ClientHello handshake message"
    hs_len = int.from_bytes(body[1:4], "big")
    msg = body[4:4 + hs_len]
    off = 0
    legacy_version = int.from_bytes(msg[off:off + 2], "big"); off += 2
    off += 32  # random
    sid_len = msg[off]; off += 1 + sid_len
    cs_len = int.from_bytes(msg[off:off + 2], "big"); off += 2
    cipher_suites = [int.from_bytes(msg[off + i:off + i + 2], "big") for i in range(0, cs_len, 2)]
    off += cs_len
    cm_len = msg[off]; off += 1 + cm_len  # compression methods

    extensions = []
    curves = []
    point_formats = []
    supported_versions = []
    if off < len(msg):
        ext_total_len = int.from_bytes(msg[off:off + 2], "big"); off += 2
        ext_end = off + ext_total_len
        while off < ext_end:
            etype = int.from_bytes(msg[off:off + 2], "big"); off += 2
            elen = int.from_bytes(msg[off:off + 2], "big"); off += 2
            edata = msg[off:off + elen]; off += elen
            extensions.append(etype)
            if etype == 0x000A:  # supported_groups (curves)
                n = int.from_bytes(edata[0:2], "big")
                curves = [int.from_bytes(edata[2 + i:4 + i], "big") for i in range(0, n, 2)]
            elif etype == 0x000B:  # ec_point_formats
                n = edata[0]
                point_formats = list(edata[1:1 + n])
            elif etype == 0x002B:  # supported_versions
                n = edata[0]
                supported_versions = [int.from_bytes(edata[1 + i:3 + i], "big") for i in range(0, n, 2)]

    def strip_grease(vals):
        return [v for v in vals if v not in GREASE]

    return {
        "legacy_version": legacy_version,
        "cipher_suites": cipher_suites,
        "cipher_suites_no_grease": strip_grease(cipher_suites),
        "extensions": extensions,
        "extensions_no_grease": strip_grease(extensions),
        "curves": curves,
        "curves_no_grease": strip_grease(curves),
        "point_formats": point_formats,
        "supported_versions": supported_versions,
        "has_grease": any(v in GREASE for v in cipher_suites + extensions + curves),
    }


def ja3(parsed: dict) -> tuple[str, str]:
    ver = parsed["legacy_version"]
    ciphers = "-".join(str(c) for c in parsed["cipher_suites_no_grease"])
    exts = "-".join(str(e) for e in parsed["extensions_no_grease"])
    curves = "-".join(str(c) for c in parsed["curves_no_grease"])
    pf = "-".join(str(p) for p in parsed["point_formats"])
    ja3_str = f"{ver},{ciphers},{exts},{curves},{pf}"
    ja3_md5 = hashlib.md5(ja3_str.encode()).hexdigest()
    return ja3_str, ja3_md5


def main():
    if len(sys.argv) < 3:
        print(__doc__)
        sys.exit(1)
    port = int(sys.argv[1])
    label = sys.argv[2]
    timeout = 30.0
    if "--timeout" in sys.argv:
        timeout = float(sys.argv[sys.argv.index("--timeout") + 1])

    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", port))
    srv.listen(1)
    srv.settimeout(timeout)
    print(f"capture_clienthello[{label}]: listening on 127.0.0.1:{port}, waiting up to {timeout}s", flush=True)

    try:
        conn, addr = srv.accept()
    except socket.timeout:
        result = {"label": label, "status": "TIMEOUT_NO_CONNECTION"}
        (RESULTS_DIR / f"{label}.clienthello.json").write_text(json.dumps(result, indent=2))
        print(json.dumps(result, indent=2))
        sys.exit(2)

    conn.settimeout(10)
    try:
        record = recv_record(conn)
        parsed = parse_client_hello(record)
        ja3_str, ja3_md5 = ja3(parsed)
        result = {
            "label": label,
            "status": "OK",
            "peer": str(addr),
            "parsed": parsed,
            "ja3_string": ja3_str,
            "ja3_md5": ja3_md5,
        }
    except Exception as e:
        result = {"label": label, "status": "PARSE_ERROR", "error": str(e)}
    finally:
        try:
            conn.close()
        except Exception:
            pass
        srv.close()

    (RESULTS_DIR / f"{label}.clienthello.json").write_text(json.dumps(result, indent=2))
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
