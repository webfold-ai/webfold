//! A real, standalone `true`. The Landlock probes copy `/usr/bin/true` into the workload's home and
//! run it there to prove writable areas cannot be executed; a busybox symlink or a shell script
//! would fail for unrelated reasons once copied, which would look like a pass.
fn main() {}
