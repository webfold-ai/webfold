# Reproducible, sandboxed Crane builds for AT-SPI2-cua, reusing the tas-nix-build library from
# Tasmanian-Cloud/hosting-runtime (nix/lib is vendored unchanged; see README.md).
#
# Use from a checkout:   nix build ./nix#cua-adapter      (flake root = repo root via `dir=nix`,
# so `self` contains crates/ and rust-toolchain.toml; only git-tracked files are visible).
#
# Rules this file keeps (same as hosting-runtime/nix/flake.nix):
#  * No `nixConfig`: a flake must never be able to add substituters or trusted keys.
#  * Every input is locked by narHash in flake.lock; review flake.lock changes like Cargo.lock.
#  * This workspace has no git dependencies, so `gitInputs` is empty. A git source appearing in
#    Cargo.lock is an evaluation error in lib/pipeline.nix (fail closed), not a silent fetch.
{
  description = "AT-SPI2-cua: reproducible, sandboxed Crane builds (tas-nix-build pattern)";

  inputs = {
    nixpkgs.url = "https://channels.nixos.org/nixos-26.05/nixexprs.tar.xz";

    crane.url = "git+https://github.com/ipetkov/crane?ref=refs/tags/v0.24.0";

    rust-overlay = {
      url = "git+https://github.com/oxalica/rust-overlay?shallow=1";
      inputs.nixpkgs.follows = "nixpkgs";
    };

    advisory-db = {
      url = "git+https://github.com/rustsec/advisory-db?shallow=1";
      flake = false;
    };
  };

  outputs =
    inputs@{
      self,
      nixpkgs,
      crane,
      rust-overlay,
      advisory-db,
      ...
    }:
    let
      # Only x86_64-linux is exercised.
      systems = [ "x86_64-linux" ];
      repo = self.sourceInfo.outPath;
      forAllSystems = f: nixpkgs.lib.genAttrs systems f;

      perSystem =
        system:
        let
          pkgs = import nixpkgs {
            inherit system;
            overlays = [ rust-overlay.overlays.default ];
          };
          lib = pkgs.lib;
          tc = import ./lib/toolchain.nix {
            inherit pkgs;
            self = repo;
          };
          craneLib = (crane.mkLib pkgs).overrideToolchain (_: tc.build);
          mk = import ./lib/pipeline.nix {
            self = repo;
            inherit
              pkgs
              lib
              craneLib
              advisory-db
              inputs
              ;
            gitInputs = { };
          };

          atspi = mk.pipeline {
            name = "atspi2-cua";
            src = craneLib.cleanCargoSource repo;
            lockFile = repo + "/Cargo.lock";
            denyConfig = repo + "/deny.toml";
            bins = {
              cua-adapter = { };
              atspi-ego-lite = { };
              atspi-kbm-mcp = { };
            };
          };

          images = import ./images.nix {
            inherit pkgs lib repo;
            bins = atspi.bins;
          };

          prefixed = prefix: lib.mapAttrs' (n: v: lib.nameValuePair "${prefix}-${n}" v);
        in
        {
          packages = {
            inherit (atspi.bins) cua-adapter atspi-ego-lite atspi-kbm-mcp;
            sbom = atspi.sbom;
            wayland-input = images.wayland-input;
            cua-sway = images.sway;
            cua-desktop-oci = images.desktop.archive;
            cua-desktop-test-oci = images.desktop-test.archive;
            default = atspi.bins.cua-adapter;
          };

          # Every gate is its own derivation (fmt, clippy, test, doc, deny, audit), so a failure
          # names the gate and a cache hit skips the unchanged ones.
          checks = prefixed "atspi2-cua" atspi.checks;

          devShells.default = craneLib.devShell {
            packages = [
              pkgs.cargo-deny
              pkgs.cargo-audit
              pkgs.cargo-cyclonedx
              pkgs.jq
              pkgs.git
            ];
          };

          legacyPackages.materials = {
            toolchain = tc.channel;
            drvPaths.cua-adapter = atspi.bins.cua-adapter.drvPath;
          };
        };
      outs = forAllSystems perSystem;
    in
    {
      packages = nixpkgs.lib.mapAttrs (_: o: o.packages) outs;
      checks = nixpkgs.lib.mapAttrs (_: o: o.checks) outs;
      devShells = nixpkgs.lib.mapAttrs (_: o: o.devShells) outs;
      legacyPackages = nixpkgs.lib.mapAttrs (_: o: o.legacyPackages) outs;
    };
}
