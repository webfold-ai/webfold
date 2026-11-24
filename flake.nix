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
    # (hosting-runtime#73, stacked on #71: a "<url>#<rev>" gitInputs key). NOT merged: after the squash merge this rev
    # may be unreachable. Re-pin to the merge commit
    # (docs/NIX.md, "Re-pinning"). Private repository: locked from a trusted checkout, builders get
    # the tree from the signed cache by narHash.
    tas-nix.url = "git+https://github.com/Tasmanian-Cloud/hosting-runtime?dir=nix&rev=b55ee121bef91ab494841349173268819e052543&shallow=1";

    # Git dependencies named by Cargo.lock (flake = false, pinned by the same rev as the lock). One apeiron and one
    # wirefold for the whole graph; transport is a path member (third_party/transport), not an input.
    apeiron = {
      url = "git+https://github.com/webfold-ai/apeiron?rev=1c3d4a1da565cde409f6f3cb343086aa6853eb9c&shallow=1";
      flake = false;
    };
    wirefold = {
      url = "git+https://github.com/webfold-ai/wirefold?rev=98df8bfb8051fb24ca43ce3ddc446641684ef8f9&shallow=1";
      flake = false;
    };
    relayfold = {
      url = "git+https://github.com/Ptyktos/relayfold?rev=afed0355a5b51777b085473a29720d35ecdf671d&shallow=1";
      flake = false;
    };
    ruler = {
      url = "git+https://github.com/webfold-ai/ruler?rev=6994c74203641fecf16b0d7b147a950f0e1fae06&shallow=1";
      flake = false;
    };
    # Cargo.lock names iotadb at two revs: one input per rev ("<url>#<rev>" keys in gitInputs below).
    glossa = {
      url = "git+https://github.com/webfold-ai/glossa?rev=5ea0ad1d986be6d6818b70aa63885a444817aded&shallow=1";
      flake = false;
    };
    superdocuments = {
      url = "git+https://github.com/webfold-ai/superdocuments?rev=ea1dbe5714a3923136c1dd61e3e4ae4051e13147&shallow=1";
      flake = false;
    };
    # The lock names a second apeiron rev (a different crate graph), a second wirefold rev, the
    # current iotadb rev, and transport as a git source (it used to be a path member).
    apeiron-85b404b8 = {
      url = "git+https://github.com/webfold-ai/apeiron?rev=85b404b8dc89903c5c588a2cd1d10bfa5b9e64bc&shallow=1";
      flake = false;
    };
    wirefold-28d87579 = {
      url = "git+https://github.com/webfold-ai/wirefold?rev=28d875794d4541eb952d23984be411348dc3f1c0&shallow=1";
      flake = false;
    };
    iotadb-62cf42e9 = {
      url = "git+https://github.com/webfold-ai/iotadb?rev=62cf42e935b44d9a50cab01828a59d44cdb47eee&shallow=1";
      flake = false;
    };
    transport-8371c4bc = {
      url = "git+https://github.com/webfold-ai/transport?rev=8371c4bc0b7399a2838e231f697668207f0e43ae&shallow=1";
      flake = false;
    };
    transcode = {
      url = "git+https://github.com/webfold-ai/transcode?rev=8e65c5afeb8adb9663511760b80e19156970207e&shallow=1";
      flake = false;
    };
  };

  outputs =
    { self, tas-nix, ... }@inputs:
    let
      pkgs = tas-nix.inputs.nixpkgs.legacyPackages.x86_64-linux;

      licence = "Apache-2.0";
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
          # One key per git source Cargo.lock names, at the lock's rev. The lib looks up
          # "<url>#<rev>" first and falls back to "<url>"; where one workspace locks the same
          # repository at two revisions the rev-qualified key is the one that matches, and the
          # input's own rev is asserted against the lock's.
          "https://github.com/webfold-ai/apeiron#1c3d4a1da565cde409f6f3cb343086aa6853eb9c" = inputs.apeiron;
          "https://github.com/webfold-ai/apeiron#85b404b8dc89903c5c588a2cd1d10bfa5b9e64bc" = inputs.apeiron-85b404b8;
          "https://github.com/webfold-ai/wirefold#98df8bfb8051fb24ca43ce3ddc446641684ef8f9" = inputs.wirefold;
          "https://github.com/webfold-ai/wirefold#28d875794d4541eb952d23984be411348dc3f1c0" = inputs.wirefold-28d87579;
          "https://github.com/webfold-ai/iotadb#62cf42e935b44d9a50cab01828a59d44cdb47eee" = inputs.iotadb-62cf42e9;
          "https://github.com/webfold-ai/glossa#5ea0ad1d986be6d6818b70aa63885a444817aded" = inputs.glossa;
          "https://github.com/webfold-ai/ruler#6994c74203641fecf16b0d7b147a950f0e1fae06" = inputs.ruler;
          "https://github.com/webfold-ai/superdocuments#ea1dbe5714a3923136c1dd61e3e4ae4051e13147" = inputs.superdocuments;
          "https://github.com/webfold-ai/transcode#8e65c5afeb8adb9663511760b80e19156970207e" = inputs.transcode;
          "https://github.com/webfold-ai/transport#8371c4bc0b7399a2838e231f697668207f0e43ae" = inputs.transport-8371c4bc;
        };
        # The lib's default licence label is the platform's AGPL; webfold's LICENSE is Apache-2.0.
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
        # reqwest's default native-tls (glossa, iceberg in the lock) builds openssl-sys, which needs OpenSSL and
        # pkg-config in the sandbox.
        extraBuildInputs = pkgs: [ pkgs.openssl ];
        extraNativeBuildInputs = pkgs: [ pkgs.pkg-config ];
      };
      # Binaries, SBOM, images, test, clippy: AGENTS.md section 6 gates on `cargo test|clippy --workspace
      # --locked` (webfold and webfold-exad).
      p = tas-nix.lib.mkRustPipeline (common // { cargoExtraArgs = "--locked --workspace"; });
      # doc: the library's doc gate appends `--workspace` itself and cargo rejects it twice, so it cannot
      # share the pipeline above (tas-nix defect 06). Its dependency build is therefore a second one.
      pdoc = tas-nix.lib.mkRustPipeline (common // { bins = { }; oci = { }; });
      # test: the whole workspace's tests, with the names below skipped for what the sandbox lacks. A
      # separate pipeline only because testSkip applies to it alone.
      pt = tas-nix.lib.mkRustPipeline (
        common
        // {
          bins = { };
          oci = { };
          # Evaluated by the build shell: Crane's dependency build runs against a dummy source tree without
          # tests/ (so the list is empty there), the test build against the real one.
          # Tests that need something the Nix build sandbox does not have (reasons, 28 tests):
          #  - a CDP browser endpoint (WEBFOLD_BROWSER_CDP_URL is unset in the sandbox): the 22 failing tests of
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
          cargoExtraArgs = "--locked --workspace";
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
