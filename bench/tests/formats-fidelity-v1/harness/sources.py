"""Public corpora: every file comes from the test suite, fixture set or example set of a converter
or library, pinned by commit. Nothing is redistributed: corpus/manifest.json records the repository,
commit, path, SHA-256, size, licence and expected-output kind for each file, and fetch_corpus.py
downloads exactly those files and verifies the hashes.

Expected-output kinds (what a file is scored against):
  native    a Pandoc `.native` golden shipped in Pandoc's own test/ directory
  doclingmd a Docling `groundtruth/*.md` golden shipped in Docling's bench/tests/data
  csvjson   csv-spectrum `json/*.json`: the parsed rows of the CSV (truth shipped with the file)
  ref       no shipped expectation; scored against a LibreOffice conversion (agreement, not truth)
"""

# name -> repo, pinned commit, licence of the test files, rules
# rule: fmt, glob (fnmatch on repo path), quota (files kept, chosen by SHA-256 of the path),
#       expect (kind, path template with {dir} {base} {stem}), exclude regex, size limits.
EXCL = r"(?i)(fuzz|crash|corrupt|encrypt|password|protect|malformed|truncat|zipbomb|imagebomb|bomb|abuse|oom|errors?\.|invalid|broken|empty)"

SOURCES = {
  "docling": dict(repo="docling-project/docling", commit="a7760abf0ca53321a3fb5ae9b1a65b584bb743b9", license="MIT", rules=[
    dict(fmt="docx", glob="bench/tests/data/docx/sources/*.docx", quota=40, expect=("doclingmd", "bench/tests/data/docx/groundtruth/{file}.md")),
    dict(fmt="pptx", glob="bench/tests/data/pptx/sources/*.pptx", quota=12, expect=("doclingmd", "bench/tests/data/pptx/groundtruth/{file}.md")),
    dict(fmt="xlsx", glob="bench/tests/data/xlsx/sources/*.xlsx", quota=12, expect=("doclingmd", "bench/tests/data/xlsx/groundtruth/{file}.md")),
    dict(fmt="odt", glob="bench/tests/data/odf/sources/*.odt", quota=6, expect=("doclingmd", "bench/tests/data/odf/groundtruth/{file}.md")),
    dict(fmt="ods", glob="bench/tests/data/odf/sources/*.ods", quota=3, expect=("doclingmd", "bench/tests/data/odf/groundtruth/{file}.md")),
    dict(fmt="odp", glob="bench/tests/data/odf/sources/*.odp", quota=3, expect=("doclingmd", "bench/tests/data/odf/groundtruth/{file}.md")),
    dict(fmt="epub", glob="bench/tests/data/epub/sources/*.epub", quota=3, expect=("doclingmd", "bench/tests/data/epub/groundtruth/{file}.md")),
    dict(fmt="rtf", glob="bench/tests/data/rtf/sources/*.rtf", quota=3, expect=("doclingmd", "bench/tests/data/rtf/groundtruth/{file}.md")),
    dict(fmt="csv", glob="bench/tests/data/csv/sources/*.csv", quota=12, expect=("doclingmd", "bench/tests/data/csv/groundtruth/{file}.md")),
  ]),
  "pandoc": dict(repo="jgm/pandoc", commit="3dde36a9ddd68b8677397d9c59c891d9b8763b89", license="GPL-2.0-or-later (test data)", rules=[
    dict(fmt="docx", glob="test/docx/*.docx", quota=90, expect=("native", "test/docx/{stem}.native")),
    dict(fmt="rtf", glob="test/rtf/*.rtf", quota=20, expect=("native", "test/rtf/{stem}.native")),
    dict(fmt="epub", glob="test/epub/*.epub", quota=8, expect=("native", "test/epub/{stem}.native")),
    dict(fmt="odt", glob="test/odt/odt/*.odt", quota=53, expect=("native", "test/odt/native/{stem}.native")),
    dict(fmt="pptx", glob="test/pptx/**/input.pptx", quota=60, expect=("native", "{dir}/output.native")),
    # xlsx reader goldens (added 2026-11-12): Pandoc 3.1.3, the version on the benchmark machine, has no xlsx reader, so Pandoc is `unsupported` on these
    dict(fmt="xlsx", glob="test/xlsx-reader/*.xlsx", quota=20, expect=("native", "test/xlsx-reader/{stem}.native")),
  ]),
  "markitdown": dict(repo="microsoft/markitdown", commit="ed178952a6672abdfd35b5f9e76a80b6cefc086e", license="MIT", rules=[
    dict(fmt="docx", glob="packages/markitdown/tests/test_files/*.docx", quota=10),
    dict(fmt="pptx", glob="packages/markitdown/tests/test_files/*.pptx", quota=10),
    dict(fmt="xlsx", glob="packages/markitdown/tests/test_files/*.xlsx", quota=6),
    dict(fmt="xls", glob="packages/markitdown/tests/test_files/*.xls", quota=2),
    dict(fmt="epub", glob="packages/markitdown/tests/test_files/*.epub", quota=2),
  ]),
  "unstructured": dict(repo="Unstructured-IO/unstructured", commit="293d235cfcd5f5e89c3cc5ff85562005e182ae33", license="Apache-2.0", rules=[
    dict(fmt="docx", glob="example-docs/**/*.docx", quota=12), dict(fmt="pptx", glob="example-docs/**/*.pptx", quota=10),
    dict(fmt="xlsx", glob="example-docs/**/*.xlsx", quota=8), dict(fmt="odt", glob="example-docs/**/*.odt", quota=3),
    dict(fmt="rtf", glob="example-docs/**/*.rtf", quota=2), dict(fmt="epub", glob="example-docs/**/*.epub", quota=3),
    dict(fmt="csv", glob="example-docs/**/*.csv", quota=10), dict(fmt="xls", glob="example-docs/**/*.xls", quota=2),
  ]),
  "anydoc": dict(repo="firecrawl/anydoc", commit="e7178e099b6bf9171e2c52b832cbdb4134b69112", license="see repository", rules=[
    dict(fmt="docx", glob="bench/tests/fixtures/docx/*.docx", quota=10), dict(fmt="pptx", glob="bench/tests/fixtures/pptx/*.pptx", quota=8),
    dict(fmt="xlsx", glob="bench/tests/fixtures/xlsx/*.xlsx", quota=4), dict(fmt="ods", glob="bench/tests/fixtures/ods/*.ods", quota=3),
    dict(fmt="odt", glob="bench/tests/fixtures/odt/*.odt", quota=7), dict(fmt="odp", glob="bench/tests/fixtures/odp/*.odp", quota=2),
    dict(fmt="rtf", glob="bench/tests/fixtures/rtf/*.rtf", quota=7), dict(fmt="epub", glob="bench/tests/fixtures/epub/*.epub", quota=4),
    dict(fmt="csv", glob="bench/tests/fixtures/csv/*.csv", quota=4), dict(fmt="xls", glob="bench/tests/fixtures/xls/*.xls", quota=1),
  ]),
  "python-docx": dict(repo="python-openxml/python-docx", commit="e45454602b53e8e572b179ccf1c91093ec9f4ed7", license="MIT", rules=[
    dict(fmt="docx", glob="bench/tests/test_files/*.docx", quota=20)]),
  "python-pptx": dict(repo="scanny/python-pptx", commit="278b47b1dedd5b46ee84c286e77cdfb0bf4594be", license="MIT", rules=[
    dict(fmt="pptx", glob="features/steps/test_files/*.pptx", quota=25)]),
  "calamine": dict(repo="tafia/calamine", commit="57011cf6b1430785d0c47e5ad6eb76081d7c0e22", license="MIT", rules=[
    dict(fmt="xlsx", glob="bench/tests/*.xlsx", quota=25), dict(fmt="xls", glob="bench/tests/*.xls", quota=14), dict(fmt="ods", glob="bench/tests/*.ods", quota=12)]),
  "pandas": dict(repo="pandas-dev/pandas", commit="c3a8f5065de9bcaa2dce7d23619f9b9abde2594b", license="BSD-3-Clause", rules=[
    dict(fmt="xlsx", glob="pandas/tests/io/data/excel/*.xlsx", quota=15), dict(fmt="ods", glob="pandas/tests/io/data/excel/*.ods", quota=15),
    dict(fmt="xls", glob="pandas/tests/io/data/excel/*.xls", quota=8), dict(fmt="csv", glob="pandas/tests/io/data/csv/*.csv", quota=12)]),
  "xlrd": dict(repo="python-excel/xlrd", commit="d8302dc39b16c03d643ef1eee89605c2e007ed2b", license="BSD-3-Clause", rules=[
    dict(fmt="xls", glob="bench/tests/samples/*.xls", quota=10)]),
  "odfpy": dict(repo="eea/odfpy", commit="7db707ff9568e88b10b166bf87a184d101004a86", license="Apache-2.0", rules=[
    dict(fmt="odt", glob="**/*.odt", quota=12), dict(fmt="ods", glob="**/*.ods", quota=4), dict(fmt="odp", glob="**/*.odp", quota=3)]),
  "odftoolkit": dict(repo="apache/odftoolkit", commit="99975f3be40fc1c428167a3db7a9a63038acfa9f", license="Apache-2.0", rules=[
    dict(fmt="odt", glob="**/*.odt", quota=14), dict(fmt="ods", glob="**/*.ods", quota=12), dict(fmt="odp", glob="**/*.odp", quota=14)]),
  "tika": dict(repo="apache/tika", commit="a40d54f6a6d9cf8ce485f10bb07011cd32ef5925", license="Apache-2.0", rules=[
    dict(fmt="docx", glob="**/test-documents/*.docx", quota=8), dict(fmt="pptx", glob="**/test-documents/*.pptx", quota=8),
    dict(fmt="xlsx", glob="**/test-documents/*.xlsx", quota=6), dict(fmt="odt", glob="**/test-documents/*.odt", quota=6),
    dict(fmt="ods", glob="**/test-documents/*.ods", quota=3), dict(fmt="odp", glob="**/test-documents/*.odp", quota=3),
    dict(fmt="rtf", glob="**/test-documents/*.rtf", quota=25), dict(fmt="epub", glob="**/test-documents/*.epub", quota=3),
    dict(fmt="xls", glob="**/test-documents/*.xls", quota=6)]),
  "poi": dict(repo="apache/poi", commit="a4e8640da7c3bb906efc6fa11914d1b80f3cc9dc", license="Apache-2.0", rules=[
    dict(fmt="docx", glob="test-data/document/*.docx", quota=8), dict(fmt="pptx", glob="test-data/slideshow/*.pptx", quota=8),
    dict(fmt="xlsx", glob="test-data/spreadsheet/*.xlsx", quota=16), dict(fmt="xls", glob="test-data/spreadsheet/*.xls", quota=14)]),
  "libreoffice-core": dict(repo="LibreOffice/core", commit="b9166e293d413e45ac213dcc1afb6d7cfebd8739", license="MPL-2.0", rules=[
    dict(fmt="docx", glob="sw/qa/extras/**/data/*.docx", quota=30), dict(fmt="rtf", glob="sw/qa/extras/**/data/*.rtf", quota=60),
    dict(fmt="odt", glob="sw/qa/extras/**/data/*.odt", quota=25), dict(fmt="pptx", glob="sd/qa/unit/data/pptx/*.pptx", quota=25),
    dict(fmt="odp", glob="sd/qa/unit/data/odp/*.odp", quota=20), dict(fmt="xlsx", glob="sc/qa/unit/data/xlsx/*.xlsx", quota=40),
    dict(fmt="ods", glob="sc/qa/unit/data/ods/*.ods", quota=30)]),
  # csv-spectrum (BSD-2-Clause per package.json): 12 small CSV dialect cases, each with the parsed rows as JSON (truth)
  "csv-spectrum": dict(repo="maxogden/csv-spectrum", commit="d30e80f8b99d2eecb3778f1d7b9ed1cb425502ec", license="BSD-2-Clause", rules=[
    dict(fmt="csv", glob="csvs/*.csv", quota=12, min=0, expect=("csvjson", "json/{stem}.json"))]),
  "epubcheck": dict(repo="w3c/epubcheck", commit="6000e8e2e9d2625af371bad953993772f0dd8860", license="BSD-3-Clause", rules=[
    dict(fmt="epub", glob="src/test/resources/**/*.epub", quota=20)]),
}
# Project Gutenberg (public domain): ebook numbers fetched from gutenberg.org as epub (no images).
GUTENBERG = [84, 1342, 11, 1661, 98, 345, 74, 174, 2554, 1952, 1080, 1727, 1513, 1524, 844, 5200, 43, 2814,
             1260, 768, 35, 36, 1400, 219, 120, 160, 2500, 16328, 1232, 4300, 2701, 25344, 46, 2591, 3207, 1399, 76, 244, 215, 521]

# Archives (not git): EUSES spreadsheet corpus, Zenodo record 581673 (CC-BY-4.0). Zip md5 from the Zenodo record; members
# are chosen like repository files (SHA-256 of the member name, `quota` per archive); scored by LibreOffice agreement.
ZIP_SOURCES = {
  "euses": dict(url="https://zenodo.org/records/581673/files/{zip}?download=1", license="CC-BY-4.0 (Zenodo 581673)", fmt="xls", glob="*.xls", quota=4, zips={
    "forms3.zip": "0e21805c5061315c59b8b34ac518fd07", "personal.zip": "45f719d32dc060040292745b954060ac", "jackson.zip": "b7dfa0e1fe268a09e39d6d0edaec1185",
    "cs101.zip": "2b61535762f9eb64e649f86517dfa18c", "filby.zip": "f22769202591aa52a97f00d0ddd00bdc", "grades.zip": "90a21de1c33559fa0c13f4315458ba92",
    "financial.zip": "eacdc4d2a7e8e90f736dd5efcd8accc3", "homework.zip": "d726ba7d14a6e90ff9711c81947b2e62"}),
}

# Unpacked EPUBs (a directory with META-INF/container.xml) packed into a deterministic .epub: mimetype first and stored,
# members sorted, fixed timestamps. No text oracle: scored against the package's own spine (agreement), as robustness inputs.
DIRPACK_SOURCES = {
  "w3c-epub-tests": dict(repo="w3c/epub-tests", commit="54092b4233253e9aac80e93ec4782b380b4b3403", license="W3C Software and Document License", root="tests", quota=25),
}
