### olmOCR-bench seeded sample, native text layer only (no OCR), pass rate % (passed/total)

| extractor | overall [95% CI] | multi_column | headers_footers | table_tests | long_tiny_text | old_scans | arxiv_math | old_scans_math | baseline |
|---|---|---|---|---|---|---|---|---|---|
| liteparse-md | 45.9 [43.0, 48.8] | 76.4 (68/89) | 50.9 (29/57) | 54.1 (80/148) | 16.1 (28/174) | 14.5 (18/124) | 55.1 (27/49) | 0.0 (0/138) | 100.0 (144/144) |
| pymupdf4llm | 38.9 [36.6, 41.2] | 67.4 (60/89) | 24.6 (14/57) | 66.9 (99/148) | 29.9 (52/174) | 22.6 (28/124) | 0.0 (0/49) | 0.0 (0/138) | 100.0 (144/144) |
| pdftotext | 38.1 [35.9, 40.4] | 66.3 (59/89) | 17.5 (10/57) | 0.0 (0/148) | 94.3 (164/174) | 60.5 (75/124) | 0.0 (0/49) | 0.0 (0/138) | 66.0 (95/144) |
| pdfminer | 37.1 [34.7, 39.7] | 52.8 (47/89) | 26.3 (15/57) | 0.0 (0/148) | 92.0 (160/174) | 60.5 (75/124) | 0.0 (0/49) | 0.0 (0/138) | 65.3 (94/144) |
| webfold-native (after) | 31.8 [29.4, 34.2] | 66.3 (59/89) | 38.6 (22/57) | 12.8 (19/148) | 21.8 (38/174) | 14.5 (18/124) | 0.0 (0/49) | 0.0 (0/138) | 100.0 (144/144) |
| pdftotext-layout | 29.2 [27.0, 31.6] | 16.9 (15/89) | 17.5 (10/57) | 0.0 (0/148) | 73.0 (127/174) | 60.5 (75/124) | 0.0 (0/49) | 0.0 (0/138) | 66.0 (95/144) |
| liteparse-text | 28.3 [25.7, 30.8] | 14.6 (13/89) | 33.3 (19/57) | 0.0 (0/148) | 9.2 (16/174) | 14.5 (18/124) | 55.1 (27/49) | 0.0 (0/138) | 100.0 (144/144) |
| webfold-native (before) | 28.0 [25.6, 30.4] | 48.3 (43/89) | 38.6 (22/57) | 2.0 (3/148) | 21.8 (38/174) | 14.5 (18/124) | 0.0 (0/49) | 0.0 (0/138) | 98.6 (142/144) |
| pypdfium2 | 26.8 [24.4, 29.5] | 66.3 (59/89) | 35.1 (20/57) | 0.0 (0/148) | 32.8 (57/174) | 14.5 (18/124) | 0.0 (0/49) | 0.0 (0/138) | 66.0 (95/144) |
| pymupdf | 25.0 [22.7, 27.5] | 50.6 (45/89) | 35.1 (20/57) | 0.0 (0/148) | 33.9 (59/174) | 14.5 (18/124) | 0.0 (0/49) | 0.0 (0/138) | 66.0 (95/144) |
| pypdf | 24.4 [22.1, 26.8] | 43.8 (39/89) | 40.4 (23/57) | 0.0 (0/148) | 30.5 (53/174) | 14.5 (18/124) | 0.0 (0/49) | 0.0 (0/138) | 66.0 (95/144) |
| markitdown | 23.9 [21.2, 26.4] | 44.9 (40/89) | 33.3 (19/57) | 16.2 (24/148) | 17.2 (30/174) | 14.5 (18/124) | 0.0 (0/49) | 0.0 (0/138) | 65.3 (94/144) |
| pdfplumber | 17.5 [15.2, 19.8] | 15.7 (14/89) | 36.8 (21/57) | 0.0 (0/148) | 7.5 (13/174) | 14.5 (18/124) | 0.0 (0/49) | 0.0 (0/138) | 65.3 (94/144) |

### olmOCR-bench sample, OCR modes (scanned categories only; overall is over these groups)

| extractor | overall | long_tiny_text | old_scans | old_scans_math | baseline |
|---|---|---|---|---|---|
| webfold-ocr | 47.2 | 58.6 (102/174) | 40.3 (50/124) | 0.0 (0/138) | 90.0 (54/60) |
| tesseract-only | 47.1 | 74.1 (129/174) | 25.8 (32/124) | 0.0 (0/138) | 88.3 (53/60) |
| liteparse-ocr | 35.5 | 23.6 (41/174) | 18.5 (23/124) | 0.0 (0/138) | 100.0 (60/60) |

### opendataloader-bench (200 PDFs, that repo's evaluator, rev 7af1d8f) and stray line breaks

Line breaks: per page, against the ground-truth paragraphs (spurious = newline inside a paragraph; merged = two paragraphs run together). coverage = share of reference words found.

| extractor | overall | NID | TEDS | MHS | spurious/page | merged/page | coverage |
|---|---|---|---|---|---|---|---|
| liteparse-ocr | 0.895 | 0.925 | 0.829 | 0.825 | 2.55 | 1.44 | 0.91 |
| liteparse-md | 0.883 | 0.911 | 0.818 | 0.824 | 2.06 | 1.45 | 0.88 |
| pymupdf4llm | 0.869 | 0.909 | 0.773 | 0.783 | 0.78 | 0.10 | 0.90 |
| webfold-native (after superdocuments#50) | 0.772 | 0.880 | 0.438 | 0.586 | 2.52 | 0.17 | 0.83 |
| webfold-native (after) | 0.760 | 0.874 | 0.376 | 0.574 | 2.35 | 0.17 | 0.83 |
| webfold-native (before) | 0.727 | 0.860 | 0.244 | 0.520 | 28.68 | 0.04 | 0.83 |
| pdftotext | 0.597 | 0.897 | 0.000 | 0.000 | 21.38 | 0.00 | 0.91 |
| markitdown | 0.589 | 0.844 | 0.273 | 0.000 | 15.54 | 0.07 | 0.82 |
| pymupdf | 0.586 | 0.882 | 0.000 | 0.000 | 23.64 | 0.05 | 0.89 |
| pdfminer | 0.583 | 0.879 | 0.000 | 0.000 | 21.27 | 0.05 | 0.90 |
| pypdfium2 | 0.580 | 0.874 | 0.000 | 0.000 | 19.52 | 0.17 | 0.89 |
| pypdf | 0.576 | 0.870 | 0.000 | 0.000 | 20.37 | 0.10 | 0.85 |
| pdftotext-layout | 0.571 | 0.859 | 0.000 | 0.000 | 15.34 | 0.20 | 0.87 |
| liteparse-text | 0.568 | 0.854 | 0.000 | 0.000 | 14.54 | 0.23 | 0.87 |
| pdfplumber | 0.562 | 0.846 | 0.000 | 0.000 | 13.88 | 0.18 | 0.80 |
| pdfplumber-stitch | 0.562 | 0.846 | 0.000 | 0.000 | 13.88 | 0.18 | 0.80 |

### Federal Register of Legislation PDFs (CC BY 4.0), stray line breaks against the Word version of the same compilation

n = docs with a .docx reference (12 of 60 are legacy .doc and are skipped); `born-digital` = at least 500 characters per page by pdftotext.

| extractor | spurious/page (all) | merged/page (all) | coverage (all) | spurious/page (born-digital) | merged/page (born-digital) | coverage (born-digital) |
|---|---|---|---|---|---|---|
| pymupdf4llm | 0.01 | 1.14 | 0.73 | 0.01 | 1.23 | 0.77 |
| webfold-native (after superdocuments#50) | 0.74 | 1.02 | 0.83 | 0.78 | 1.07 | 0.87 |
| webfold-native (after) | 0.78 | 2.36 | 0.87 | 0.82 | 2.53 | 0.92 |
| webfold-native (before) | 0.84 | 0.14 | 0.22 | 0.92 | 0.16 | 0.25 |
| liteparse-md | 1.18 | 4.45 | 0.82 | 1.27 | 4.84 | 0.88 |
| markitdown | 6.72 | 1.13 | 0.84 | 7.25 | 1.24 | 0.89 |
| pdftotext-layout | 6.74 | 2.87 | 0.88 | 7.31 | 3.11 | 0.94 |
| liteparse-text | 6.82 | 3.27 | 0.89 | 7.38 | 3.55 | 0.95 |
| pdfplumber-stitch | 6.94 | 2.95 | 0.90 | 7.52 | 3.19 | 0.96 |
| pdfplumber | 6.94 | 2.95 | 0.90 | 7.52 | 3.19 | 0.96 |
| pdfminer | 7.90 | 0.38 | 0.86 | 8.54 | 0.42 | 0.91 |
| pypdfium2 | 8.16 | 3.23 | 0.90 | 8.84 | 3.50 | 0.96 |
| pypdf | 8.35 | 3.27 | 0.91 | 9.04 | 3.55 | 0.97 |
| pdftotext | 8.43 | 0.10 | 0.88 | 9.14 | 0.11 | 0.93 |
| pymupdf | 10.27 | 0.40 | 0.90 | 11.12 | 0.44 | 0.96 |
| webfold-native (before #36: superdocuments 7013627) | 18.36 | 0.49 | 0.89 | 19.83 | 0.54 | 0.94 |

The `(before)` row is superdocuments 2aaec131, the pin of the webfold binary at the time; on this set it read only a quarter of the words (coverage 0.25), so its merged-line count is not comparable with a parser that reads the text. The like-for-like row is superdocuments 7013627, the commit before #36: 0.54 merged lines and 19.83 spurious breaks per page at coverage 0.94 (born-digital). #36 removed the spurious breaks and added merged lines (the cells of Word tables share a line, and paragraphs are joined); superdocuments#50 reads those tables as tables, so their words are in `<table>` blocks that the measure leaves out of the output (coverage 0.87) and their paragraph breaks no longer count.


### 8 fixtures, protocol CER (alphanumeric-lowercase, Levenshtein), median ms of 6 calls after 1 warm-up

| extractor | borderless-table | mixed-native-and-scanned | reportlab-ascii85 | reportlab-invoice | rotated-15deg | scanned-fuzzy | scanned-text | two-column |
|---|---|---|---|---|---|---|---|---|
| webfold-native (before: pin 2aaec13) | 0.000 (8 ms) | 0.202 (6 ms) | 0.282 (6 ms) | 0.000 (8 ms) | 0.000 (10 ms) | 0.581 (12 ms) | 0.955 (10 ms) | 0.141 (12 ms) |
| webfold-ocr (before: pin 2aaec13) | 0.000 (8 ms) | 0.202 (7 ms) | 0.282 (7 ms) | 0.000 (7 ms) | 0.000 (14 ms) | 0.581 (9 ms) | 0.000 (1145 ms) | 0.141 (13 ms) |
| liteparse-md | 0.000 (149 ms) | 0.192 (127 ms) | 0.000 (155 ms) | 0.000 (136 ms) | - (131 ms) | 0.581 (148 ms) | 0.864 (151 ms) | 0.141 (133 ms) |
| liteparse-ocr | 0.000 (690 ms) | 0.176 (1176 ms) | 0.000 (646 ms) | 0.000 (660 ms) | - (502 ms) | 0.209 (676 ms) | 0.409 (509 ms) | 0.141 (1172 ms) |
| liteparse-text | 0.028 (132 ms) | 0.218 (116 ms) | 0.034 (137 ms) | 0.045 (168 ms) | 0.248 (138 ms) | 0.698 (117 ms) | 0.909 (127 ms) | 0.316 (166 ms) |
| markitdown | 0.000 (1386 ms) | 0.212 (1511 ms) | 0.000 (1418 ms) | 0.000 (1506 ms) | 0.264 (1372 ms) | 0.628 (1448 ms) | - (1498 ms) | 0.141 (1487 ms) |
| pdfminer | 0.216 (253 ms) | 0.212 (243 ms) | 0.000 (243 ms) | 0.000 (255 ms) | 0.264 (239 ms) | 0.628 (246 ms) | - (271 ms) | 0.141 (249 ms) |
| pdfplumber | 0.000 (276 ms) | 0.212 (255 ms) | 0.000 (313 ms) | 0.000 (323 ms) | 0.620 (286 ms) | 0.628 (297 ms) | - (307 ms) | 0.308 (322 ms) |
| pdftotext | 0.000 (26 ms) | 0.212 (23 ms) | 0.000 (19 ms) | 0.000 (20 ms) | 0.686 (19 ms) | 0.628 (23 ms) | - (20 ms) | 0.141 (23 ms) |
| pdftotext-layout | 0.000 (26 ms) | 0.212 (24 ms) | 0.000 (20 ms) | 0.000 (16 ms) | 0.678 (23 ms) | 0.628 (15 ms) | - (17 ms) | 0.308 (25 ms) |
| pymupdf | 0.000 (377 ms) | 0.212 (370 ms) | 0.000 (365 ms) | 0.000 (326 ms) | 0.380 (299 ms) | 0.628 (347 ms) | - (344 ms) | 0.141 (326 ms) |
| pymupdf4llm | 0.614 (4639 ms) | 0.860 (5992 ms) | 0.725 (4919 ms) | 0.964 (4044 ms) | 0.802 (4347 ms) | 3.860 (4687 ms) | 5.682 (4788 ms) | 0.296 (3974 ms) |
| pypdf | 0.000 (294 ms) | 0.212 (287 ms) | 0.000 (302 ms) | 0.000 (274 ms) | 0.000 (299 ms) | 0.628 (300 ms) | - (319 ms) | 0.141 (272 ms) |
| pypdfium2 | 0.000 (156 ms) | 0.212 (137 ms) | 0.000 (141 ms) | 0.000 (141 ms) | 0.000 (125 ms) | 0.628 (172 ms) | - (161 ms) | 0.141 (141 ms) |
| tesseract-only | 0.000 (1867 ms) | 0.212 (1855 ms) | 0.000 (1937 ms) | 0.000 (1774 ms) | - (1882 ms) | 0.023 (1915 ms) | 0.000 (1759 ms) | 0.141 (3091 ms) |
| webfold-native (after) [superdocuments native parser] | 0.330 (5 ms) | 0.202 (6 ms) | 0.282 (9 ms) | 0.000 (12 ms) | 0.000 (8 ms) | 0.581 (11 ms) | 0.955 (9 ms) | 0.141 (7 ms) |
| webfold-ocr (after) [superdocuments fallback with an interim page rule (a page with an image and < 100 letters/digits is OCRed), not in PR #36; superdocuments#37 is the principled version] | 0.330 (12 ms) | 0.119 (1005 ms) | 0.282 (9 ms) | 0.000 (9 ms) | 0.000 (12 ms) | 0.023 (776 ms) | 0.000 (640 ms) | 0.141 (8 ms) |

### 8 fixtures, CER with HTML tags removed first, median ms of 6 calls after 1 warm-up

| extractor | borderless-table | mixed-native-and-scanned | reportlab-ascii85 | reportlab-invoice | rotated-15deg | scanned-fuzzy | scanned-text | two-column |
|---|---|---|---|---|---|---|---|---|
| webfold-native (before: pin 2aaec13) | 0.000 (8 ms) | 0.202 (6 ms) | 0.000 (6 ms) | 0.000 (8 ms) | 0.000 (10 ms) | 0.581 (12 ms) | 0.955 (10 ms) | 0.141 (12 ms) |
| webfold-ocr (before: pin 2aaec13) | 0.000 (8 ms) | 0.202 (7 ms) | 0.000 (7 ms) | 0.000 (7 ms) | 0.000 (14 ms) | 0.581 (9 ms) | 0.000 (1145 ms) | 0.141 (13 ms) |
| liteparse-md | 0.000 (149 ms) | 0.192 (127 ms) | 0.000 (155 ms) | 0.000 (136 ms) | - (131 ms) | 0.581 (148 ms) | 0.864 (151 ms) | 0.141 (133 ms) |
| liteparse-ocr | 0.000 (690 ms) | 0.176 (1176 ms) | 0.000 (646 ms) | 0.000 (660 ms) | - (502 ms) | 0.209 (676 ms) | 0.409 (509 ms) | 0.141 (1172 ms) |
| liteparse-text | 0.028 (132 ms) | 0.218 (116 ms) | 0.034 (137 ms) | 0.045 (168 ms) | 0.248 (138 ms) | 0.698 (117 ms) | 0.909 (127 ms) | 0.316 (166 ms) |
| markitdown | 0.000 (1386 ms) | 0.212 (1511 ms) | 0.000 (1418 ms) | 0.000 (1506 ms) | 0.264 (1372 ms) | 0.628 (1448 ms) | - (1498 ms) | 0.141 (1487 ms) |
| pdfminer | 0.216 (253 ms) | 0.212 (243 ms) | 0.000 (243 ms) | 0.000 (255 ms) | 0.264 (239 ms) | 0.628 (246 ms) | - (271 ms) | 0.141 (249 ms) |
| pdfplumber | 0.000 (276 ms) | 0.212 (255 ms) | 0.000 (313 ms) | 0.000 (323 ms) | 0.620 (286 ms) | 0.628 (297 ms) | - (307 ms) | 0.308 (322 ms) |
| pdftotext | 0.000 (26 ms) | 0.212 (23 ms) | 0.000 (19 ms) | 0.000 (20 ms) | 0.686 (19 ms) | 0.628 (23 ms) | - (20 ms) | 0.141 (23 ms) |
| pdftotext-layout | 0.000 (26 ms) | 0.212 (24 ms) | 0.000 (20 ms) | 0.000 (16 ms) | 0.678 (23 ms) | 0.628 (15 ms) | - (17 ms) | 0.308 (25 ms) |
| pymupdf | 0.000 (377 ms) | 0.212 (370 ms) | 0.000 (365 ms) | 0.000 (326 ms) | 0.380 (299 ms) | 0.628 (347 ms) | - (344 ms) | 0.141 (326 ms) |
| pymupdf4llm | 0.614 (4639 ms) | 0.860 (5992 ms) | 0.725 (4919 ms) | 0.964 (4044 ms) | 0.802 (4347 ms) | 3.023 (4687 ms) | 5.682 (4788 ms) | 0.296 (3974 ms) |
| pypdf | 0.000 (294 ms) | 0.212 (287 ms) | 0.000 (302 ms) | 0.000 (274 ms) | 0.000 (299 ms) | 0.628 (300 ms) | - (319 ms) | 0.141 (272 ms) |
| pypdfium2 | 0.000 (156 ms) | 0.212 (137 ms) | 0.000 (141 ms) | 0.000 (141 ms) | 0.000 (125 ms) | 0.628 (172 ms) | - (161 ms) | 0.141 (141 ms) |
| tesseract-only | 0.000 (1867 ms) | 0.212 (1855 ms) | 0.000 (1937 ms) | 0.000 (1774 ms) | - (1882 ms) | 0.023 (1915 ms) | 0.000 (1759 ms) | 0.141 (3091 ms) |
| webfold-native (after) [superdocuments native parser] | 0.000 (5 ms) | 0.202 (6 ms) | 0.000 (9 ms) | 0.000 (12 ms) | 0.000 (8 ms) | 0.581 (11 ms) | 0.955 (9 ms) | 0.141 (7 ms) |
| webfold-ocr (after) [superdocuments fallback with an interim page rule (a page with an image and < 100 letters/digits is OCRed), not in PR #36; superdocuments#37 is the principled version] | 0.000 (12 ms) | 0.119 (1005 ms) | 0.000 (9 ms) | 0.000 (9 ms) | 0.000 (12 ms) | 0.023 (776 ms) | 0.000 (640 ms) | 0.141 (8 ms) |

### py-pdf/benchmarks read corpus (14 PDFs), best of 3, calibrated to the py-pdf reference machine

| tool | kind | mean calibrated s | mean raw s | mean Levenshtein ratio vs py-pdf ground truth | failures |
|---|---|---|---|---|---|
| pymupdf | lib | 0.11 | 0.16 | 0.949 | 0 |
| pypdfium2 | lib | 0.12 | 0.17 | 0.952 | 0 |
| webfold-native (after) [superdocuments example] | cli | 0.21 | 0.16 | 0.917 | 0 |
| pdftotext | cli | 0.29 | 0.42 | 0.902 | 0 |
| webfold-native (before) | cli | 0.42 | 0.63 | 0.864 | 0 |
| liteparse-text | cli | 0.45 | 0.75 | 0.674 | 0 |
| liteparse-md | cli | 0.54 | 0.85 | 0.879 | 0 |
| pypdf | lib | 2.08 | 2.74 | 0.949 | 0 |
| pdfminer | lib | 3.87 | 5.24 | 0.886 | 0 |
| pdfplumber | lib | 7.12 | 9.83 | 0.740 | 0 |

### Noisy OCR Dataset (Zenodo 5068735, CC BY 4.0): 12 pages x 3 conditions, mean CER

| extractor | clean binarised | blurred | weak ink | failures |
|---|---|---|---|---|
| liteparse-ocr | 0.217 | 0.476 | 0.229 | 0 |
| tesseract-only | 0.016 | 0.166 | 0.017 | 0 |
| webfold-ocr | 0.016 | 0.171 | 0.017 | 0 |
