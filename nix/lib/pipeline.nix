# Derived from Tasmanian-Cloud/hosting-runtime nix/lib/pipeline.nix @ c6bda8ebff2bffb6e72791e5616d8db6816355a4, minus its
# `slice` function (hosting-runtime workspace slicing; unused here, and the only code naming a retired sibling crate).
# The Crane pipeline: one deps derivation, one package per binary, and one derivation per gate.
#
#   pipeline { name; src; lockFile; denyConfig; bins }   a self-contained workspace
#
# It returns { deps; bins; checks; sbom; vendorDir }.
{
  pkgs,
  lib,
  craneLib,
  advisory-db,
  self,
  inputs,
  gitInputs,
}:
let
  version = "0.1.0";

  normUrl = u: lib.removeSuffix ".git" u;

  # `git+https://host/org/repo.git?rev=..#<sha>` -> { url = "https://host/org/repo"; rev = "<sha>"; }
  parseGitSource =
    source:
    let
      noPrefix = lib.removePrefix "git+" source;
      frag = lib.splitString "#" noPrefix;
      base = lib.head (lib.splitString "?" (lib.head frag));
    in
    {
      url = normUrl base;
      rev = lib.last frag;
    };

  # Vendoring that never touches the network and never needs a credential: every git checkout
  # is replaced by the pinned flake input (already in the store, or substituted by narHash from
  # the signed cache). A git source with no input, or a locked rev that differs from the input's
  # rev, is an evaluation error: fail closed.
  overrideVendorGitCheckout =
    ps: drv:
    let
      p = lib.head ps;
      g = parseGitSource p.source;
      input =
        gitInputs.${g.url}
          or (throw "tas-nix-build: Cargo.lock names git source ${p.source} but flake.nix has no input for ${g.url}; add one (scripts/pin-input.sh) and review it like a dependency");
    in
    assert
      (input.rev or null) == g.rev
      || throw "tas-nix-build: ${g.url} is locked to ${g.rev} in Cargo.lock but the flake input is at ${input.rev or "?"}";
    drv.overrideAttrs (_: {
      src = input;
    });

  vendorFor =
    lockFile:
    craneLib.vendorCargoDeps {
      cargoLock = lockFile;
      cargoLockContents = builtins.readFile lockFile;
      # Only the lock matters for vendoring; this directory holds nothing else (no .cargo/config).
      src = builtins.dirOf lockFile;
      inherit overrideVendorGitCheckout;
    };

  # Advisories deliberately ignored by the repo's own deny.toml are ignored by the audit gate
  # too: one list, in one reviewed file.
  auditIgnores =
    denyFile:
    let
      d = builtins.fromTOML (builtins.readFile denyFile);
    in
    lib.concatMapStringsSep " " (id: "--ignore ${id}") (d.advisories.ignore or [ ]);

  mkCore =
    {
      name,
      src,
      lockFile,
      denyConfig,
      bins,
      fmtArgs ? "--all",
      extraArgs ? { },
      # Extra arguments for the dependency derivation only (not for the package or the gates).
      depsExtraArgs ? { },
    }:
    let
      vendorDir = vendorFor lockFile;
      common = {
        inherit src version;
        pname = name;
        strictDeps = true;
        cargoVendorDir = vendorDir;
      } // extraArgs;

      deps = craneLib.buildDepsOnly (common // depsExtraArgs);

      mkBin =
        bin: _:
        craneLib.buildPackage (
          common
          // {
            pname = bin;
            cargoArtifacts = deps;
            cargoExtraArgs = "--locked --bin ${bin}";
            # Tests are their own gate (checks.*-test); the package build only builds.
            doCheck = false;
          }
        );
      binPkgs = lib.mapAttrs mkBin bins;

      checks = {
        fmt = craneLib.cargoFmt {
          inherit src version;
          pname = name;
          cargoExtraArgs = fmtArgs;
        };
        clippy = craneLib.cargoClippy (
          common
          // {
            cargoArtifacts = deps;
            # --no-deps: path dependencies outside this workspace are not
            # ours to lint here. Every warning is an error, as in the repo's CI convention.
            cargoClippyExtraArgs = "--all-targets --no-deps -- --deny warnings";
          }
        );
        test = craneLib.cargoTest (
          common
          // {
            cargoArtifacts = deps;
            cargoTestExtraArgs = "--no-fail-fast";
          }
        );
        doc = craneLib.cargoDoc (
          common
          // {
            cargoArtifacts = deps;
            cargoDocExtraArgs = "--no-deps --workspace";
            env.RUSTDOCFLAGS = "--deny warnings";
          }
        );
        deny = craneLib.cargoDeny (
          common
          // {
            cargoArtifacts = null;
            cargoDenyChecks = "bans licenses sources";
          }
        );
        audit = craneLib.cargoAudit {
          inherit src advisory-db version;
          pname = name;
          # `yanked` is ignored on purpose: the sandbox has no network, so cargo-audit cannot
          # query the crates.io index and would only print an unactionable error. Yanked
          # releases are checked at lock-update time (scripts/lock-audit.sh), where the network
          # is available. Advisories come from the pinned advisory-db input, offline.
          cargoAuditExtraArgs = "--deny warnings --ignore yanked ${auditIgnores denyConfig}";
        };
      };

      # CycloneDX SBOM of the resolved dependency graph, generated offline from the vendored
      # sources. Crane has no SBOM support of its own (checked: no mention in its source or docs).
      sbom = craneLib.mkCargoDerivation (
        common
        // {
          pnameSuffix = "-sbom";
          cargoArtifacts = null;
          doInstallCargoArtifacts = false;
          nativeBuildInputs = [ pkgs.cargo-cyclonedx ];
          buildPhaseCargoCommand = ''
            CARGO_NET_OFFLINE=true cargo cyclonedx --format json --spec-version 1.5 --all-features
          '';
          installPhaseCommand = ''
            mkdir -p $out
            find . -name '*.cdx.json' -not -path './target/*' | sort | while read -r f; do
              cp "$f" "$out/$(basename "$f")"
            done
          '';
          doCheck = false;
        }
      );
    in
    {
      inherit
        deps
        checks
        sbom
        vendorDir
        ;
      bins = binPkgs;
    };
in
{
  pipeline = args: mkCore (args // { extraArgs = { }; });
}
