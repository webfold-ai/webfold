# Build-patch gate evidence

Evidence for the `[patch]` in `Cargo.toml` that points `superdocuments@786e8bd`'s
developer-path `apeiron` dependency at the commit the lockfile pins (`a2b5093`).

Commands run from the repository root with `CARGO_TARGET_DIR=/home/user/webfold/target`:

| Step | State of `Cargo.toml` | Command | Exit | Observed |
|---|---|---|---|---|
| 1. Gate | patch present | `cargo check --lib` | 0 | `Finished dev profile`, 83 s wall |
| 2. Mutation | patch removed | `cargo check --lib` | 101 | `error: no matching package named apeiron found` |
| 3. Restore | patch restored | `cargo check --lib` | 0 | `Finished dev profile` |

The mutation is RED (exit 101) and the restored state is GREEN (exit 0), so the
gate fails when the patch is absent and passes when it is present.

Also observed: `cargo build --release` completed with exit 0 on the same tree.
