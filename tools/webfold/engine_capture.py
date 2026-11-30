#!/usr/bin/env python3
"""Record one real answer per engine, so the registry's parsers can be tested
without the network.

The tool asks each engine one question, once, and saves the answer next to a
record of what happened. A parser test then reads the saved answer; it never
reaches the engine. That is the whole point of the tool: an engine's parser
is only testable if there is a saved answer to test it against, and a saved
answer is only honest if the tool says where it came from.

What it guarantees:

* one request per engine — the tool never retries and never asks twice,
* the shared 3.2 s slot between requests, so a run of 40 engines is one
  request every 3.2 s and not 40 requests at once,
* a failure is recorded as a failure. A refused answer (a captcha, a soft
  block, a rate limit) is written as `refused` with the reason, never as an
  empty answer, and it never becomes a fixture.

The URLs come from the registry table (`examples/fixtures/search/engines/registry.json`),
which the Rust side generates from the registry itself, so the tool asks for
exactly what webfold asks for. Regenerate it with:

    cargo test --lib --no-default-features --features native,osint,secrets \
        -- --ignored write_the_registry_table

Usage:

    python3 tools/webfold/engine_capture.py --all
    python3 tools/webfold/engine_capture.py --engine wikipedia --engine hn
    python3 tools/webfold/engine_capture.py --all --dry-run

One answer per engine is the limit. A committed answer is a third party's
content: committing one needs the licence and terms-of-service check the
owner does, not this tool.
"""

from __future__ import annotations

import argparse
import datetime
import json
import os
import pathlib
import sys
import time
import urllib.error
import urllib.request

REPO = pathlib.Path(__file__).resolve().parents[2]
DEFAULT_TABLE = REPO / "examples" / "fixtures" / "search" / "engines" / "registry.json"
DEFAULT_OUT = REPO / "examples" / "fixtures" / "search" / "engines"

#: The shared slot between requests, in seconds.
SLOT_SECONDS = 3.2

#: The agent webfold sends. The descriptive one the Wikimedia and OpenAlex
#: pools ask for is the default.
USER_AGENT = (
    "webfold/{version} (+https://github.com/webfold-ai/webfold)".format(
        version=os.environ.get("WEBFOLD_VERSION", "0.1")
    )
)

#: Markers of a challenge page. A result page that merely mentions a captcha
#: is not a challenge, so the bare word is only evidence when the page holds
#: no result links.
CHALLENGE_MARKERS = (
    "cf-turnstile",
    "g-recaptcha",
    "unusual traffic",
    "not a robot",
    "verify that you are not a robot",
    "anomaly detected",
    "bots use duckduckgo too",
    "before you continue",
    "human verification",
    "enablejs",
    "are you a robot",
    "solve the captcha",
    "access denied",
)


def percent_encode(text: str) -> str:
    """Encode a query the way the registry's URL template does."""
    out = []
    for byte in text.encode("utf-8"):
        char = chr(byte)
        if char.isascii() and (char.isalnum() or char in "-_.~"):
            out.append(char)
        elif char == " ":
            out.append("+")
        else:
            out.append("%%%02X" % byte)
    return "".join(out)


def build_url(engine: dict, query: str) -> str:
    """The URL the registry's template builds for a query."""
    return "%s%s%s" % (engine["url_prefix"], percent_encode(query), engine["url_suffix"])


def extension_for(engine: dict) -> str:
    """The file extension the saved answer gets."""
    if engine.get("shape") == "serp":
        return "html"
    if engine.get("parser") == "arxiv":
        return "xml"
    return "json"


def challenge_in(body: str) -> str | None:
    """The reason this answer is a refusal, or None if it is an answer."""
    low = body.lower()
    hits = [marker for marker in CHALLENGE_MARKERS if marker in low]
    if hits:
        return "challenge: " + ", ".join(hits[:3])
    if "captcha" in low and body.count("http") < 20:
        return "challenge: captcha"
    return None


def capture(engine: dict, query: str, out: pathlib.Path, timeout: int) -> dict:
    """Ask one engine one question and record what came back."""
    url = build_url(engine, query)
    now = datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds")
    record = {
        "engine": engine["name"],
        "query": query,
        "url": url,
        "status": 0,
        "outcome": "error",
        "error": None,
        "fixture": None,
        "captured_at": now,
    }
    request = urllib.request.Request(
        url,
        headers={
            "User-Agent": os.environ.get("WEBFOLD_USER_AGENT", USER_AGENT),
            "Accept": "text/html,application/json,application/atom+xml;q=0.9,*/*;q=0.8",
            "Accept-Language": "en",
        },
    )
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            raw = response.read()
            record["status"] = int(response.status)
    except urllib.error.HTTPError as error:
        raw = error.read() if hasattr(error, "read") else b""
        record["status"] = int(error.code)
        record["error"] = "HTTP %d" % error.code
    except Exception as error:  # network, TLS, timeout, DNS
        record["error"] = "%s: %s" % (type(error).__name__, error)
        raw = b""

    body = raw.decode("utf-8", errors="replace")
    if record["error"] is None:
        refusal = challenge_in(body)
        if refusal:
            record["outcome"] = "refused"
            record["error"] = refusal
            # The refusal is kept as evidence, under a name that can never be
            # mistaken for a fixture.
            refused = out / ("%s.refused.%s" % (engine["name"], extension_for(engine)))
            refused.write_text(body, encoding="utf-8")
        else:
            record["outcome"] = "captured"
            name = "%s.%s" % (engine["name"], extension_for(engine))
            (out / name).write_text(body, encoding="utf-8")
            record["fixture"] = name
    else:
        # The body of a failed request is kept as evidence too, under the same
        # name that can never be mistaken for a fixture.
        if record["status"]:
            refused = out / ("%s.refused.%s" % (engine["name"], extension_for(engine)))
            refused.write_text(body, encoding="utf-8")
    (out / ("%s.capture.json" % engine["name"])).write_text(
        json.dumps(record, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )
    return record


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--table", type=pathlib.Path, default=DEFAULT_TABLE)
    parser.add_argument("--out", type=pathlib.Path, default=DEFAULT_OUT)
    parser.add_argument("--engine", action="append", default=[], help="an engine to capture")
    parser.add_argument("--all", action="store_true", help="capture every engine in the table")
    parser.add_argument("--query", default=None, help="the question to ask")
    parser.add_argument("--timeout", type=int, default=25, help="seconds per request")
    parser.add_argument(
        "--slot-seconds",
        type=float,
        default=SLOT_SECONDS,
        help="the shared slot between requests",
    )
    parser.add_argument("--dry-run", action="store_true", help="print the requests, ask nothing")
    args = parser.parse_args(argv)

    if not args.table.exists():
        print("no registry table at %s" % args.table, file=sys.stderr)
        print(
            "generate it with: cargo test --lib --no-default-features "
            "--features native,osint,secrets -- --ignored write_the_registry_table",
            file=sys.stderr,
        )
        return 2
    table = json.loads(args.table.read_text(encoding="utf-8"))
    engines = table["engines"]
    query = args.query or table.get("query") or "rust programming language"

    if args.engine:
        wanted = {name.lower() for name in args.engine}
        engines = [e for e in engines if e["name"].lower() in wanted]
        missing = wanted - {e["name"].lower() for e in engines}
        if missing:
            print("unknown engines: %s" % ", ".join(sorted(missing)), file=sys.stderr)
            return 2
    elif not args.all:
        parser.print_help()
        return 2

    args.out.mkdir(parents=True, exist_ok=True)
    for index, engine in enumerate(engines):
        url = build_url(engine, query)
        if args.dry_run:
            print("%s\t%s" % (engine["name"], url))
            continue
        if index:
            time.sleep(args.slot_seconds)
        record = capture(engine, query, args.out, args.timeout)
        print(
            "%s: %s %s %s"
            % (
                record["engine"],
                record["outcome"],
                record["status"],
                record["error"] or record["fixture"] or "",
            )
        )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
