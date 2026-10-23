# Reproducible, sandboxed Crane builds for webfold, reusing the tas-nix-build library from
# Tasmanian-Cloud/hosting-runtime (nix/lib is vendored unchanged; see README.md).
#
# Use from a checkout:   nix build ./nix#webfold
#
# Rules this file keeps (same as hosting-runtime/nix/flake.nix):
#  * No `nixConfig`: a flake must never be able to add substituters or trusted keys.
#  * Every input is pinned by rev in its URL and by narHash in flake.lock.
#  * Every git source in Cargo.lock must have a matching input below, at the same rev. A missing or
#    mismatched one is an evaluation error in lib/pipeline.nix (fail closed), never a network fetch.
#
# All eight git dependencies are PRIVATE. They are locked from a credentialed checkout with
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

    # Benchmark and review evidence the tests read (benchmarks/ and bench/). CI copies it in with
    # tools/webfold/link_bench.sh at this same pin; keep the two revisions identical.
    webfold-bench = {
      url = "git+https://github.com/webfold-ai/webfold-bench?rev=1885fc73f9c0c27ffc84a57ffb9f1bdbd4c36d7f&shallow=1";
      flake = false;
    };

    # ---- git dependencies named in Cargo.lock (revs must equal the locked revs).
    transport = {
      url = "git+https://github.com/Ptyktos/transport?rev=7d18e36924acc18922b51b41f9739c04a63547b6&shallow=1";
      flake = false;
    };
    transcode = {
      url = "git+https://github.com/Ptyktos/transcode?rev=8e65c5afeb8adb9663511760b80e19156970207e&shallow=1";
      flake = false;
    };
    superdocuments = {
      url = "git+https://github.com/Ptyktos/superdocuments?rev=d6dd2ba809e42a1d9f02913d43fc13bc8fda793f&shallow=1";
      flake = false;
    };
    ruler = {
      url = "git+https://github.com/Ptyktos/ruler?rev=bb42d5e698d03cdea5f91f9a2a3e308ed7cb1673&shallow=1";
      flake = false;
    };
    relayfold = {
      url = "git+https://github.com/Ptyktos/relayfold?rev=39538daedeccd5933e022f9929ae5d9586d129f6&shallow=1";
      flake = false;
    };
    hashtrinity = {
      url = "git+https://github.com/Ptyktos/hashtrinity?rev=2c36b995c82c073c71df7c28b14c62665d62cbf0&shallow=1";
      flake = false;
    };
    calamine-apeiron = {
      url = "git+https://github.com/Ptyktos/calamine-apeiron?rev=03ba3afbf93dc2972a68fbf3f0653cffa9c77628&shallow=1";
      flake = false;
    };
    # Ptyktos/apeiron is retired: the crate lives in Ptyktos/hashtrinity (branch `apeiron`), which Cargo.toml
    # patches in at 255ca30. The same repository is also locked at 2c36b99 (`hashtrinity` above), so
    # gitInputs below keys both by "<url>#<rev>".
    hashtrinity-apeiron = {
      url = "git+https://github.com/Ptyktos/hashtrinity?rev=255ca3018a0f06300153d905cb19b37ea548bb56&shallow=1";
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
        "https://github.com/Ptyktos/transport" = inputs.transport;
        "https://github.com/Ptyktos/transcode" = inputs.transcode;
        "https://github.com/Ptyktos/superdocuments" = inputs.superdocuments;
        "https://github.com/Ptyktos/ruler" = inputs.ruler;
        "https://github.com/Ptyktos/relayfold" = inputs.relayfold;
        "https://github.com/Ptyktos/calamine-apeiron" = inputs.calamine-apeiron;
        # One repository, two locked revisions.
        "https://github.com/Ptyktos/hashtrinity#2c36b995c82c073c71df7c28b14c62665d62cbf0" = inputs.hashtrinity;
        "https://github.com/Ptyktos/hashtrinity#255ca3018a0f06300153d905cb19b37ea548bb56" = inputs.hashtrinity-apeiron;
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

          # Every git-tracked file: the tests read docs/, fixtures/, assets/ and more, and the whole tree is
          # 18 MB. (Crane builds dependencies from a dummy source made from the Cargo files alone.)
          cargoSrc = lib.cleanSource repo;

          # What tools/webfold/link_bench.sh does in CI: real copies (the review gates refuse symlinks) of
          # webfold-bench's benchmarks/ and bench/, each with a marker naming the revision.
          benchRev = inputs.webfold-bench.rev;
          # Then CI's second step: unpack the byte-pinned review evidence (benchmarks/review) from
          # benchmarks/review-bundle with the repository's own script, which verifies every digest.
          src = pkgs.runCommand "webfold-src" { nativeBuildInputs = [ pkgs.python3 ]; } ''
            cp -r ${cargoSrc} $out
            chmod -R u+w $out
            for dir in benchmarks bench; do
              cp -r ${inputs.webfold-bench}/bench/webfold/$dir $out/$dir
              chmod -R u+w $out/$dir
              echo ${benchRev} > $out/$dir/.webfold-bench-rev
            done
            (cd $out && python3 ${repo + "/tools/webfold/review_bundle.py"} --materialize benchmarks/review-bundle --root .)
          '';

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

          # The tests shell out to curl.
          checks = prefixed "webfold" (
            webfold.checks
            // {
              test = webfold.checks.test.overrideAttrs (old: {
                nativeBuildInputs = (old.nativeBuildInputs or [ ]) ++ [ pkgs.curl ];
              });
            }
          );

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
