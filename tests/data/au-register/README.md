# Fixtures

* `census-regulations-1909-05-26.doc`: the Federal Register of Legislation's Word (97-2003 binary) file of the
  *Census and Statistics Regulations (Provisional)*, title C1909L00060, compilation start 1909-05-26, unchanged
  (SHA-256 8a78eb4b922daada0eed0ceed2dd44353ed43c13924ec96966534dbc8eced203, 15107 bytes). Downloaded 2026-11-13 from
  `https://api.prod.legislation.gov.au/v1/documents(titleid='C1909L00060',start=1909-05-26T00:00:00,retrospectivestart=1909-05-26T00:00:00,rectificationversionnumber=0,type='Primary',uniqueTypeNumber=0,volumeNumber=0,format='Word')`.
  Licence: CC BY 4.0 (Federal Register of Legislation terms of use, except the Commonwealth Coat of Arms and
  third-party material). Attribution: Based on content from the Federal Register of Legislation at 12 November 2026.
  For the latest information on Australian Government law please go to https://www.legislation.gov.au.

The `.docx`, `.epub` and `.xlsx` files in `tests/data/` are synthetic (written by the test author, not from any
source) and reproduce the markup shapes the demo met.

`../word97-synthetic.doc` is synthetic (written by `make_word97.py`-style code, not from any source): a Word 97 OLE
file with an 8-bit and a UTF-16 piece, a field-free paragraph list and a table. The Register's own OLE `.doc` files
(7 of 21) carry the Coat of Arms, which the CC BY licence excludes, so none is kept.
Note: `census-regulations-1909-05-26.doc` is an OOXML package under a `.doc` name, as 14 of the demo's 21 are.
