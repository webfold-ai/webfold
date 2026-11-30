# Reproducible, sandboxed Crane builds for webfold, reusing the tas-nix-build library from
# Tasmanian-Cloud/hosting-runtime (nix/lib is vendored; see README.md).
#
# Use from a checkout:   nix build ./nix#webfold
#
# Rules this file keeps (same as hosting-runtime/nix/flake.nix):
#  * No `nixConfig`: a flake must never be able to add substituters or trusted keys.
#  * Every input is pinned by rev in its URL and by narHash in flake.lock.
#  * Every git source in Cargo.lock must have a matching input below, at the same rev. A missing or
#    mismatched one is an evaluation error in lib/pipeline.nix (fail closed), never a network fetch.
#
# All seven git dependencies are PRIVATE. They are locked from a credentialed checkout with
# scripts/pin-input.sh (README.md, "Private dependencies"); no credential is read by this flake.
{
  description = "webfold: reproducible, sandboxed Crane builds (tas-nix-build pattern)";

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

    # ---- git dependencies named in Cargo.lock (revs must equal the locked revs).
    # One apeiron and one wirefold for the whole graph; transport is a git dependency (webfold-ai/transport), not a vendored copy.
    wirefold = {
      url = "git+https://github.com/webfold-ai/wirefold?rev=ba9a71284844cd1a7f14ae3b7105ad972aaa9e07&shallow=1";
      flake = false;
    };
    apeiron = {
      url = "git+https://github.com/webfold-ai/apeiron?rev=d0eda3226193542949306f767d7280404921546f&shallow=1";
      flake = false;
    };
    transcode = {
      url = "git+https://github.com/Ptyktos/transcode?rev=8e65c5afeb8adb9663511760b80e19156970207e&shallow=1";
      flake = false;
    };
    superdocuments = {
      url = "git+https://github.com/Ptyktos/superdocuments?rev=68c216f70c1cb72a23773e4d68d37430d9e1b4b7&shallow=1";
      flake = false;
    };
    ruler = {
      url = "git+https://github.com/Ptyktos/ruler?rev=bb42d5e698d03cdea5f91f9a2a3e308ed7cb1673&shallow=1";
      flake = false;
    };
    relayfold = {
      url = "git+https://github.com/Ptyktos/relayfold?rev=b50b9e198f41fa9f2c2a7c86cc5dc14ad97e41e4&shallow=1";
      flake = false;
    };
    iotadb = {
      url = "git+https://github.com/webfold-ai/iotadb?rev=21101bdc49bc1a0c30dfe65099397c55091960b9&shallow=1";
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
      systems = [ "x86_64-linux" ];
      repo = self.sourceInfo.outPath;
      forAllSystems = f: nixpkgs.lib.genAttrs systems f;

      gitInputs = {
        "https://github.com/webfold-ai/wirefold" = inputs.wirefold;
        "https://github.com/webfold-ai/apeiron" = inputs.apeiron;
        "https://github.com/Ptyktos/transcode" = inputs.transcode;
        "https://github.com/Ptyktos/superdocuments" = inputs.superdocuments;
        "https://github.com/Ptyktos/ruler" = inputs.ruler;
        "https://github.com/Ptyktos/relayfold" = inputs.relayfold;
        "https://github.com/webfold-ai/iotadb" = inputs.iotadb;
      };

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
              gitInputs
              ;
          };

          # Cargo sources plus the data the tests read (tests/, fixtures/, assets/, ...). The
          # dependency build uses Crane's dummy source, so editing these does not rebuild deps.
          src = lib.cleanSourceWith {
            src = repo;
            filter =
              path: type:
              (craneLib.filterCargoSources path type)
              || (builtins.match ".*/(tests|fixtures|assets|packs|seeds|compat|proof)(/.*)?" path != null);
          };

          webfold = mk.pipeline {
            name = "webfold";
            inherit src;
            lockFile = repo + "/Cargo.lock";
            denyConfig = repo + "/deny.toml";
            bins = {
              webfold = { };
              webfold-mcp = { };
              webfold-scanner = { };
              flaresolverr = { };
              bench = { };
              dev-search-bench = { };
            };
          };

          prefixed = prefix: lib.mapAttrs' (n: v: lib.nameValuePair "${prefix}-${n}" v);
        in
        {
          packages = webfold.bins // {
            sbom = webfold.sbom;
            default = webfold.bins.webfold;
          };

          checks = prefixed "webfold" webfold.checks;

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
            drvPaths.webfold = webfold.bins.webfold.drvPath;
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
