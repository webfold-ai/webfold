# VENDORED from Tasmanian-Cloud/hosting-runtime nix/lib/pipeline.nix @ 4f62c245d963 (branch claude/ecstatic-albattani-j5f66c: "<url>#<rev>" gitInputs keys, needed for two hashtrinity revisions).
#
#   pipeline { name; src; lockFile; denyConfig; bins }   a self-contained workspace
#   slice    { name; members; siblings; lockFile; bins }  a slice of hosting-runtime's workspace
#
# Both return { deps; bins; checks; sbom; vendorDir }.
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
      # An input is keyed by its repository URL, or by "<url>#<rev>" when one workspace locks the same
      # repository at two revisions (e.g. a dependency pinned at one commit and a crate that lives on
      # another branch of that same repository). The "<url>#<rev>" key wins when both exist.
      input =
        gitInputs."${g.url}#${g.rev}" or gitInputs.${g.url}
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
            # --no-deps: path dependencies outside this workspace (hashtrinity, saga) are not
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

  slice =
    {
      name,
      members,
      siblings,
      lockFile,
      bins,
    }:
    let
      root = builtins.readFile (self + "/Cargo.toml");
      rootDeny = builtins.readFile (self + "/deny.toml");

      # The workspace manifest says `members = [ ...all 50 crates... ]` and reaches sibling
      # checkouts through relative paths. A slice keeps everything else (versions, lints,
      # workspace.dependencies) verbatim, narrows `members`, and moves the pinned siblings to
      # vendor/<name> inside the source root. `exclude = ["vendor"]` stops cargo from promoting
      # them to workspace members (path dependencies under the root otherwise are).
      beforePatch = lib.head (lib.splitString "\n[patch." root);
      mParts = lib.splitString "members = [" beforePatch;
      afterMembers = lib.concatStringsSep "\n]" (lib.tail (lib.splitString "\n]" (lib.elemAt mParts 1)));
      memberList = lib.concatMapStringsSep ", " (m: "\"crates/${m}\"") members;
      narrowed = "${lib.head mParts}members = [ ${memberList} ]\nexclude = [ \"vendor\" ]${afterMembers}";
      rewritten = builtins.replaceStrings
        [ "../../../hashtrinity" "../../../saga" ]
        [ "vendor/hashtrinity" "vendor/saga" ]
        narrowed;
      patches = ''

        # tas-nix-build: flake-owned [patch] section. The workspace's own [patch] sections point
        # at sibling checkouts whose layout has drifted from the pinned revs (see
        # docs/tas-nix-build.md). The GitHub hashtrinity URL is redirected to the one pinned
        # hashtrinity input so the types unify. (servelet used to name a self-hosted GitLab URL for
        # hashtrinity that builders cannot reach and needed a second section; it names the GitHub
        # rev now.)
        [patch."https://github.com/Ptyktos/hashtrinity"]
        hashtrinity = { path = "vendor/hashtrinity" }
        hashtrinity_derive = { path = "vendor/hashtrinity/hashtrinity_derive" }
        hashtrinity_codegen = { path = "vendor/hashtrinity/hashtrinity_codegen" }
      '';
      manifest =
        pkgs.runCommand "Cargo.toml"
          {
            text = rewritten + patches;
            passAsFile = [ "text" ];
          }
          "cp $textPath $out";

      # cargo-deny `sources`: allow exactly the git repositories that are flake inputs.
      allowGit = lib.concatMapStringsSep ", " (u: "\"${u}\"") (
        lib.unique (map (k: lib.head (lib.splitString "#" k)) (lib.attrNames gitInputs))
      );
      denyFile = builtins.toFile "deny.toml" (
        builtins.replaceStrings [ "allow-git = []" ] [ "allow-git = [ ${allowGit} ]" ] rootDeny
      );

      src = pkgs.runCommand "${name}-src" { } ''
        mkdir -p $out/crates $out/vendor
        ${lib.concatMapStrings (m: "cp -r ${self + "/crates/${m}"} $out/crates/${m}\n") members}
        ${lib.concatMapStrings (s: "cp -r ${inputs.${s}} $out/vendor/${s}\n") siblings}
        cp ${manifest} $out/Cargo.toml
        cp ${lockFile} $out/Cargo.lock
        cp ${self + "/rust-toolchain.toml"} $out/rust-toolchain.toml
        cp ${denyFile} $out/deny.toml
        chmod -R u+w $out
      '';
    in
    mkCore {
      inherit name src lockFile bins;
      denyConfig = denyFile;
      # Crane's dependency-only build replaces the source of EVERY package in the source tree
      # with an empty stub, so that only the dependency graph is built and cached. The pinned
      # siblings under vendor/ are path dependencies, so they were stubbed too: `hashtrinity`
      # compiled as an empty crate and `relayfold` then failed with E0432 "no `Coord` in the
      # root" (decision record F1; the pinned revisions are consistent, cargo builds them fine).
      # The siblings are third-party code pinned by rev and narHash, not our workspace, so the
      # dependency build gets them verbatim. A change to a sibling input rebuilds the
      # dependencies, which is correct.
      depsExtraArgs.extraDummyScript = ''
        rm -rf $out/vendor
        cp -r ${src}/vendor $out/vendor
        chmod -R u+w $out/vendor
      '';
      # `cargo fmt --all` also formats path dependencies (vendor/*); format only our members.
      fmtArgs = lib.concatMapStringsSep " " (m: "-p ${m}") members;
    };
}
