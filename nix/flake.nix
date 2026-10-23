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

          # Tests the hermetic sandbox cannot run, excluded by name from THIS gate only. ci.yml still runs every
          # one of them (with a network, IPv6 loopback and Chrome installed); nothing is deleted or ignored in
          # the source. Each group is why the sandbox cannot run it, checked against the failure text:
          #  * chromeTests   22: spawn Chrome at its hard-coded default path /opt/google/chrome/chrome
          #                  ("Chromium launch: No such file or directory").
          #  * ipv6Tests     4: bind [::1] ("Address family not supported by protocol"); the sandbox has no IPv6.
          #  * networkTests  1: a real TLS handshake with example.com ("no root trust anchors"); no network.
          #  * timingTests   2: wall-clock thresholds (20 s and 100 ms) that this builder misses by 2-3x
          #                  (59.8 s and 217 ms); they measure the machine, not the code.
          chromeTests = [
            "actual_library_disclosures_consume_fuel_and_refuse_insufficient_batches"
            "absent_selected_region_refuses_at_bounded_observation_end"
            "actual_scrolling_reveals_intersection_body_and_consumes_shared_fuel"
            "actual_webfold_path_preserves_explicit_extraction_policies"
            "blocked_and_http_error_states_are_explicit"
            "closed_disclosure_answers_are_not_default_visible_content"
            "default_link_label_cannot_satisfy_requested_readiness"
            "delayed_selected_region_waits_for_actual_body_after_document_complete"
            "exclusive_disclosures_are_captured_before_the_next_closes_them"
            "explicit_document_scope_retains_order_and_only_contained_frames"
            "matched_region_waits_for_actual_css_visibility"
            "invalid_scope_selector_exposes_bounded_observation_reason"
            "observed_button_link_children_preserve_css_and_aria_context"
            "private_redirect_and_subresource_do_not_escape_proxy"
            "public_link_labels_are_opt_in_and_never_private_form_values"
            "raw_inner_text_cannot_claim_hidden_body_without_scroll_or_with_insufficient_fuel"
            "readiness_and_snapshot_bounds_are_not_success_filler"
            "real_external_modules_frames_css_and_literal_code"
            "scoped_disclosures_cannot_reintroduce_outside_answers"
            "rendered_target_acceptance_routes_through_the_coordinator_readiness_selection"
            "scoped_readiness_cannot_use_outside_body_diagnostic"
            "scrolling_and_disclosures_share_one_ui_budget_before_any_extra_click"
          ];
          ipv6Tests = [
            "actual_cli_deadline_bounds_slow_https_acquisition"
            "actual_https_cli_enforces_budget_and_separates_http_target"
            "native_json_cli_retains_terminal_route_and_exact_source_without_refetch"
            "shipped_cli_refuses_loopback_without_contacting_fixture"
          ];
          networkTests = [
            "ssl_chain::tests::inspect_performs_a_real_handshake_and_reads_real_metadata"
          ];
          timingTests = [
            "audit_and_ax_tree_survive_every_shipped_html_page"
            "test_massive_document_throughput_and_scaling"
          ];
          sandboxSkips = chromeTests ++ ipv6Tests ++ networkTests ++ timingTests;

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
                checkPhase = ''
                  runHook preCheck
                  cargoWithProfile test --locked --no-fail-fast -- ${lib.concatMapStringsSep " " (n: "--skip ${n}") sandboxSkips}
                  runHook postCheck
                '';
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
