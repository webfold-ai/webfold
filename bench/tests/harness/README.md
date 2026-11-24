# bench/tests/harness

Rust ports of the Python and shell test lanes. One crate per lane, one shared `target/` (workspace root).

    cargo run --release -p <crate> -- <args>

A port replaces its Python original only after it reproduced that original's recorded result (stated in the crate's README).
