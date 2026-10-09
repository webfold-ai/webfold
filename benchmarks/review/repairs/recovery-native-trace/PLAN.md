# Native acquisition trace evidence

## Slice D: validate the serialized trace without inventing observations

The `webfold.native-acquisition-trace.v1` envelope records the caller's
requested URL (including its selector fragment), the fragmentless initial
request URL, the observed page/OpenAPI responses, the selected operation,
budget counters, strategy, and Markdown. Response bodies are represented by
lowercase hexadecimal bytes and separately pinned in the result row. The
checker requires those bytes, ordered headers, request/effective URLs, status,
media type, runtime receipt, and Markdown artifact to agree exactly.

The `headless` field is an optional observation and serializes as `null` when
unobserved. That null alone does not establish that no browser fallback
occurred. Case 977 closes only when the explicit strategy is
`openapi_then_dom_navigation`, the selected operation and tag match the
requested fragment and captured OpenAPI schema, the exact budget and
remaining-action counters match the versioned contract, and the actual page
effective URL is present and satisfies that contract. A headless strategy or
absent final route remains unavailable. The legacy `http_native` contract continues to require
its old receipt and remains unresolved without observed final-route evidence;
independent page/spec snapshots are not reclassified as transport
observations.

Focused gate:

```sh
python3 -m unittest -v tests.test_recovery_cases
python3 tools/corpus_review/check_recovery_cases.py \
  --contracts benchmarks/review/repairs/recovery-wave1/cumulative-render-final/contracts.json \
  --results benchmarks/review/repairs/recovery-wave1/cumulative-render-final/results.json
python3 tools/corpus_review/check_recovery_cases.py \
  --contracts benchmarks/review/repairs/recovery-wave1/cumulative-render-final/contracts.json \
  --results benchmarks/review/repairs/recovery-wave1/cumulative-render-final/results.json \
  --controls
```

Trace fixtures accept the nullable serialized field and reject mutations to
the effective route, selector fragment, response bytes, selected operation,
strategy, or remaining-action count. The versioned trace contract/results
live separately from the immutable historical wave-one files. This gate does
not establish transport behavior beyond the captured execution or prove the
truth of remote content.

SCOPE: proof/controls.py, tools/webfold/controls.sh and this plan; isolate fresh proof-control logs from immutable coordinator receipts.
REGISTER: verification artifact identity; no theorem, extracted definition, premise or fault assertion changes.
REFERENCE: /home/socol/Workspace/webfold/proof/controls.py; first aggregate controls exited1 after138repair+12acquisition faults because five historical log hashes changed.
GATE: whole check and controls, each2100seconds; old logs restored from initial byte-pinned bundle; all faults remain mandatory and new cut owns fresh proof logs.
GRADE: tested pending final rerun; first850.1844second failed run preserved, original runtime98sources restored exactly.

SCOPE: tools/webfold/native_response_controls.py and this plan; normalize an explicit receipt path before constructing log descriptors.
REGISTER: verification; first header baseline test passed but the relative path logger raisedValueError after11browser controls passed.
REFERENCE: /home/socol/Workspace/webfold/tools/webfold/native_response_controls.py.
GATE: real header/rendered/native-trace tail gates before the final whole-control invocation; compiling101 on each existing fault, exact restore0. Each whole gate remains2100seconds.
GRADE: tested pending;983.3618second failed whole run preserved. No production source changes or weakened assertions.

SCOPE: tools/webfold/controls.sh, tools/webfold/native_trace_controls.py and this plan; allocate one fresh output directory per verification invocation.
REGISTER: verification artifact ownership; immutable acceptance inputs cannot be overwritten by new runs.
REFERENCE: /home/socol/Workspace/webfold/tools/corpus_review/adapter_policy_controls.py refused an existing receipt after138repair+12acquisition controls; prior845.7728second run preserved.
GATE: all runners retain their current assertions and source restoration; whole checks2100seconds each. WEBFOLD_CONTROL_OUT selects an explicit new acceptance directory; the ordinary harness allocates a unique directory under ignored .bench-out.
GRADE: tested pending final fresh-directory whole run. No Rust, corpus, contract, theorem or premise changes.
