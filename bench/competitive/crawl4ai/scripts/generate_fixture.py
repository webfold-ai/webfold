#!/usr/bin/env python3
"""Create the frozen, hermetic derivative of Crawl4AI's memory stress site.

This deliberately keeps the upstream generator untouched.  The derivative has
the same page shape (five 200-token paragraphs and three lazy images/page), but
uses per-block deterministic PRNG streams and a local SVG asset.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import random
from pathlib import Path

WORDS = ("lorem ipsum dolor sit amet " * 100).split()
PAGE = """<!doctype html>
<html><head><title>Test Page {page_num}</title><meta charset=\"utf-8\"></head>
<body><h1>Test Page {page_num}</h1>{paragraphs}{images}</body></html>
"""
SVG = """<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"300\" height=\"200\" viewBox=\"0 0 300 200\"><rect width=\"300\" height=\"200\" fill=\"#245\"/><text x=\"20\" y=\"105\" fill=\"#fff\" font-size=\"24\">local benchmark asset</text></svg>\n"""


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write_block(root: Path, block: int, pages: int) -> dict:
    out = root / f"block-{block:02d}"
    images = out / "images"
    images.mkdir(parents=True, exist_ok=True)
    asset = images / "fixture.svg"
    asset.write_text(SVG, encoding="utf-8")
    entries = []
    links = []
    for i in range(pages):
        rng = random.Random(f"crawl4ai-hermetic-v1:block={block}:page={i}")
        paragraphs = "".join(
            f"<p>{' '.join(rng.choices(WORDS, k=200))}</p>" for _ in range(5)
        )
        images_html = "".join(
            f'<img src="images/fixture.svg?slot={slot}" loading="lazy" alt="Local image {slot}">'
            for slot in range(3)
        )
        name = f"page_{i}.html"
        page = out / name
        page.write_text(PAGE.format(page_num=i, paragraphs=paragraphs, images=images_html), encoding="utf-8")
        entries.append({"id": f"block-{block:02d}/page-{i:03d}", "path": name, "sha256": sha256(page), "required_marker": f"Test Page {i}"})
        links.append(f'<a href="{name}">Test Page {i}</a>')
    (out / "index.html").write_text(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Test Site Index</title></head><body><h1>Test Site Index</h1>"
        + "<br>".join(links) + "</body></html>\n", encoding="utf-8"
    )
    return {"id": f"block-{block:02d}", "path": str(out.relative_to(root)), "pages": entries, "asset": {"path": str(asset.relative_to(root)), "sha256": sha256(asset)}}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--blocks", type=int, default=5)
    parser.add_argument("--pages", type=int, default=50)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    manifest = {"schema": 1, "kind": "Crawl4AI hermetic derivative", "upstream_shape": {"paragraphs_per_page": 5, "words_per_paragraph": 200, "images_per_page": 3, "image_loading": "lazy"}, "generator": "bench/scripts/generate_fixture.py", "randomness": "fixed per-block/page seed; no secrets", "assets": "local SVG served by the same local HTTP server to both arms", "blocks": [write_block(args.out, i, args.pages) for i in range(args.blocks)]}
    (args.out / "fixture-manifest.json").write_text(json.dumps(manifest, indent=2, sort_keys=True) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
