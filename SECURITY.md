# Security Policy

## Supported Versions

`webfold` currently supports the `main` branch. Until tagged releases exist, security fixes land on
`main` only.

| version | supported |
|---|---|
| `main` | yes |
| tags/releases | not yet published |

## Reporting A Vulnerability

Report suspected vulnerabilities privately through the project maintainer channel or the private
Git hosting issue tracker. Do not publish exploit details before maintainers have had a chance to
triage and patch.

Include:

- Affected commit or version.
- Command line used.
- Input type: HTML, URL, WARC, Markdown, text, or PDF.
- Minimal reproducer, if it can be shared safely.
- Expected result and observed result.
- Whether external helpers were involved: `curl`, `gunzip`, or `pdffold`.

## What Counts As A Security Issue

- Arbitrary code execution or command injection.
- Unexpected file read/write outside the requested input/output paths.
- Network access that is not implied by the requested URL/crawl command.
- Panic or denial of service on realistic hostile input.
- Unsafe handling of helper process paths or inherited environment.
- Markdown/JSONL output that claims stronger safety than it actually provides.

Extraction mistakes are usually correctness bugs, not security issues, unless they cross a trust
boundary or create unsafe output handling downstream.

## Current Security Posture

- The core extractor is Rust and uses no `unsafe`.
- HTML extraction does not execute JavaScript.
- URL fetching is delegated to `curl` only when URL input is requested.
- `.warc.gz` decompression is delegated to `gunzip`.
- PDF extraction is delegated to `pdffold`; sandbox it for untrusted PDFs.
- Markdown output is not an HTML sanitizer.

## Disclosure Process

1. Maintainers acknowledge the report.
2. Maintainers reproduce and classify severity.
3. A fix is prepared on a private or minimally described branch when needed.
4. The fix lands on `main`.
5. The report is disclosed with credit if the reporter wants credit.

## Hardening Checklist For Operators

- Run untrusted URL crawls without access to internal networks.
- Pin helper binary paths in automated jobs.
- Apply resource limits around large corpora.
- Treat output Markdown as untrusted until sanitized by the downstream renderer.
