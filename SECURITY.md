# Security policy

Report suspected vulnerabilities privately through the project maintainer
channel or private hosting issue tracker. Include the affected commit, command,
minimal input, observed result and any external helpers. Do not publish exploit
details before maintainers can triage them. Release/support status must be
checked against the actual deployment revision.

## Runtime boundaries

- HTML conversion does not execute JavaScript; headless/engine paths execute a
  supported script fragment and have a different attack surface.
- Direct native fetching uses the `transport` dependency. Proxy fetching can
  invoke `curl`; WARC decompression can invoke `gunzip`; PDF commands can invoke
  `pdffold`. Dependency and helper behavior is part of the trusted perimeter.
- The Lean IPv4 predicate is a reference model. It does not establish DNS,
  redirect, IPv6, proxy or socket-level SSRF prevention. Treat URL-taking
  interfaces as able to reach the networks available to the process.
- Parser output is untrusted Markdown. It is not HTML sanitization, prompt
  injection prevention, or a guarantee that hidden/script text cannot leak.
  Reproduced extraction counterexamples are in the [review](docs/ADVERSARIAL-REVIEW.md).
- The 64 KiB substrate buffer is not a process-memory cap. DOM, strings,
  parser stacks, caches and external processes require independent limits.
- CDP exposes a subset of browser operations and accepts some setup requests
  as no-ops. A successful protocol response is not evidence of isolation or
  of the requested security policy taking effect.

## Open source-review findings

The current navigation path retains page storage/runtime state across origin
changes. Origin-block rules do not guard every native navigation call.
WebAssembly execution has no instruction budget and its global handles are not
bound to a caller origin. HTTP input, renderer output and several document
expansion paths lack complete allocation bounds. The FlareSolverr-compatible
binary defaults to an unauthenticated all-interface listener. These findings
remain open; the [layer review receipts](docs/ADVERSARIAL-REVIEW.md#coverage)
identify callers and distinguish static findings from executed probes.

Malformed JavaScript delimiters now produce parse errors, and CLI curl failures
produce nonzero exits. These repairs do not close the remaining boundaries.

## Operator controls

Run untrusted acquisition with restricted network egress and filesystem access.
Apply request/job deadlines, process memory limits and output-size limits at the
deployment boundary. Keep CDP/MCP/proxy services on controlled interfaces.
Pin dependencies and helper binaries, and sanitize output for its eventual
renderer. These are deployment requirements, not properties proved by the
current extraction model.

## Triage

Security reports include unintended execution, file access, network access,
isolation failures, hostile-input denial of service and misleading success
that crosses a trust boundary. Extraction mistakes are correctness issues
unless their effect crosses such a boundary.

Maintainers reproduce and classify a report, prepare a fix, run the affected
real-path gate and negative control, then publish the fix and disclosure with
credit if requested. A green formal model or unrelated test suite cannot close
a runtime security report.

## Contact

Security: security@webfold.ai. Privacy requests: privacy@webfold.ai.
