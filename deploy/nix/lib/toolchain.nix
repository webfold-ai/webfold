# One toolchain definition, read from the repo's own rust-toolchain.toml so the Nix build and a
# developer's rustup can never disagree about the compiler version. rust-overlay verifies every
# component against hashes stored in its (locked) repository; evaluation is pure.
{ pkgs, self }:
let
  file = builtins.fromTOML (builtins.readFile (self + "/rust-toolchain.toml"));
  channel = file.toolchain.channel;
  # Reproducible build toolchain: only what the gates need. rust-src / rust-analyzer are
  # developer conveniences and stay out of the build closure.
  build = pkgs.rust-bin.stable.${channel}.minimal.override {
    extensions = [
      "clippy"
      "rustfmt"
    ];
  };
in
{
  inherit channel build;
}
