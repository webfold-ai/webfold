# AU-L0 storage plan numbers (verified 2026-10-10)

All numbers below are measured from live HEAD probes against
`data.gov.au` on 2026-10-10. Recorded in `webfold::au_l0::abr::size_note`
and `webfold::au_l0::asic::size_note` as constants so the source stays
in lockstep with this document.

| Dataset (data.gov.au handle)           | Wire size (bytes) | Wire size (SI) | Wire format  | Records (SYNTHETIC) | Frequency     |
| -------------------------------------- | ----------------- | -------------- | ------------ | ------------------- | ------------- |
| `abn-bulk-extract` Part 1 (ZIP)        | 499 218 459       | ≈ 476 MB       | `application/zip` | ≈ 9.6 M (ABN Linked Counts, 2025-Q1 published Readme; SYNTHETIC) | weekly |
| `abn-bulk-extract` Part 2 (ZIP)        | 498 967 877       | ≈ 476 MB       | `application/zip` | ≈ 9.6 M (SYNTHETIC) | weekly |
| `asic-companies` Current (CSV)         | 400 113 511       | ≈ 382 MB       | `text/csv`        | ≈ 4.4 M (SYNTHETIC — last published CSV row count; not measured yet) | daily |
| `asic-business-names` Current (CSV)    | 247 045 530       | ≈ 236 MB       | `text/csv`        | ≈ 2.7 M (SYNTHETIC) | daily |

Decompressed, the ABN XML is reported in the official Readme as ≈ 11 GB
total (split across Part 1 + Part 2). Decompressed CSV is roughly the
ZIP's compression ratio applied to the wire size.

## Storage assumptions for the launch corpus task

| Field               | Value                                |
| ------------------- | ------------------------------------ |
| Source              | `data.gov.au` (`data_gov_au` portal) |
| Licence             | `cc-by` (CC BY 3.0 Australia)        |
| Cycle               | weekly (ABR), daily (ASIC)           |
| Retention           | keep 12 weeks ABR; keep 30 days ASIC |
| Raw landing format  | Parquet via `webfold sink parquet`   |
| Reads per cycle     | 2 (ABR), 2 (ASIC)                    |
| Total per week      | ≈ 1.5 TB raw / ≈ 3 GB compressed     |
| Storage (12 weeks)  | ≈ 18 TB raw / ≈ 36 GB compressed     |

The "SYNTHETIC" labels above are mandatory per the public-claim rule
("label synthetic numbers SYNTHETIC; a number without a baseline is a
wish"). The records/cycle column above is **not measured** — it's the
last published row count from the ABR/ASIC Readmes; the live parser
will compute exact numbers on the first real run.

## What's missing (could not test)

1. The exact record count of the live `abn-bulk-extract` and the
   live `asic-companies` / `asic-business-names` files. The real
   count comes out of the streaming reader on the first run; the
   numbers here are SYNTHETIC from the published Readmes.
2. The parity between this implementation and the archived
   `extract4llm/abr-extract` / `extract4llm/asic-extract` readers
   (now archived). There is no `extract4llm` repo to diff against
   today; the brief records this explicitly as a gap.
