# webfold on the Tasmanian Cloud build layer (tas-nix-build). See docs/NIX.md.
#   nix build .#webfold                          the CLI (also .#webfold-mcp .#flaresolverr .#webfold-scanner)
#   nix build .#webfold-sbom                     CycloneDX 1.5 SBOM (webfold, webfold-exad)
#   nix build .#webfold-mcp-oci-layout           OCI image layout (manifest digest = index.json)
#   nix flake check                              all six gates (fmt clippy test doc deny audit)
#   nix run .#repro-check -- .#webfold           build twice, compare
# Only git-tracked files are visible to Nix: `git add` before building.
# Out of scope: computesdk-webfold/ and compat/ (TypeScript), proof/ and webfold-dag/proof (Lean), tools/ (Python
# and the separate tools/corpus_review crate), the dev binaries `bench` and `dev-search-bench`.
{
  description = "webfold: web extraction, document conversion and crawling engine on tas-nix-build";

  inputs = {
    # The build layer, pinned by revision (flake.lock carries the narHash; Nix refuses any other
    # tree). This is the head of hosting-runtime branch claude/tas-nix-git-inputs-per-rev
    # (hosting-runtime#73, stacked on #71: a "<url>#<rev>" gitInputs key, which the two hashtrinity
    # revs below need). NOT merged: after the squash merge this rev may be unreachable. Re-pin to the merge commit
    # (docs/NIX.md, "Re-pinning"). Private repository: locked from a trusted checkout, builders get
    # the tree from the signed cache by narHash.
    tas-nix.url = "git+https://github.com/Tasmanian-Cloud/hosting-runtime?dir=nix&rev=b55ee121bef91ab494841349173268819e052543&shallow=1";

    # Git dependencies named by Cargo.lock (flake = false, pinned by the same rev as the lock).
    # Ptyktos/apeiron is gone; its history lives on the `apeiron` branch of Ptyktos/hashtrinity.
    # Cargo.lock therefore names hashtrinity at two revs (this one and `hashtrinity` below).
    apeiron = {
      url = "git+https://github.com/Ptyktos/hashtrinity?ref=apeiron&rev=255ca3018a0f06300153d905cb19b37ea548bb56&shallow=1";
      flake = false;
    };
    hashtrinity = {
      url = "git+https://github.com/Ptyktos/hashtrinity?rev=2c36b995c82c073c71df7c28b14c62665d62cbf0&shallow=1";
      flake = false;
    };
    relayfold = {
      url = "git+https://github.com/Ptyktos/relayfold?rev=39538daedeccd5933e022f9929ae5d9586d129f6&shallow=1";
      flake = false;
    };
    ruler = {
      url = "git+https://github.com/Ptyktos/ruler?rev=bb42d5e698d03cdea5f91f9a2a3e308ed7cb1673&shallow=1";
      flake = false;
    };
    superdocuments = {
      url = "git+https://github.com/Ptyktos/superdocuments?rev=e0fb9a808ce7eca632d840365a6332f7dd571681&shallow=1";
      flake = false;
    };
    transcode = {
      url = "git+https://github.com/Ptyktos/transcode?rev=8e65c5afeb8adb9663511760b80e19156970207e&shallow=1";
      flake = false;
    };
    transport = {
      url = "git+https://github.com/Ptyktos/transport?rev=7d18e36924acc18922b51b41f9739c04a63547b6&shallow=1";
      flake = false;
    };
  };

  outputs =
    { self, tas-nix, ... }@inputs:
    let
      pkgs = tas-nix.inputs.nixpkgs.legacyPackages.x86_64-linux;

      # TEMPORARY workaround for tas-nix defect 02 (docs/NIX.md, "Known limits"): hashtrinity_derive
      # does `#[path = "../../src/proc_masq.rs"]`, but Crane vendors each crate of a git checkout
      # alone, so the file is missing in the sandbox. The same tree with that file also inside the
      # crate and the path made local. Same rev (the lib checks it against Cargo.lock); the pinned
      # narHash is still of the untouched input. Delete this when the tas-nix pin carries the fix.
      hashtrinity =
        (pkgs.runCommand "hashtrinity-vendorable" { } ''
          cp -r ${inputs.hashtrinity} $out
          chmod -R u+w $out
          cp $out/src/proc_masq.rs $out/hashtrinity_derive/src/proc_masq.rs
          substituteInPlace $out/hashtrinity_derive/src/lib.rs \
            --replace-fail '#[path = "../../src/proc_masq.rs"]' '#[path = "proc_masq.rs"]'
        '')
        // {
          inherit (inputs.hashtrinity) rev;
        };

      licence = "FSL-1.1-ALv2";
    in
    let
      system = "x86_64-linux";
      name = "webfold";
      common = {
        inherit system name;
        src = ./.;
        # No rust-toolchain.toml in this repository (CI uses `stable`); an exact release keeps the
        # build reproducible. Same release as hosting-runtime.
        rustChannel = "1.99.0";
        bins = {
          webfold = { };
          webfold-mcp = { };
          flaresolverr = { };
          webfold-scanner = { };
        };
        # The tests read fixtures/, tests/**, assets/ and docs from CARGO_MANIFEST_DIR at run time and
        # include_str! files from several directories: keep the whole tracked tree.
        cleanSource = false;
        # The repository's own policy (valid TOML; sources.allow-org covers the Ptyktos git inputs).
        denyConfig = ./deny.toml;
        gitInputs = {
          # The lock names hashtrinity at two revs (main, and its `apeiron` branch): key the second by rev.
          "https://github.com/Ptyktos/hashtrinity" = hashtrinity;
          "https://github.com/Ptyktos/hashtrinity#255ca3018a0f06300153d905cb19b37ea548bb56" = inputs.apeiron;
          "https://github.com/Ptyktos/relayfold" = inputs.relayfold;
          "https://github.com/Ptyktos/ruler" = inputs.ruler;
          "https://github.com/Ptyktos/superdocuments" = inputs.superdocuments;
          "https://github.com/Ptyktos/transcode" = inputs.transcode;
          "https://github.com/Ptyktos/transport" = inputs.transport;
        };
        # The lib's default licence label is the platform's AGPL; webfold's LICENSE is FSL-1.1-ALv2.
        # The images carry curl (src/headless.rs and the proxy path shell out to it) and the system CA
        # bundle (the native TLS client reads it).
        oci.webfold-mcp = {
          extraContents = [ pkgs.curl pkgs.cacert ];
          labels."org.opencontainers.image.licenses" = licence;
        };
        oci.webfold = {
          extraContents = [ pkgs.curl pkgs.cacert ];
          labels."org.opencontainers.image.licenses" = licence;
        };
        # Tests that exercise the curl code path (`headless::tests::curl_*`) run `curl` against a loopback
        # listener and block forever when it is missing.
        crateNativeBuildInputs = pkgs: [ pkgs.curl ];
      };
      # Binaries, SBOM, images, test, clippy: AGENTS.md section 6 gates on `cargo test|clippy --workspace
      # --locked` (webfold and webfold-exad).
      p = tas-nix.lib.mkRustPipeline (common // { cargoExtraArgs = "--locked --workspace"; });
      # doc: the library's doc gate appends `--workspace` itself and cargo rejects it twice, so it cannot
      # share the pipeline above (tas-nix defect 06). Its dependency build is therefore a second one.
      pdoc = tas-nix.lib.mkRustPipeline (common // { bins = { }; oci = { }; });
      # test: this checkout cannot build 19 of the 77 integration tests. They `include_str!` files under
      # benchmarks/review/, which is git-ignored and materialised by tools/webfold/check.sh from
      # benchmarks/review-bundle/, and that bundle is not in the repository (`git ls-files benchmarks` is
      # empty), so `cargo test --workspace --locked` fails to compile in a clean clone (docs/NIX.md,
      # finding F1). The test gate runs the library, the binaries' unit tests and the 58 integration tests
      # that do not reference benchmarks/review; the 19 are excluded by a grep in the build shell, not by hand.
      pt = tas-nix.lib.mkRustPipeline (
        common
        // {
          bins = { };
          oci = { };
          # Evaluated by the build shell: Crane's dependency build runs against a dummy source tree without
          # tests/ (so the list is empty there), the test build against the real one.
          # Tests that need something the Nix build sandbox does not have (reasons, 28 tests):
          #  - a Chromium binary ("Chromium launch: No such file or directory"): the 22 failing tests of
          #    tests/browser_acquisition_review.rs (its other 4 run);
          #  - a TLS trust store and the internet (ssl_chain: "no root trust anchors", handshake with example.com);
          #  - IPv6 loopback ("Address family not supported by protocol" in tests/cli_acquisition_review.rs, 4 tests);
          #  - a quiet machine (real_world_stress: "release 5MB extraction took 165ms, exceeding 100ms").
          # They stay in cargo CI. The tests that fail for other reasons are NOT skipped (docs/NIX.md, F2-F5).
          testSkip = [
            "actual_webfold_path_preserves_explicit_extraction_policies"
            "absent_selected_region_refuses_at_bounded_observation_end"
            "actual_scrolling_reveals_intersection_body_and_consumes_shared_fuel"
            "actual_library_disclosures_consume_fuel_and_refuse_insufficient_batches"
            "closed_disclosure_answers_are_not_default_visible_content"
            "blocked_and_http_error_states_are_explicit"
            "default_link_label_cannot_satisfy_requested_readiness"
            "delayed_selected_region_waits_for_actual_body_after_document_complete"
            "exclusive_disclosures_are_captured_before_the_next_closes_them"
            "explicit_document_scope_retains_order_and_only_contained_frames"
            "invalid_scope_selector_exposes_bounded_observation_reason"
            "matched_region_waits_for_actual_css_visibility"
            "observed_button_link_children_preserve_css_and_aria_context"
            "private_redirect_and_subresource_do_not_escape_proxy"
            "readiness_and_snapshot_bounds_are_not_success_filler"
            "public_link_labels_are_opt_in_and_never_private_form_values"
            "raw_inner_text_cannot_claim_hidden_body_without_scroll_or_with_insufficient_fuel"
            "real_external_modules_frames_css_and_literal_code"
            "rendered_target_acceptance_routes_through_the_coordinator_readiness_selection"
            "scoped_disclosures_cannot_reintroduce_outside_answers"
            "scrolling_and_disclosures_share_one_ui_budget_before_any_extra_click"
            "scoped_readiness_cannot_use_outside_body_diagnostic"
            "inspect_performs_a_real_handshake_and_reads_real_metadata"
            "actual_cli_deadline_bounds_slow_https_acquisition"
            "native_json_cli_retains_terminal_route_and_exact_source_without_refetch"
            "actual_https_cli_enforces_budget_and_separates_http_target"
            "shipped_cli_refuses_loopback_without_contacting_fixture"
            "test_massive_document_throughput_and_scaling"
          ];
          cargoExtraArgs = ''
            --locked --lib --bins $(for f in tests/*.rs; do [ -f "$f" ] && ! grep -q benchmarks/review "$f" && printf -- '--test %s ' "$(basename "$f" .rs)"; done)'';
        }
      );
      checks = p.checks // {
        inherit (pdoc.checks) doc;
        inherit (pt.checks) test;
      };
    in
    {
      packages.${system} = p.packages;
      checks.${system} = pkgs.lib.mapAttrs' (g: v: pkgs.lib.nameValuePair "${name}-${g}" v) checks;
      apps.${system} = p.apps;
      devShells.${system}.default = p.devShell;
    };
}
