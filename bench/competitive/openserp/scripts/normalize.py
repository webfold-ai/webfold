#!/usr/bin/env python3
"""Normalize already-parsed OpenSERP rows; this script never parses HTML."""
import argparse
import json
from pathlib import Path
from urllib.parse import urlsplit, urlunsplit


def normalize_url(value: str) -> str:
    if not value:
        return ""
    parts = urlsplit(value.strip())
    return urlunsplit((parts.scheme.lower(), parts.netloc.lower(), parts.path, parts.query, ""))


def normalize_text(value: str) -> str:
    return " ".join(value.split())


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--input", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()

    with args.input.open(encoding="utf-8") as source, args.output.open("w", encoding="utf-8") as dest:
        for line in source:
            row = json.loads(line)
            row["normalizer"] = "field-only-v1"
            row["results"] = [
                {
                    "rank": item["rank"],
                    "absolute_rank": item["absolute_rank"],
                    "url": normalize_url(item["url"]),
                    "title": normalize_text(item["title"]),
                    "snippet": normalize_text(item["snippet"]),
                    "ad": item["ad"],
                }
                for item in row["results"]
            ]
            dest.write(json.dumps(row, sort_keys=True) + "\n")


if __name__ == "__main__":
    main()
