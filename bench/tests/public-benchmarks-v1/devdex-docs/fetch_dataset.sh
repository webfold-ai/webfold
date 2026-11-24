#!/bin/sh
# Downloads DevDex's public docs-track records at a PINNED revision into ./data (gitignored). Repo MIT (Copyright (c) 2025 Firecrawl).
set -e
cd "$(dirname "$0")"
REV=2118595750c971b6460f0674ecf6ca9390f1fc8c   # firecrawl/benchmark-devdex HEAD, read 2026-11-12
mkdir -p data
curl -sSL --fail -o data/docs_public.jsonl "https://raw.githubusercontent.com/firecrawl/benchmark-devdex/$REV/devdex/gt/docs_public.jsonl"
curl -sSL --fail -o data/LICENSE "https://raw.githubusercontent.com/firecrawl/benchmark-devdex/$REV/LICENSE"
curl -sSL --fail -o data/README.md "https://raw.githubusercontent.com/firecrawl/benchmark-devdex/$REV/README.md"
if [ "$1" = "--update-checksums" ]; then (cd data && sha256sum docs_public.jsonl LICENSE README.md) > CHECKSUMS; fi
(cd data && sha256sum -c ../CHECKSUMS)
