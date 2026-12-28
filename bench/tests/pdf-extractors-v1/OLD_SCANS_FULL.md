# Complete old-scans replay

The existing seeded manifest (144 PDFs, including 24 old-scan pages) and the existing runner/scorer defaults remain unchanged. This supplies an additional immutable manifest for the **complete old_scans split**: 98 pages, 526 verified annotated facts (279 present, 70 absent, 177 order), 66,724,931 source PDF bytes. Dataset revision `54a96a6fb6a2bd3b297e59869491db4d3625b711`; existing upstream scorer pin `f7cfe4c22098b154c76b6ec950d1c0a464eecf8d`. All full-group source files have published LFS SHA256 and exact byte length; the annotation JSONL is separately pinned. The manifest contains only identities, checksums and sizes.

Use the already existing `fetch_corpus.py`, `run_extract.py`, and `score.py`; no parallel benchmark implementation. Fetch the verified vendor evaluator via the existing `bench-fetch` workflow and install the existing requirements first. From this directory, using a new private work/output directory:

```sh
manifest="$PWD/corpus-manifest-old-scans-full.json"
python fetch_corpus.py "$WORK" --manifest "$manifest"
export SD_CLI_BIN=/absolute/path/to/superdocuments
export OMP_THREAD_LIMIT=1
python run_extract.py --work "$WORK" --out "$OUT" --manifest "$manifest" \
  --tools sd-cli-native,sd-cli-ocr \
  --sd-cli-sha256 "$EXACT_BINARY_SHA256" --sd-source-revision "$EXACT_SOURCE_COMMIT"
python score.py --work "$WORK" --out "$OUT" --tools sd-cli-native,sd-cli-ocr \
  --groups old_scans --math off
```

The old-scan group rate is the 526 official annotated facts. The existing scorer also generates 98 baseline tests and scores its selected groups as documented; the combined rate is not the fact-only rate, nor the full seven-category leaderboard. Preserve the per-type present/absence/order breakdown and page statuses; a successfully empty/unrelated output may pass an absence fact. Do not interpret that as correct recognition. This is not CER/WER. The new CLI OCR arm is the existing legacy Tesseract option, not the separate experimental native neural recognizer or a claim of complete compositor support.

Full-group admission refuses missing/incorrect PDF or annotation digests, any sample filter or nonfresh output receipt. Each CLI-mode run records the supplied binary digest and source revision; the latter needs separate build provenance, not merely a caller assertion. Binary hash is verified before and after. Neither prior sample scores nor a source-only fixture smoke establishes full-split quality.

The dataset card identifies ODC-BY database terms; individual source document rights remain applicable. Retain downloaded PDFs, annotations and transcripts only in private authorized research storage; do not publish them or train/tune on this evaluation group. Delete them per the applicable research data policy after evaluation.
