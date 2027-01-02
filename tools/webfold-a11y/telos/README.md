# Scheduled website audits

The submit example belongs in the Telos runtime checkout as
`telos-runtime/examples/webfold_audit.rs`. Build with the Telos lockfile.
Run `bash check.sh /path/to/telos` for a non-mutating offline compile check.

The example accepts the companion work directory, existing event log path inside it,
session ID, model reference, bare hostname and interval in seconds, in that order.
By default it only previews the job. With `--submit` it opens the guarded daemon
and calls its native submit_job method. Use a stopped companion with exclusive
access to its own approved workspace and journal. The identity check prevents
re-submitting an existing active job. The companion must already have the
workspace-bound Webfold MCP connection and current audit authorisation.
No bearer or API key goes into the job. No customer registration is performed.

A single heartbeat requests website_audit with rendered=true and the complete
default check set. The agent must report refusal when the runner is unavailable.
Journal submission alone does not prove any model turn, HTTP call, storage
publication or delivery. Check the lookup ID, report digest and device evidence
on each execution before treating an observation as measured.
