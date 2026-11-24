# Rendered CLI verification

SCOPE: bench/tests/rendered_cli_review.rs, tools/webfold/rendered_cli_controls.py,
this receipt; test real CLI argument and zero-action rejection paths.
REGISTER: CLI / acquisition; excludes live target recovery and speed claims.
REFERENCE: /home/socol/Workspace/webfold/src/lib.rs and src/acquisition/cli.rs.
GATE: cargo test --locked --test rendered_cli_review, cwd repository root,
180-second ceiling. Initial red: exit 101, no rendered_cli_review test target.
GRADE: pending positive tests and a compiling mutation of the budget guard.

The negative control removes the real rendered library budget rejection while
leaving source compilable. The CLI zero-budget assertion must fail. Exact bytes
are restored in a finally block and the same focused gate must pass afterward.

Disclosure flag verification slice (owned bench/tests/rendered_cli_review.rs and this plan).
SCOPE: require --render and a literal selector value for --expand-disclosures.
REGISTER: CLI argument contract; real disclosure content/budget tests belong to the browser fixture gate.
REFERENCE: /home/socol/Workspace/webfold/src/acquisition/cli.rs.
GATE: cargo test --locked --test rendered_cli_review;180seconds; prior CLI did not expose the disclosure argument.
GRADE: tested pending new browser fields and compiling budget mutation; existing zero-budget fault retained.

Scroll argument verification slice (bench/tests/rendered_cli_review.rs and this plan).
SCOPE: require explicit rendering for --scroll-document and verify zero fuel refuses before a scroll-enabled browser launch.
REGISTER: CLI arguments; actual scrolling/content/fuel gates live in real browser fixtures.
REFERENCE: /home/socol/Workspace/webfold/src/acquisition/cli.rs and src/lib.rs.
GATE: cargo test --locked --test rendered_cli_review;180seconds; previous CLI had no scroll option.
GRADE: tested pending released scrolling path and budget source mutation.
