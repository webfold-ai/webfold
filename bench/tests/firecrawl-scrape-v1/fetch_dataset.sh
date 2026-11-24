#!/bin/sh
# Download the dataset (not committed) and verify it against CHECKSUMS.
set -e
cd "$(dirname "$0")"
mkdir -p dataset
for f in README.md 1-0-0.csv; do
  curl -sSL -o "dataset/$f" "https://huggingface.co/datasets/firecrawl/scrape-content-dataset-v1/resolve/main/$f"
done
sha256sum -c CHECKSUMS
