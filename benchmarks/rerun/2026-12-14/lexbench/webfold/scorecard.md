# Scorecard: item540_webfold_full

## Run summary

- score_eligible: `False`
- enabled_subsets: `l1.agent_browser_scenarios, l1.agent_browser_tool, l1.cdp_use, l1.chrome_devtools_mcp, l1.chrome_remote_interface, l1.chromedp, l1.chromiumoxide, l1.ferrum, l1.playwright, l1.puppeteer, l1.pydoll, l1.raw_cdp, l1.rod, l1.selenium, l1.stagehand, l2.playwright, l2.puppeteer, l2.web_platform`
- attempts: `1928`

| engine | binary | version | sha12 |
|---|---|---|---|
| chrome | `build_artifacts/chrome-for-testing/bin/chrome` | 151.0.7922.47 | `3b0be9872ea9` |
| lightpanda | `build_artifacts/lightpanda/zig-out/bin/lightpanda` | 1.0.0-dev.321+b04c99a9 | `None` |
| moli | `build_artifacts/moli/bin/moli` | moli 0.1.1 | `None` |
| obscura | `build_artifacts/obscura/bin/obscura` | obscura 0.1.11 | `None` |
| webfold | `build_artifacts/webfold/bin/webfold` | webfold v0.2.0 | `c23d390e36be` |

## Chrome baseline check

| task | attempt | status |
|---|---:|---|

## Evaluation boundary

- L1 reports protocol/driver compatibility at task-attempt granularity.
- L2 headline rates report semantic capabilities; correlated probes must all pass, but count as one capability-attempt. Driver cross-checks and diagnostics are separate evidence.

## L1 protocol / driver compatibility evidence

| layer | subset | task | engine | attempt | status | failure.class | failure.origin |
|---|---|---|---|---:|---|---|---|
| L1 | l1.raw_cdp | pw_raw_browser_getversion | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_browser_getbrowsercommandline | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_dom_describenode | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_accessibility_getfullaxtree | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_dom_getboxmodel | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_css_getcomputedstylefornode | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_dom_getcontentquads | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_dom_getflatteneddocument | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_dom_requestchildnodes | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_dom_performsearch | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_dom_queryselectorouterhtml | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_dom_resolvenode | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_emulation_devicemetrics | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_emulation_setcputhrottlingrate | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_emulation_setemulatedmedia | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_emulation_setfocusemulationenabled | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_emulation_setgeolocationoverride | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_emulation_setlocaleoverride | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_emulation_settimezoneoverride | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_emulation_settouchemulationenabled | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_emulation_setuseragentoverride | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_abortcontroller | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_arraybuffer | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_atobbtoa | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_blobtype | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_bodyinnertextlength | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_computedstyledisplay | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_cryptorandomuuid | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_customelements | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_devicepixelratio | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_documentcharset | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_documentcookie | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_documentreadystate | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_domparser | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_eventtarget | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_fetchtype | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_formslength | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_historylength | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_imageslength | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_intersectionobserver | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_intldatetimeformat | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_intlnumberformat | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_jsonparse | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_localstoragetype | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_locationhref | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_matchmediareducedmotion | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_mutationobserver | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_navigatorlanguages | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_navigatoronline | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_navigatorplatform | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_navigatoruseragent | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_performancenow | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_promiseall | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_queryselectorexists | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_screensize | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_scriptslength | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_sessionstoragetype | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_structuredclone | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_textencoder | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_urlconstructor | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_urlsearchparams | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_viewportsize | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_websockettype | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_expr_workertype | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_misc_enabledomains | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_input_dispatchkeyevent | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_input_dispatchmouseevent | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_network_cookies | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_log_entryadded | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_network_clearbrowsercache | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_network_clearbrowsercookies | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_network_setcachedisabled | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_page_getframetree | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_network_setextrahttpheaders | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_page_addscripttoevaluateonnewdocument | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_page_createisolatedworld | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_page_getlayoutmetrics | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_page_reloadlifecycle | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_page_getnavigationhistory | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_page_getresourcetree | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_page_navigateruntimedom | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_performance_getmetrics | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_page_searchinresource | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_page_setdocumentcontent | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_page_setlifecycleeventsenabled | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_runtime_awaitpromise | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_runtime_callfunctionon | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_runtime_compilerunscript | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_runtime_discardconsoleentries | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_runtime_evaluateprimitives | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_runtime_exceptiondetails | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_schema_getdomains | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_security_setignorecertificateerrors | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_runtime_getproperties | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_runtime_globallexicalscopenames | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_runtime_releaseobject | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | pw_raw_target_pageruntime | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | runtime_evaluate_basic_001 | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_act_binding_execution_context | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_act_binding_roundtrip | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_act_callfn_arguments | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_act_callfn_await_promise | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_act_callfn_element_click | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_act_callfn_exception | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_act_callfn_return_by_value | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_act_dispatchkey_listener | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_act_getprops_accessor | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_act_getprops_own | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_act_inserttext_value | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_act_release_object | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_act_release_object_group | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_actl2_binding_action | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_actl2_callfn_click_xhr | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_actl2_dispatchkey_search | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_actl2_inserttext_submit | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_actl2_multi_field_form | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ax_aria_hidden_ignored | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ax_checkbox_checked_state | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ax_control_disabled_state | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ax_depth_truncation | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ax_enable_disable_idempotent | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ax_heading_level_property | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ax_iframe_frameid_scope | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ax_name_arialabel_priority | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ax_name_from_label_association | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ax_query_by_name | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ax_query_by_role | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ax_role_name_value_triples | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_axl2_arialabel_answer | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_actl2_paging_fetch | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_axl2_checked_summary | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_axl2_disabled_summary | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_axl2_hidden_decoy | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_browser_get_version | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_axl2_role_table_extraction | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_audits_enable_issue_event | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_dom_enable_get_document | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_axl2_arialive_update | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_log_enable_entry_event | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_network_enable_request_event | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_page_create_isolated_world | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_page_enable_load_event | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_page_get_frame_tree | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_page_set_lifecycle_events | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_performance_enable_metrics | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_replay_playwright | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_replay_puppeteer | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_run_if_waiting_for_debugger | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_page_add_script_new_document | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_target_create_and_info | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_target_detached_event | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_target_get_browser_contexts | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_target_get_targets | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_target_set_discover_targets | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_runtime_enable_context_event | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_target_attach_to_target | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_boot_target_auto_attach | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_diag_dispatchmouse_geometry | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_diag_domsnapshot_computed_styles | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_diag_domsnapshot_shape | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_diag_gbcr_fixed | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_diag_getboxmodel_border_box | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_diag_getboxmodel_dims | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_diag_layoutmetrics_viewport | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_diag_getcontentquads_shape | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_diag_offset_dims_fixed | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_diag_scrollsize_fixed | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_continue_with_auth_probe | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_continue_request_modify_headers | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_continue_request_modify_url | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_enable_no_patterns | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_enable_patterns_continue | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_fail_request | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_fail_request_alt_reason | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_fulfill_custom_response | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_fulfill_json | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_disable_stops_pausing | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_load_network_resource | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_network_get_response_body | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_network_relative_ordering | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_request_paused_request_stage_fields | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_fulfill_status_override_404 | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_response_stage_take_stream | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_h_compute_product | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_h_counter_clicks | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_h_form_checksum | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_h_frame_token | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ifx_block_resource_fallback | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ifx_header_rewrite_client | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ifx_json_field_inject | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ifx_mock_api_rewrite | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ifx_multi_intercept | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ifx_request_rewrite_url | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_dom_getboxmodelfornode | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_emulation_devicemetrics_badwidth | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_input_dispatchkey_badtype | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_input_dispatchkey_missing_type | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_nonexistent_domain | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_page_deletecookie | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_page_navigate_badurl | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_runtime_evaluateexpression | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_runtime_getproperties_badobjid | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_target_attach_missing_targetid | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ifx_response_body_tamper | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_browser_cancel_download | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_ifx_status_override_branch | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_browser_download | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_browser_grant_permissions | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_browser_set_permission | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_browser_window | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_fetch_auth_required_e2e | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_dom_describenode_objectid | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_dom_focus_activeelement | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_dom_getdocument_depth | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_dom_getframeowner | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_dom_getnodeforlocation | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_dom_node_mapping | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_dom_queryselectorall | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_dom_resolvenode_group | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_dom_search | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_dom_setfileinputfiles | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_misc_audits_issue | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_misc_autofill | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_misc_domstorage | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_misc_log_entryadded | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_misc_performance_metrics | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_misc_runtime_console | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_misc_runtime_exception | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_misc_runtime_queryobjects_binding | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_misc_input_scroll | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_misc_storage_cookies | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_bypass_service_worker | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_clear_browser_cache | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_clear_browser_cookies | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_cookie_delete | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_cookie_set_get | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_emulate_offline | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_extra_http_headers | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_extra_info_events | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_get_all_cookies | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_get_request_post_data | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_loading_failed_event | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_request_lifecycle_events | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_set_cache_disabled | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_websocket_close_events | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_misc_runtime_context_lifecycle | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_websocket_open_events | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_net_user_agent_override | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_close | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_bring_to_front | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_bypass_csp | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_download_events | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_dialog_confirm | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_file_chooser | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_dialog_prompt | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_frame_loading | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_frame_navigated | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_misc_security | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_frame_requested_navigation | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_lifecycle_events | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_frame_attach_detach | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_navigated_within_document | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_navigate | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_reload | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_window_open | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_target_attach_detach | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_set_document_content | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_remove_init_script | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2demo_ax_role_query | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2demo_binding_called | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_page_navigation_history | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2demo_negative_deprecated_probe | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_target_browsercontext_isolation | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2demo_target_attach_handshake | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_continuetolocation | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_disable | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2demo_fetch_intercept_fulfill | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_enable_disable | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_ev_paused | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_ev_resumed | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_ev_scriptfailedtoparse | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_ev_scriptparsed | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_getpossiblebreakpoints | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_evaluateoncallframe | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_getscriptsource | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_pause | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_removebreakpoint | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_pause_resume | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_searchincontent | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_restartframe | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_setasynccallstackdepth | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_setbreakpoint | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_setbreakpointbyurl | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_setbreakpointsactive | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_setinstrumentationbreakpoint | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_setpauseonexceptions | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_setskipallpauses | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_stepinto | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_setvariablevalue | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_stepout | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_disable | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_ev_attributemodified | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_debugger_stepover | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_ev_attributeremoved | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_ev_characterdatamodified | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_ev_childnodecountupdated | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_ev_childnodeinserted | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_ev_childnoderemoved | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_ev_documentupdated | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_ev_setchildnodes | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_getattributes | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_hidehighlight | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_highlightnode | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_highlightrect | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_moveto | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_removeattribute | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_removenode | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_setattributesastext | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_setattributevalue | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_setnodename | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_setnodevalue | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_dom_setouterhtml | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_domdebugger_geteventlisteners | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_domdebugger_removedombreakpoint | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_domdebugger_removeeventlistenerbreakpoint | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_domdebugger_removexhrbreakpoint | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_domdebugger_setdombreakpoint | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_domdebugger_seteventlistenerbreakpoint | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_domdebugger_setxhrbreakpoint | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_emulation_cleargeolocationoverride | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_emulation_clearidleoverride | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_emulation_setdefaultbackgroundcoloroverride | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_emulation_setdevicemetricsoverride_clear | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_emulation_setemulatedostextscale | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_emulation_setemulatedvisiondeficiency | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_emulation_setidleoverride_clear | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_emulation_setscriptexecutiondisabled | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_input_canceldragging | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_input_dispatchtouchevent | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_input_setignoreinputevents | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_io_resolveblob | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_log_clear | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_log_disable | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_log_startviolationsreport | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_log_stopviolationsreport | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_network_disable | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_network_ev_datareceived | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_network_eventsource_message | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_t2_target_lifecycle_events | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_network_request_served_from_cache | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_network_websocket_frames | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_page_disable | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_page_ev_javascriptdialogclosed | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_page_getappmanifest | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_page_resetnavigationhistory | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_page_stoploading | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_performance_disable | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_profiler_disable | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_profiler_enable_disable | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_profiler_ev_consoleprofilefinished | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_profiler_ev_consoleprofilestarted | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_profiler_getbesteffortcoverage | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_profiler_precisecoverage | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_profiler_setsamplinginterval | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_profiler_start_stop | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_profiler_stop | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_profiler_stopprecisecoverage | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_profiler_takeprecisecoverage | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_runtime_awaitpromise | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_runtime_disable | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_runtime_setasynccallstackdepth | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_security_disable | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_tracing_end | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_tracing_ev_tracingcomplete | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v4_cdp_tracing_start_end | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_check_checkbox | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_click_viacss | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_console_logs | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_click_viaref | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_cookies_roundtrip | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_dblclick | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_eval_arithmetic | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_errors_pageerrors | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_eval_async | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_eval_json | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_eval_dom | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_eval_mutatedom | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_eval_throws | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_fill_input | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_find_placeholder | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_find_role | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_find_text | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_get_attr | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_focus | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_get_cdpurl | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_get_box | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_get_count | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_get_html | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_get_styles | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_get_text | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_get_title | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_get_url | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_get_value | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_is_checked | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_hover | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_is_enabled | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_is_visible | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_keyboard_type | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_nav_clicklink | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_nav_back | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_network_requests | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_open | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_press_key | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_nav_forward | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_read | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_read_url | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_scroll_down | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_scrollintoview | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_select_dropdown | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_snapshot | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_snapshot_interactive | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_snapshot_scoped | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_tab_list | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_storage_localroundtrip | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_tab_newclose | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_type_intoinput | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_uncheck_checkbox | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_wait_ms | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_wait_selector | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_check_uncheck | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_console | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_click | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_cookies_get | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_dialog_click_detect | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_dialog_accept | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_download | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_eval | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_eval_fetch | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.agent_browser_tool | ab_probe_fill | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_network_requests | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_network_har | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_open | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_network_route | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_profiler_start | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_select | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_set_media | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_set_viewport | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_snapshot_i | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_storage_local_session | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_tab_new | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_main_nav_reload | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_agentloop_ax_id_stable_across_mutation__pw | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_upload | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_tool | ab_probe_trace_start | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_agentloop_ax_role_name_ids__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_app_add_single_item__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_app_cart_total_two_items__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_app_cart_persists_reload__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_app_checkout_receipt__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_app_locked_without_login__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_app_login_greets__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_app_full_flow_aggregate__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_app_filter_narrows__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_app_filter_then_add__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_computed_style_breadth__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_cs_eval_context_persists__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_cs_fresh_page_no_stale_globals__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_cs_ready_state_complete__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_cs_second_page_independent_nav__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_cs_session_survives_three_pages__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_cs_two_pages_isolated__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_cs_ua_surface__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_cs_url_surface__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_dl_download_checksum__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_app_logout_locks__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_app_qty_accumulates__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_app_remove_item__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_dlg_alert_message__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_dlg_confirm_accept__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_dlg_confirm_dismiss__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_dlg_prompt_text__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_form_checkbox_check__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_dlg_sequence_two_dialogs__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_form_checkbox_event__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_dyn_counter_clicks__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_form_focus_active_element__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_form_fill_overwrites__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_form_press_enter_handler__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_form_fill_readback__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_dyn_paging_final__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_form_label_click_toggles__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_form_radio_pick__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_form_select_option__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_fr_child_posts_parent__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_fr_child_self_navigation__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_fr_cross_origin_blocked__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_fr_cross_origin_frame_evaluate__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_fr_dynamic_iframe_attach__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_fr_frame_tree_shape__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_fr_iframe_detach__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_fr_nested_two_levels__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_fr_oopif_attach_read_detach__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_fr_sibling_isolation__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_fr_static_child_read__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_loc_adjacent_sibling__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_loc_class_count__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_loc_descendant_scope__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_loc_iframe_same_origin_read__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_loc_iframe_scope_top_document__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_form_textarea_fill__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_loc_nth_child_text__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_loc_shadow_closed_hidden__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_loc_shadow_open_pierce__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_loc_attribute_selector_click__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_multi_tab_collect__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_nav_back_restores__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_nav_cross_page__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_loc_missing_element_fails_cleanly__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_nav_forward_after_back__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_nav_push_state__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_nav_hash_change__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_nav_redirect_chain__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_nav_push_state_back__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_nav_reload_title__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_nav_replace_state_collapses_entry__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_locator_textbox_len__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_nav_title_read__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_nav_slow_document__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_form_submit_roundtrip__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_nav_reload_resets_dom__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_net_document_fulfill__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_net_abort_subresource_image__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_net_auth_header_roundtrip__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_net_extra_headers_echo__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_net_auth_challenge_then_pass__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_net_mock_only_matching__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_net_request_recorded__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_net_route_abort_handled__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_net_route_content_type__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_obs_aria_snapshot_structure__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_obs_ax_snapshot_heading__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_obs_ax_snapshot_label__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_obs_box_model_geometry__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_net_route_mock_json__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_net_route_passthrough__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_obs_title_url_surface__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_obs_visibility_matrix__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_st_cookie_document_roundtrip__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_st_cookie_survives_reload__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_st_local_roundtrip__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_st_local_shared_same_origin__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_st_local_survives_reload__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_obs_console_error_captured__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_st_session_storage_roundtrip__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_st_session_isolated_new_page__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_st_storage_remove__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_up_upload_filereader__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_wait_attribute_set__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_wait_element_hidden__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_net_route_rewrite_status__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_wait_late_item__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_wait_list_progressive_fill__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_obs_console_log_captured__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | sc_wait_spinner_replaced__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_wait_two_phase_settle__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_wait_slow_badge__pw | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_wait_enabled_then_click__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | v3_pw_act_click_counter | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | v3_pw_act_keyboard_press | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_act_fill_form | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | v3_pw_act_check_select | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | v3_pw_cal_compute_product | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | v3_pw_cal_frame_token | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_cal_mock_api | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_conn_browser_cdp_session | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_conn_connect_version | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_conn_new_page_eval | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_conn_two_pages | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_cookie_roundtrip | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_eval_arithmetic | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_eval_content_html | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_eval_dom_read | webfold | 1 | pass |  |  |
| L1 | l1.playwright | sc_up_upload_server_checksum__pw | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | v3_pw_int_route_abort | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_int_route_fulfill | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_nav_back_forward | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_nav_goto_status | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_nav_reload | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_nav_title_url | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_nav_wait_for_selector | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_obs_ax_snapshot | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_obs_console_dialog | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_agentloop_ax_id_stable_across_mutation__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_agentloop_ax_role_name_ids__pp | webfold | 1 | pass |  |  |
| L1 | l1.playwright | v3_pw_eval_input_value | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | v3_pw_cal_counter_clicks | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_app_add_single_item__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.playwright | v3_pw_cal_form_checksum | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_app_cart_persists_reload__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_app_cart_total_two_items__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_app_checkout_receipt__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_app_locked_without_login__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_app_full_flow_aggregate__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_app_filter_narrows__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_app_login_greets__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_app_filter_then_add__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_computed_style_breadth__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_cs_eval_context_persists__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_cs_fresh_page_no_stale_globals__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_cs_ready_state_complete__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_cs_second_page_independent_nav__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_cs_session_survives_three_pages__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_app_logout_locks__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_cs_ua_surface__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_cs_url_surface__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_dl_download_checksum__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_dlg_alert_message__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_dlg_confirm_accept__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_dlg_confirm_dismiss__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_dlg_prompt_text__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_dlg_sequence_two_dialogs__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_dyn_counter_clicks__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_dyn_paging_final__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_form_checkbox_check__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_app_qty_accumulates__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_form_checkbox_event__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_app_remove_item__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_form_focus_active_element__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_form_label_click_toggles__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_form_press_enter_handler__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_form_radio_pick__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_form_select_option__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_cs_two_pages_isolated__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_form_fill_readback__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_fr_child_posts_parent__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_fr_child_self_navigation__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_fr_cross_origin_blocked__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_fr_cross_origin_frame_evaluate__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_fr_dynamic_iframe_attach__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_fr_frame_tree_shape__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_form_submit_roundtrip__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_fr_iframe_detach__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_fr_nested_two_levels__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_fr_oopif_attach_read_detach__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_fr_sibling_isolation__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_fr_static_child_read__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_loc_adjacent_sibling__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_loc_class_count__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_loc_attribute_selector_click__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_loc_descendant_scope__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_loc_first_match_semantics__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_loc_iframe_same_origin_read__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_loc_iframe_scope_top_document__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_loc_missing_element_fails_cleanly__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_loc_nth_child_text__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_loc_shadow_closed_hidden__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_loc_shadow_open_pierce__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_multi_tab_collect__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_nav_back_restores__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_nav_cross_page__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_nav_forward_after_back__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_nav_hash_change__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_nav_push_state__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_nav_push_state_back__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_nav_redirect_chain__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_form_textarea_fill__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_nav_reload_title__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_nav_replace_state_collapses_entry__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_nav_slow_document__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_nav_title_read__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_net_abort_subresource_image__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_net_auth_challenge_then_pass__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_form_fill_overwrites__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_net_auth_header_roundtrip__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_net_document_fulfill__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_net_extra_headers_echo__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_net_mock_only_matching__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_net_request_recorded__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_net_route_abort_handled__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_net_route_content_type__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_net_route_mock_json__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_net_route_passthrough__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_net_route_rewrite_status__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_obs_aria_snapshot_structure__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_obs_ax_snapshot_heading__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_obs_ax_snapshot_label__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_obs_box_model_geometry__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_obs_console_error_captured__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_obs_console_log_captured__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_obs_title_url_surface__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_obs_visibility_matrix__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_st_cookie_document_roundtrip__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_st_cookie_survives_reload__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_st_local_roundtrip__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_st_local_shared_same_origin__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_st_local_survives_reload__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_st_session_isolated_new_page__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_st_session_storage_roundtrip__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_st_storage_remove__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_up_upload_filereader__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_locator_textbox_len__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_up_upload_server_checksum__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_wait_attribute_set__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_wait_element_hidden__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_wait_late_item__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_wait_enabled_then_click__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_wait_list_progressive_fill__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_wait_slow_badge__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_wait_spinner_replaced__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | sc_wait_two_phase_settle__pp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | v3_pp_act_click_counter | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | v3_pp_act_check_select | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | v3_pp_act_keyboard_press | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_cal_compute_product | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | v3_pp_cal_counter_clicks | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | v3_pp_cal_frame_token | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | sc_nav_reload_resets_dom__pp | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_cal_mock_api | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_conn_connect_version | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_conn_default_viewport | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_conn_new_page_eval | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_conn_two_pages | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_cookie_roundtrip | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_eval_arithmetic | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_eval_content_html | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_eval_dom_read | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | v3_pp_int_route_abort | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_int_route_fulfill | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_nav_back_forward | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_nav_goto_status | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_nav_reload | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_nav_title_url | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_nav_wait_for_selector | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.puppeteer | v3_pp_obs_ax_snapshot | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_obs_console_dialog | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_agentloop_ax_id_stable_across_mutation__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_agentloop_ax_role_name_ids__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_app_add_single_item__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_app_cart_persists_reload__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_app_cart_total_two_items__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_app_checkout_receipt__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_app_filter_narrows__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_app_filter_then_add__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_app_full_flow_aggregate__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_app_locked_without_login__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_app_login_greets__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_app_logout_locks__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_app_qty_accumulates__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_app_remove_item__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_computed_style_breadth__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_cs_eval_context_persists__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_cs_fresh_page_no_stale_globals__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_cs_ready_state_complete__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_cs_second_page_independent_nav__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_cs_session_survives_three_pages__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_cs_two_pages_isolated__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_cs_ua_surface__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_cs_url_surface__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_dyn_counter_clicks__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_dyn_paging_final__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_form_checkbox_check__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_form_checkbox_event__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_form_fill_overwrites__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_form_fill_readback__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_form_focus_active_element__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_form_label_click_toggles__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_form_press_enter_handler__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_form_radio_pick__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_form_select_option__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_form_submit_roundtrip__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_form_textarea_fill__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_fr_child_posts_parent__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_fr_child_self_navigation__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_fr_cross_origin_blocked__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_fr_dynamic_iframe_attach__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_fr_frame_tree_shape__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_fr_iframe_detach__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_fr_nested_two_levels__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_fr_sibling_isolation__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_fr_static_child_read__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_loc_adjacent_sibling__cri | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_act_fill_form | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_remote_interface | sc_loc_attribute_selector_click__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_loc_class_count__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_loc_descendant_scope__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_loc_first_match_semantics__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_loc_iframe_same_origin_read__cri | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_cal_form_checksum | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_remote_interface | sc_loc_iframe_scope_top_document__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_loc_missing_element_fails_cleanly__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_loc_nth_child_text__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_loc_shadow_closed_hidden__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_loc_shadow_open_pierce__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_locator_textbox_len__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_multi_tab_collect__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_nav_back_restores__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_nav_cross_page__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_nav_forward_after_back__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_nav_hash_change__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_nav_push_state__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_nav_push_state_back__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_nav_reload_resets_dom__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_nav_reload_title__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_nav_replace_state_collapses_entry__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_nav_title_read__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_net_route_passthrough__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_obs_ax_snapshot_heading__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_obs_ax_snapshot_label__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_obs_box_model_geometry__cri | webfold | 1 | pass |  |  |
| L1 | l1.puppeteer | v3_pp_eval_input_value | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_remote_interface | sc_obs_title_url_surface__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_obs_visibility_matrix__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_st_cookie_document_roundtrip__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_st_cookie_survives_reload__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_st_local_roundtrip__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_st_local_shared_same_origin__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_st_local_survives_reload__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_st_session_isolated_new_page__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_st_session_storage_roundtrip__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_st_storage_remove__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_nav_slow_document__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_wait_attribute_set__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_wait_element_hidden__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_wait_enabled_then_click__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_wait_late_item__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_wait_list_progressive_fill__cri | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_wait_slow_badge__cri | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_agentloop_ax_id_stable_across_mutation__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_wait_spinner_replaced__cri | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_agentloop_ax_role_name_ids__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_app_add_single_item__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_app_cart_persists_reload__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_wait_two_phase_settle__cri | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_app_cart_total_two_items__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_app_checkout_receipt__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_app_filter_narrows__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_app_filter_then_add__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_app_full_flow_aggregate__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_app_locked_without_login__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_app_login_greets__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_app_logout_locks__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_app_qty_accumulates__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_app_remove_item__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_computed_style_breadth__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_cs_eval_context_persists__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_cs_fresh_page_no_stale_globals__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_cs_ready_state_complete__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_cs_second_page_independent_nav__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_cs_session_survives_three_pages__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_cs_two_pages_isolated__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_cs_ua_surface__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_cs_url_surface__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_dyn_counter_clicks__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_dyn_paging_final__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_form_checkbox_check__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_form_checkbox_event__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_form_fill_overwrites__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_form_fill_readback__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_form_focus_active_element__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_form_label_click_toggles__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_form_press_enter_handler__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_form_radio_pick__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_form_select_option__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_form_submit_roundtrip__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_form_textarea_fill__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_fr_child_posts_parent__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_fr_child_self_navigation__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_fr_cross_origin_blocked__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_fr_dynamic_iframe_attach__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_fr_frame_tree_shape__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_fr_iframe_detach__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_fr_nested_two_levels__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_fr_sibling_isolation__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_fr_static_child_read__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_loc_adjacent_sibling__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_loc_attribute_selector_click__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_loc_class_count__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_loc_descendant_scope__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_loc_first_match_semantics__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_loc_iframe_same_origin_read__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_loc_iframe_scope_top_document__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_loc_missing_element_fails_cleanly__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_loc_nth_child_text__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_loc_shadow_closed_hidden__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_loc_shadow_open_pierce__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_locator_textbox_len__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_multi_tab_collect__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_nav_back_restores__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_nav_cross_page__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_nav_forward_after_back__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_nav_hash_change__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_nav_push_state__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_nav_push_state_back__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_nav_reload_resets_dom__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_nav_reload_title__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_nav_replace_state_collapses_entry__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_nav_title_read__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_net_route_passthrough__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_obs_ax_snapshot_heading__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_obs_ax_snapshot_label__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_obs_box_model_geometry__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_obs_title_url_surface__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_obs_visibility_matrix__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_st_cookie_document_roundtrip__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_nav_slow_document__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_st_cookie_survives_reload__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_st_local_roundtrip__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.chrome_remote_interface | sc_nav_redirect_chain__cri | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_st_local_shared_same_origin__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_st_local_survives_reload__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_st_session_isolated_new_page__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_st_session_storage_roundtrip__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_st_storage_remove__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_wait_attribute_set__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_wait_element_hidden__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_wait_enabled_then_click__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_wait_late_item__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_wait_list_progressive_fill__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_wait_slow_badge__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_agentloop_ax_id_stable_across_mutation__pyd | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_wait_spinner_replaced__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_agentloop_ax_role_name_ids__pyd | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_wait_two_phase_settle__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_app_add_single_item__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_app_cart_persists_reload__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_app_cart_total_two_items__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_app_checkout_receipt__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_app_filter_narrows__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_app_full_flow_aggregate__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_app_locked_without_login__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_app_filter_then_add__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_app_login_greets__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_app_logout_locks__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_app_qty_accumulates__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_computed_style_breadth__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_cs_eval_context_persists__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_app_remove_item__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_cs_fresh_page_no_stale_globals__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_cs_ready_state_complete__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_cs_second_page_independent_nav__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_cs_session_survives_three_pages__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_cs_ua_surface__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_cs_two_pages_isolated__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_cs_url_surface__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_dyn_counter_clicks__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_dyn_paging_final__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_form_checkbox_check__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_form_checkbox_event__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_form_fill_overwrites__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_form_focus_active_element__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_form_fill_readback__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_form_label_click_toggles__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_form_press_enter_handler__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_form_radio_pick__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_form_select_option__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_form_submit_roundtrip__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_form_textarea_fill__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_fr_child_posts_parent__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_fr_child_self_navigation__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_fr_cross_origin_blocked__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_fr_dynamic_iframe_attach__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_fr_frame_tree_shape__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_fr_iframe_detach__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_fr_nested_two_levels__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_fr_sibling_isolation__pyd | webfold | 1 | pass |  |  |
| L1 | l1.cdp_use | sc_nav_redirect_chain__cdpu | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_fr_static_child_read__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_loc_adjacent_sibling__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_loc_attribute_selector_click__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_loc_class_count__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_loc_descendant_scope__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_loc_first_match_semantics__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_loc_iframe_same_origin_read__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_loc_iframe_scope_top_document__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_loc_missing_element_fails_cleanly__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_loc_nth_child_text__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_loc_shadow_closed_hidden__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_loc_shadow_open_pierce__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_multi_tab_collect__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_locator_textbox_len__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_nav_back_restores__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_nav_cross_page__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_nav_forward_after_back__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_nav_hash_change__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_nav_push_state__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_nav_push_state_back__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_nav_redirect_chain__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_nav_reload_title__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_nav_replace_state_collapses_entry__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_nav_reload_resets_dom__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_nav_title_read__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_net_route_passthrough__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_obs_ax_snapshot_heading__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_obs_ax_snapshot_label__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_obs_box_model_geometry__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_obs_title_url_surface__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_obs_visibility_matrix__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_st_cookie_document_roundtrip__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_st_cookie_survives_reload__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_st_local_roundtrip__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_st_local_shared_same_origin__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_st_local_survives_reload__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_st_session_isolated_new_page__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_nav_slow_document__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_st_storage_remove__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_st_session_storage_roundtrip__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_wait_attribute_set__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_wait_element_hidden__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_wait_late_item__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_wait_enabled_then_click__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_wait_slow_badge__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_wait_list_progressive_fill__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_wait_spinner_replaced__pyd | webfold | 1 | pass |  |  |
| L1 | l1.pydoll | sc_wait_two_phase_settle__pyd | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_agentloop_ax_id_stable_across_mutation__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_agentloop_ax_role_name_ids__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_app_add_single_item__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_app_cart_persists_reload__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_app_cart_total_two_items__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_app_checkout_receipt__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_app_filter_narrows__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_app_filter_then_add__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_app_full_flow_aggregate__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_app_locked_without_login__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_app_login_greets__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_app_logout_locks__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_app_qty_accumulates__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_app_remove_item__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_computed_style_breadth__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_cs_eval_context_persists__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_cs_ready_state_complete__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_cs_fresh_page_no_stale_globals__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_cs_second_page_independent_nav__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_cs_session_survives_three_pages__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_cs_two_pages_isolated__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_cs_ua_surface__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_cs_url_surface__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_dyn_counter_clicks__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_form_checkbox_check__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_dyn_paging_final__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_form_checkbox_event__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_form_fill_overwrites__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_form_fill_readback__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_form_focus_active_element__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_form_label_click_toggles__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_form_press_enter_handler__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_form_select_option__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_form_radio_pick__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_form_submit_roundtrip__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_form_textarea_fill__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_fr_child_self_navigation__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_fr_child_posts_parent__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_fr_cross_origin_blocked__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_fr_dynamic_iframe_attach__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_fr_frame_tree_shape__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_fr_iframe_detach__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_fr_nested_two_levels__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_fr_sibling_isolation__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_fr_static_child_read__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_loc_adjacent_sibling__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_loc_attribute_selector_click__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_loc_descendant_scope__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_loc_class_count__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_loc_first_match_semantics__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_loc_iframe_same_origin_read__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_loc_iframe_scope_top_document__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_loc_missing_element_fails_cleanly__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_loc_nth_child_text__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_loc_shadow_closed_hidden__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_loc_shadow_open_pierce__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_locator_textbox_len__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_multi_tab_collect__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_nav_back_restores__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_nav_cross_page__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_nav_forward_after_back__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_nav_hash_change__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_nav_push_state__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_nav_push_state_back__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_nav_reload_resets_dom__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_nav_reload_title__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_nav_replace_state_collapses_entry__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_nav_title_read__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_net_route_passthrough__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_obs_ax_snapshot_heading__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_obs_ax_snapshot_label__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_obs_box_model_geometry__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_nav_slow_document__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_obs_title_url_surface__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_obs_visibility_matrix__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_st_cookie_document_roundtrip__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_st_cookie_survives_reload__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_st_local_roundtrip__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_st_local_shared_same_origin__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_st_local_survives_reload__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_st_session_isolated_new_page__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_st_session_storage_roundtrip__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_st_storage_remove__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_wait_attribute_set__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_wait_element_hidden__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_wait_enabled_then_click__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_wait_late_item__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_wait_slow_badge__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_wait_list_progressive_fill__sh | webfold | 1 | pass |  |  |
| L1 | l1.chrome_devtools_mcp | sc_agentloop_ax_id_stable_across_mutation__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.stagehand | sc_wait_spinner_replaced__sh | webfold | 1 | pass |  |  |
| L1 | l1.stagehand | sc_wait_two_phase_settle__sh | webfold | 1 | pass |  |  |
| L1 | l1.chrome_devtools_mcp | sc_app_add_single_item__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_app_cart_persists_reload__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_app_cart_total_two_items__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_app_checkout_receipt__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_app_filter_narrows__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_app_filter_then_add__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.stagehand | sc_nav_redirect_chain__sh | webfold | 1 | pass |  |  |
| L1 | l1.chrome_devtools_mcp | sc_app_full_flow_aggregate__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_app_login_greets__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_app_locked_without_login__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_app_logout_locks__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_app_qty_accumulates__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_app_remove_item__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_cs_eval_context_persists__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_cs_fresh_page_no_stale_globals__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_cs_ready_state_complete__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_cs_second_page_independent_nav__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_cs_session_survives_three_pages__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_cs_two_pages_isolated__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_cs_ua_surface__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_cs_url_surface__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_dyn_counter_clicks__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_form_checkbox_check__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_dyn_paging_final__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_form_checkbox_event__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_form_fill_overwrites__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_form_fill_readback__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_form_focus_active_element__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_form_radio_pick__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_form_press_enter_handler__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_form_submit_roundtrip__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_form_select_option__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_form_textarea_fill__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_fr_child_posts_parent__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_fr_cross_origin_blocked__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_fr_child_self_navigation__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_fr_dynamic_iframe_attach__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_fr_frame_tree_shape__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_fr_nested_two_levels__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_fr_iframe_detach__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_fr_static_child_read__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_fr_sibling_isolation__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_loc_attribute_selector_click__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_loc_adjacent_sibling__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_loc_descendant_scope__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_loc_class_count__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_loc_first_match_semantics__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_loc_iframe_scope_top_document__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_loc_missing_element_fails_cleanly__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_loc_iframe_same_origin_read__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_loc_shadow_open_pierce__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_loc_nth_child_text__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_loc_shadow_closed_hidden__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_locator_textbox_len__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_multi_tab_collect__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_nav_back_restores__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_nav_cross_page__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_nav_forward_after_back__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_nav_push_state__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_nav_hash_change__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_nav_redirect_chain__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_nav_push_state_back__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_nav_reload_resets_dom__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_nav_reload_title__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_nav_replace_state_collapses_entry__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_nav_slow_document__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_nav_title_read__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_net_route_passthrough__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_obs_aria_snapshot_structure__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_obs_ax_snapshot_heading__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_obs_box_model_geometry__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_obs_ax_snapshot_label__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_obs_title_url_surface__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_st_cookie_survives_reload__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_obs_visibility_matrix__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_st_cookie_document_roundtrip__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_st_local_roundtrip__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_st_session_isolated_new_page__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_st_local_shared_same_origin__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_st_local_survives_reload__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_st_session_storage_roundtrip__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_st_storage_remove__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_wait_element_hidden__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_wait_attribute_set__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_wait_enabled_then_click__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_wait_late_item__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chrome_devtools_mcp | sc_wait_list_progressive_fill__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromedp | sc_agentloop_ax_id_stable_across_mutation__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_agentloop_ax_role_name_ids__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chrome_devtools_mcp | sc_wait_slow_badge__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromedp | sc_app_add_single_item__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_app_cart_persists_reload__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_app_cart_total_two_items__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chrome_devtools_mcp | sc_wait_spinner_replaced__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromedp | sc_app_checkout_receipt__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_app_filter_narrows__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_app_locked_without_login__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_app_full_flow_aggregate__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_app_filter_then_add__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chrome_devtools_mcp | sc_wait_two_phase_settle__mcp | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromedp | sc_app_logout_locks__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_app_login_greets__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_computed_style_breadth__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_app_qty_accumulates__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_cs_eval_context_persists__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_app_remove_item__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_cs_fresh_page_no_stale_globals__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_cs_ready_state_complete__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_cs_second_page_independent_nav__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_cs_ua_surface__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_cs_two_pages_isolated__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_cs_session_survives_three_pages__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_cs_url_surface__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_dyn_paging_final__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_form_checkbox_event__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_dyn_counter_clicks__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_form_checkbox_check__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_form_focus_active_element__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_form_label_click_toggles__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_form_fill_overwrites__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_form_fill_readback__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_form_press_enter_handler__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_form_radio_pick__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_form_select_option__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_fr_child_posts_parent__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_fr_child_self_navigation__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_form_textarea_fill__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_form_submit_roundtrip__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_fr_cross_origin_blocked__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_fr_dynamic_iframe_attach__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_fr_frame_tree_shape__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_fr_iframe_detach__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_fr_sibling_isolation__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_fr_nested_two_levels__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_fr_static_child_read__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_loc_adjacent_sibling__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_loc_class_count__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_loc_attribute_selector_click__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_loc_descendant_scope__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_loc_iframe_same_origin_read__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_loc_first_match_semantics__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_loc_iframe_scope_top_document__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_loc_shadow_closed_hidden__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_loc_shadow_open_pierce__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_loc_nth_child_text__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_multi_tab_collect__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_nav_back_restores__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_locator_textbox_len__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_nav_cross_page__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_nav_hash_change__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_nav_push_state__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_nav_forward_after_back__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_nav_push_state_back__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_nav_reload_title__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_nav_reload_resets_dom__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_nav_replace_state_collapses_entry__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_nav_title_read__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_net_route_passthrough__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_obs_ax_snapshot_heading__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_obs_ax_snapshot_label__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_obs_box_model_geometry__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_obs_title_url_surface__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_obs_visibility_matrix__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_st_cookie_document_roundtrip__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_st_cookie_survives_reload__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_st_local_roundtrip__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_st_local_shared_same_origin__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_st_local_survives_reload__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_st_session_isolated_new_page__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_st_session_storage_roundtrip__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_st_storage_remove__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_wait_attribute_set__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_wait_element_hidden__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_wait_enabled_then_click__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_nav_slow_document__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_wait_late_item__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_wait_list_progressive_fill__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_wait_slow_badge__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_wait_spinner_replaced__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_agentloop_ax_id_stable_across_mutation__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_agentloop_ax_role_name_ids__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_app_add_single_item__rod | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_wait_two_phase_settle__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_app_cart_total_two_items__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_app_checkout_receipt__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_app_filter_narrows__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_app_filter_then_add__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_app_full_flow_aggregate__rod | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_loc_missing_element_fails_cleanly__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_app_login_greets__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_app_logout_locks__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_app_qty_accumulates__rod | webfold | 1 | pass |  |  |
| L1 | l1.chromedp | sc_nav_redirect_chain__chromedp | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_computed_style_breadth__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_cs_eval_context_persists__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_app_remove_item__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_cs_fresh_page_no_stale_globals__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_cs_ready_state_complete__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_cs_second_page_independent_nav__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_cs_session_survives_three_pages__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_cs_ua_surface__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_cs_two_pages_isolated__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_cs_url_surface__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_dyn_paging_final__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_dyn_counter_clicks__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_form_checkbox_check__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_form_checkbox_event__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_form_fill_readback__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_form_fill_overwrites__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_form_focus_active_element__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_form_label_click_toggles__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_form_press_enter_handler__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_form_select_option__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_form_radio_pick__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_form_textarea_fill__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_form_submit_roundtrip__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_fr_child_posts_parent__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_fr_child_self_navigation__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_fr_cross_origin_blocked__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_fr_dynamic_iframe_attach__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_fr_frame_tree_shape__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_fr_iframe_detach__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_fr_nested_two_levels__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_fr_sibling_isolation__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_fr_static_child_read__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_loc_adjacent_sibling__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_loc_class_count__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_loc_attribute_selector_click__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_loc_descendant_scope__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_loc_iframe_same_origin_read__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_loc_first_match_semantics__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_loc_iframe_scope_top_document__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_loc_missing_element_fails_cleanly__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_loc_shadow_closed_hidden__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_loc_nth_child_text__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_loc_shadow_open_pierce__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_locator_textbox_len__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_multi_tab_collect__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_nav_back_restores__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_nav_cross_page__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_nav_hash_change__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_nav_forward_after_back__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_nav_push_state__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_nav_push_state_back__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_nav_reload_resets_dom__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_nav_reload_title__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_nav_replace_state_collapses_entry__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_nav_slow_document__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_nav_title_read__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_net_route_passthrough__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_obs_ax_snapshot_heading__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_obs_ax_snapshot_label__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_obs_box_model_geometry__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_obs_title_url_surface__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_obs_visibility_matrix__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_st_cookie_document_roundtrip__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_st_cookie_survives_reload__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_st_local_roundtrip__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_st_local_shared_same_origin__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_st_local_survives_reload__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_st_session_isolated_new_page__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_st_session_storage_roundtrip__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_st_storage_remove__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_wait_attribute_set__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_app_cart_persists_reload__rod | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.rod | sc_wait_element_hidden__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_wait_late_item__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_wait_enabled_then_click__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_app_locked_without_login__rod | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.rod | sc_wait_slow_badge__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_wait_list_progressive_fill__rod | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_agentloop_ax_id_stable_across_mutation__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_agentloop_ax_role_name_ids__oxide | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_wait_spinner_replaced__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_wait_two_phase_settle__rod | webfold | 1 | pass |  |  |
| L1 | l1.rod | sc_nav_redirect_chain__rod | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_app_add_single_item__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_app_cart_persists_reload__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_app_cart_total_two_items__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_app_checkout_receipt__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_app_locked_without_login__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_app_login_greets__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_app_filter_narrows__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_app_logout_locks__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_app_filter_then_add__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_computed_style_breadth__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_cs_eval_context_persists__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_cs_fresh_page_no_stale_globals__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_cs_ready_state_complete__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_cs_second_page_independent_nav__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_cs_session_survives_three_pages__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_cs_two_pages_isolated__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_cs_ua_surface__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_cs_url_surface__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_dyn_counter_clicks__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_app_full_flow_aggregate__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_form_checkbox_check__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_form_checkbox_event__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_form_fill_overwrites__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_form_fill_readback__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_form_focus_active_element__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_form_label_click_toggles__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_form_press_enter_handler__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_form_radio_pick__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_form_select_option__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_form_submit_roundtrip__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_form_textarea_fill__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_fr_child_posts_parent__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_fr_child_self_navigation__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_fr_cross_origin_blocked__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_fr_dynamic_iframe_attach__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_fr_frame_tree_shape__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_fr_iframe_detach__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_fr_nested_two_levels__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_fr_sibling_isolation__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_fr_static_child_read__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_loc_adjacent_sibling__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_loc_attribute_selector_click__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_loc_class_count__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_loc_descendant_scope__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_loc_first_match_semantics__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_loc_iframe_same_origin_read__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_loc_iframe_scope_top_document__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_loc_missing_element_fails_cleanly__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_loc_nth_child_text__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_loc_shadow_closed_hidden__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_loc_shadow_open_pierce__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_locator_textbox_len__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_multi_tab_collect__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_nav_back_restores__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_nav_cross_page__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_nav_forward_after_back__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_nav_hash_change__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_nav_push_state__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_nav_push_state_back__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_dyn_paging_final__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_nav_reload_resets_dom__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_nav_reload_title__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_nav_replace_state_collapses_entry__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_nav_redirect_chain__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_nav_title_read__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_nav_slow_document__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_obs_ax_snapshot_heading__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_obs_ax_snapshot_label__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_obs_box_model_geometry__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_obs_title_url_surface__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_obs_visibility_matrix__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_st_cookie_document_roundtrip__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_st_cookie_survives_reload__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_st_local_roundtrip__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_st_local_shared_same_origin__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_st_local_survives_reload__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_st_session_isolated_new_page__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_st_session_storage_roundtrip__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_st_storage_remove__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_wait_attribute_set__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_wait_element_hidden__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_wait_enabled_then_click__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.chromiumoxide | sc_wait_late_item__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_wait_list_progressive_fill__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_wait_slow_badge__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_wait_spinner_replaced__oxide | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_wait_two_phase_settle__oxide | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_agentloop_ax_id_stable_across_mutation__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_agentloop_ax_role_name_ids__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_app_add_single_item__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_app_cart_persists_reload__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_app_cart_total_two_items__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_app_checkout_receipt__fr | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_app_qty_accumulates__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.ferrum | sc_app_filter_narrows__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_app_filter_then_add__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_app_locked_without_login__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_app_full_flow_aggregate__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_app_login_greets__fr | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_net_route_passthrough__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.ferrum | sc_app_logout_locks__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_computed_style_breadth__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_app_qty_accumulates__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_cs_eval_context_persists__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_app_remove_item__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_cs_fresh_page_no_stale_globals__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_cs_ready_state_complete__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_cs_second_page_independent_nav__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_cs_session_survives_three_pages__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_cs_two_pages_isolated__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_cs_ua_surface__fr | webfold | 1 | pass |  |  |
| L1 | l1.chromiumoxide | sc_app_remove_item__oxide | webfold | 1 | fail | cdp_semantic |  |
| L1 | l1.ferrum | sc_cs_url_surface__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_form_checkbox_check__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_form_checkbox_event__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_dyn_counter_clicks__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_dyn_paging_final__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_form_fill_overwrites__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_form_fill_readback__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_form_focus_active_element__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_form_label_click_toggles__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_form_press_enter_handler__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_form_select_option__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_form_radio_pick__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_form_submit_roundtrip__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_form_textarea_fill__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_fr_child_posts_parent__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_fr_child_self_navigation__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_fr_cross_origin_blocked__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_fr_dynamic_iframe_attach__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_fr_frame_tree_shape__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_fr_iframe_detach__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_fr_nested_two_levels__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_fr_sibling_isolation__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_fr_static_child_read__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_loc_adjacent_sibling__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_loc_class_count__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_loc_descendant_scope__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_loc_attribute_selector_click__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_loc_iframe_same_origin_read__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_loc_iframe_scope_top_document__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_loc_missing_element_fails_cleanly__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_loc_first_match_semantics__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_loc_nth_child_text__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_loc_shadow_closed_hidden__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_loc_shadow_open_pierce__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_locator_textbox_len__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_multi_tab_collect__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_nav_back_restores__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_nav_forward_after_back__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_nav_cross_page__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_nav_hash_change__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_nav_push_state__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_nav_push_state_back__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_nav_reload_resets_dom__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_nav_reload_title__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_nav_replace_state_collapses_entry__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_nav_title_read__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_net_route_passthrough__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_obs_ax_snapshot_heading__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_obs_ax_snapshot_label__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_obs_box_model_geometry__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_obs_title_url_surface__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_obs_visibility_matrix__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_st_cookie_document_roundtrip__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_st_cookie_survives_reload__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_st_local_roundtrip__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_st_local_shared_same_origin__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_nav_slow_document__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_st_local_survives_reload__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_st_session_isolated_new_page__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_st_session_storage_roundtrip__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_st_storage_remove__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_wait_attribute_set__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_wait_element_hidden__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_wait_enabled_then_click__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_wait_late_item__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_wait_list_progressive_fill__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_wait_slow_badge__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_wait_spinner_replaced__fr | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_wait_two_phase_settle__fr | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_app_add_single_item__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_app_cart_total_two_items__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_app_checkout_receipt__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_app_filter_narrows__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_app_filter_then_add__ab | webfold | 1 | pass |  |  |
| L1 | l1.ferrum | sc_nav_redirect_chain__fr | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_app_full_flow_aggregate__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_app_login_greets__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_app_logout_locks__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_app_qty_accumulates__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_cs_eval_context_persists__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_app_remove_item__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_cs_ready_state_complete__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_cs_fresh_page_no_stale_globals__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_cs_second_page_independent_nav__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_cs_session_survives_three_pages__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_cs_two_pages_isolated__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_cs_ua_surface__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_app_cart_persists_reload__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_cs_url_surface__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_dyn_counter_clicks__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_dyn_paging_final__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_form_checkbox_check__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_form_checkbox_event__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_form_fill_overwrites__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_form_fill_readback__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_form_focus_active_element__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_form_label_click_toggles__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_form_press_enter_handler__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_app_locked_without_login__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_form_radio_pick__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_form_select_option__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_form_submit_roundtrip__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_form_textarea_fill__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_fr_child_posts_parent__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_fr_child_self_navigation__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_fr_cross_origin_blocked__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_fr_dynamic_iframe_attach__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_fr_frame_tree_shape__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_fr_iframe_detach__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_fr_nested_two_levels__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_fr_sibling_isolation__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_loc_adjacent_sibling__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_fr_static_child_read__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_loc_class_count__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_loc_descendant_scope__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_loc_attribute_selector_click__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_loc_first_match_semantics__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_loc_iframe_same_origin_read__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_loc_iframe_scope_top_document__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_loc_missing_element_fails_cleanly__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_loc_nth_child_text__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_loc_shadow_closed_hidden__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_loc_shadow_open_pierce__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_locator_textbox_len__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_multi_tab_collect__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_nav_cross_page__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_nav_hash_change__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_nav_back_restores__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_nav_push_state__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_nav_forward_after_back__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_nav_push_state_back__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_nav_replace_state_collapses_entry__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_nav_slow_document__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_nav_title_read__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_net_route_passthrough__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_obs_aria_snapshot_structure__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_nav_redirect_chain__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_obs_ax_snapshot_heading__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_obs_ax_snapshot_label__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_obs_box_model_geometry__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_obs_title_url_surface__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_obs_visibility_matrix__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_nav_reload_resets_dom__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_st_cookie_document_roundtrip__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_nav_reload_title__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_st_local_roundtrip__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_st_local_shared_same_origin__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_st_session_storage_roundtrip__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_st_storage_remove__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_wait_attribute_set__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_wait_element_hidden__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_wait_enabled_then_click__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_wait_late_item__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_wait_list_progressive_fill__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_wait_slow_badge__ab | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_wait_spinner_replaced__ab | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_app_add_single_item__se | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_wait_two_phase_settle__ab | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_app_cart_persists_reload__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_app_cart_total_two_items__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_app_checkout_receipt__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_app_filter_narrows__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_app_filter_then_add__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_app_full_flow_aggregate__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_app_locked_without_login__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_app_login_greets__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_app_logout_locks__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_app_qty_accumulates__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_app_remove_item__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_cs_eval_context_persists__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_cs_ready_state_complete__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_cs_fresh_page_no_stale_globals__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_cs_second_page_independent_nav__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_cs_session_survives_three_pages__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_cs_ua_surface__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_cs_two_pages_isolated__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_cs_url_surface__se | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_st_cookie_survives_reload__ab | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_dyn_counter_clicks__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_dyn_paging_final__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_form_checkbox_check__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_form_checkbox_event__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_form_fill_overwrites__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_form_focus_active_element__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_form_fill_readback__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_form_label_click_toggles__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_form_press_enter_handler__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_form_radio_pick__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_form_select_option__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_form_submit_roundtrip__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_form_textarea_fill__se | webfold | 1 | pass |  |  |
| L1 | l1.agent_browser_scenarios | sc_st_local_survives_reload__ab | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_fr_child_posts_parent__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_fr_child_self_navigation__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_fr_cross_origin_blocked__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_fr_dynamic_iframe_attach__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_fr_frame_tree_shape__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_fr_iframe_detach__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_fr_nested_two_levels__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_fr_sibling_isolation__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_fr_static_child_read__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_loc_adjacent_sibling__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_loc_class_count__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_loc_attribute_selector_click__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_loc_descendant_scope__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_loc_iframe_same_origin_read__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_loc_first_match_semantics__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_loc_iframe_scope_top_document__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_loc_missing_element_fails_cleanly__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_loc_nth_child_text__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_loc_shadow_open_pierce__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_loc_shadow_closed_hidden__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_locator_textbox_len__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_multi_tab_collect__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_nav_cross_page__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_nav_back_restores__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_nav_forward_after_back__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_nav_push_state__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_nav_hash_change__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_nav_push_state_back__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_nav_replace_state_collapses_entry__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_nav_reload_title__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_nav_reload_resets_dom__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_nav_title_read__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_net_route_passthrough__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_obs_box_model_geometry__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_obs_title_url_surface__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_obs_visibility_matrix__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_st_cookie_document_roundtrip__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_st_cookie_survives_reload__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_st_local_roundtrip__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_st_local_shared_same_origin__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_st_local_survives_reload__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_st_session_isolated_new_page__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_st_session_storage_roundtrip__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_st_storage_remove__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_nav_slow_document__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_wait_attribute_set__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_wait_element_hidden__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_wait_enabled_then_click__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_wait_late_item__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_wait_list_progressive_fill__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_wait_slow_badge__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_wait_spinner_replaced__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_wait_two_phase_settle__se | webfold | 1 | pass |  |  |
| L1 | l1.selenium | sc_nav_redirect_chain__se | webfold | 1 | pass |  |  |

## L2 semantic correctness (capability-level)

- map: `config/l2_semantic_capabilities.json` sha12=`6ba3ab247d1f`
- score unit: `semantic_capability_attempt`
- aggregation: A capability-attempt passes only when every semantic_probe assigned to the capability passes. Each complete capability contributes one unit; driver_cross_check and diagnostic probes never add denominator units.

| engine | capability attempts | passed | pass rate | scored attempts | scored passed | scored rate | missing |
|---|---:|---:|---:|---:|---:|---:|---:|
| webfold | 64 | 56 | 87.50% | 0 | 0 | 0.00% | 0 |

### Capability inventory and verdicts

| capability | category | observable | semantic probes | cross-checks | diagnostics | complete selection | engine verdicts |
|---|---|---|---:|---:|---:|---|---|
| `web.animations` | animations | dom_state | 0 | 0 | 1 | False |  |
| `web.clipboard` | clipboard | dom_state | 0 | 0 | 1 | False |  |
| `web.components.custom_elements` | components | dom_state | 1 | 0 | 1 | True | webfold=1/1 |
| `web.crypto.aes_gcm` | crypto | dom_state | 1 | 0 | 0 | True | webfold=0/1 |
| `web.crypto.digest` | crypto | dom_state | 6 | 0 | 0 | True | webfold=0/1 |
| `web.crypto.get_random_values` | crypto | dom_state | 1 | 0 | 0 | True | webfold=0/1 |
| `web.crypto.hmac` | crypto | dom_state | 2 | 0 | 0 | True | webfold=0/1 |
| `web.crypto.random_uuid` | crypto | dom_state | 1 | 0 | 1 | True | webfold=1/1 |
| `web.css.cascade_specificity` | css | dom_state | 1 | 0 | 0 | True | webfold=1/1 |
| `web.css.computed_style_cascade` | css | dom_state | 7 | 0 | 0 | True | webfold=1/1 |
| `web.css.constructable_stylesheets` | css | dom_state | 4 | 0 | 0 | True | webfold=1/1 |
| `web.css.cssom_rules` | css | dom_state | 1 | 0 | 1 | True | webfold=1/1 |
| `web.css.custom_properties` | css | dom_state | 3 | 0 | 0 | True | webfold=1/1 |
| `web.css.generated_content` | css | dom_state | 2 | 0 | 1 | True | webfold=1/1 |
| `web.css.selector.attribute_case` | css | dom_state | 1 | 0 | 1 | True | webfold=1/1 |
| `web.css.selector.checked_state` | css | dom_state | 1 | 0 | 1 | True | webfold=1/1 |
| `web.css.selector.focus_within` | css | dom_state | 1 | 0 | 0 | True | webfold=1/1 |
| `web.css.selector.has` | css | dom_state | 8 | 0 | 2 | True | webfold=1/1 |
| `web.css.selector.is_where_specificity` | css | dom_state | 3 | 0 | 1 | True | webfold=1/1 |
| `web.css.selector.nth_of` | css | dom_state | 4 | 0 | 0 | True | webfold=1/1 |
| `web.css.selector.scope` | css | dom_state | 1 | 0 | 1 | True | webfold=1/1 |
| `web.css.supports` | css | dom_state | 0 | 0 | 1 | False |  |
| `web.css.target_state` | css | dom_state | 4 | 0 | 0 | True | webfold=1/1 |
| `web.css.typed_custom_properties` | css | dom_state | 3 | 0 | 1 | True | webfold=1/1 |
| `web.css.typed_om` | css | dom_state | 0 | 0 | 1 | False |  |
| `web.dom.abort_signal` | dom | dom_state | 1 | 0 | 0 | True | webfold=1/1 |
| `web.dom.adopt_node` | dom | dom_state | 1 | 0 | 0 | True | webfold=1/1 |
| `web.dom.clone_node` | dom | dom_state | 1 | 0 | 0 | True | webfold=1/1 |
| `web.dom.event_dispatch` | dom | dom_state | 2 | 0 | 0 | True | webfold=1/1 |
| `web.dom.layout_geometry` | dom | dom_state | 0 | 0 | 3 | False |  |
| `web.dom.mutation_observer` | dom | dom_state | 3 | 0 | 0 | True | webfold=1/1 |
| `web.dom.parser` | dom | dom_state | 2 | 0 | 1 | True | webfold=1/1 |
| `web.dom.ranges` | dom | dom_state | 3 | 0 | 1 | True | webfold=1/1 |
| `web.dom.rendered_text_extraction` | dom | dom_state | 1 | 0 | 2 | True | webfold=1/1 |
| `web.dom.shadow_root` | dom | dom_state | 1 | 0 | 0 | True | webfold=1/1 |
| `web.dom.structured_clone` | dom | dom_state | 1 | 0 | 1 | True | webfold=1/1 |
| `web.dom.templates` | dom | dom_state | 2 | 0 | 1 | True | webfold=1/1 |
| `web.dom.traversal` | dom | dom_state | 3 | 0 | 1 | True | webfold=1/1 |
| `web.dom.visibility` | dom | dom_state | 0 | 0 | 1 | False |  |
| `web.encoding.decode` | encoding | dom_state | 4 | 0 | 0 | True | webfold=1/1 |
| `web.encoding.encode` | encoding | dom_state | 5 | 0 | 1 | True | webfold=1/1 |
| `web.encoding.streaming_decode` | encoding | dom_state | 1 | 0 | 0 | True | webfold=1/1 |
| `web.html.dialog` | html | dom_state | 1 | 0 | 1 | True | webfold=1/1 |
| `web.intl.duration_format` | intl | dom_state | 1 | 0 | 1 | True | webfold=1/1 |
| `web.intl.number_format` | intl | dom_state | 1 | 0 | 1 | True | webfold=1/1 |
| `web.intl.segmenter` | intl | dom_state | 1 | 0 | 1 | True | webfold=1/1 |
| `web.media.match_media` | media | dom_state | 1 | 0 | 1 | True | webfold=1/1 |
| `web.observer.intersection` | observer | dom_state | 1 | 0 | 1 | True | webfold=1/1 |
| `web.storage.cache_api` | storage | storage_state | 0 | 0 | 1 | False |  |
| `web.storage.cookies` | storage | storage_state | 3 | 0 | 1 | True | webfold=1/1 |
| `web.storage.indexeddb.bulk_read` | storage | storage_state | 4 | 0 | 0 | True | webfold=1/1 |
| `web.storage.indexeddb.cursor` | storage | storage_state | 4 | 0 | 0 | True | webfold=1/1 |
| `web.storage.indexeddb.index_query` | storage | storage_state | 4 | 0 | 0 | True | webfold=1/1 |
| `web.storage.indexeddb.key_paths` | storage | storage_state | 2 | 0 | 0 | True | webfold=1/1 |
| `web.storage.indexeddb.key_ranges` | storage | storage_state | 3 | 0 | 0 | True | webfold=1/1 |
| `web.storage.indexeddb.object_store` | storage | storage_state | 3 | 0 | 0 | True | webfold=0/1 |
| `web.storage.indexeddb.structured_clone` | storage | storage_state | 1 | 0 | 0 | True | webfold=1/1 |
| `web.storage.indexeddb.transactions` | storage | storage_state | 2 | 0 | 0 | True | webfold=1/1 |
| `web.storage.indexeddb.upgrade` | storage | storage_state | 2 | 0 | 0 | True | webfold=1/1 |
| `web.storage.local_storage` | storage | storage_state | 6 | 0 | 1 | True | webfold=1/1 |
| `web.storage.session_storage` | storage | storage_state | 2 | 0 | 1 | True | webfold=1/1 |
| `web.storage.storage_event` | storage | storage_state | 1 | 0 | 0 | True | webfold=1/1 |
| `web.url.idn` | url | dom_state | 1 | 0 | 0 | True | webfold=1/1 |
| `web.url.parser_normalization` | url | dom_state | 4 | 0 | 0 | True | webfold=1/1 |
| `web.url.percent_encoding` | url | dom_state | 1 | 0 | 0 | True | webfold=1/1 |
| `web.url.port_normalization` | url | dom_state | 1 | 0 | 0 | True | webfold=1/1 |
| `web.url.relative_resolution` | url | dom_state | 3 | 0 | 0 | True | webfold=1/1 |
| `web.url.search_params` | url | dom_state | 4 | 0 | 0 | True | webfold=1/1 |
| `web.view_transitions` | view_transitions | dom_state | 0 | 0 | 1 | False |  |
| `workflow.authenticated_filter` | workflow | workflow_result | 1 | 1 | 0 | True | webfold=0/1 |
| `workflow.filtered_aggregate` | workflow | workflow_result | 1 | 1 | 0 | True | webfold=0/1 |
| `workflow.paginated_cart` | workflow | workflow_result | 1 | 1 | 0 | True | webfold=0/1 |

## L2 representative driver cross-checks (not semantic-score units)

| layer | subset | task | engine | attempt | status | failure.class | failure.origin |
|---|---|---|---|---:|---|---|---|
| L2 | l2.puppeteer | v3_pp_flow_login_filter | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.puppeteer | v3_pp_flow_records_stat | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.puppeteer | v3_pp_flow_shop_cart | webfold | 1 | fail | cdp_semantic |  |

## L2 diagnostics (not semantic-score units)

| layer | subset | task | engine | attempt | status | failure.class | failure.origin |
|---|---|---|---|---:|---|---|---|
| L2 | l2.web_platform | r3_fv_attr_content | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_cache_api | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_checkvisibility | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_clipboard_api | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_computedstylemap | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.web_platform | r3_fv_css_registerproperty | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_css_supports | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_cssaware_innertext | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_geom_gbcr | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_geom_offsetwidth | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_geom_scrollheight | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_view_transitions | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_web_animations | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_g_dialog | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_g_durationformat | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_g_io | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_g_segmenter | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_a11_cssaware_extract | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_a3_checked_reveal | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_b1_localstorage | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_b2_sessionstorage | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_b3_cookie | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c11_domparser | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c12_treewalker | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c13_intl | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c14_crypto_uuid | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c17_textencoder | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c18_range_fragment | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c19_ci_attr | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c20_not_has | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c21_matches_has | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c23_scope_sel | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c2_template_slot | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c5_customelements | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c4_structuredclone | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c6_cssom_rules | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c7_is_where | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c8_matchmedia | webfold | 1 | pass |  |  |

## L2 task-level evidence (non-headline)

| layer | subset | task | engine | attempt | status | failure.class | failure.origin |
|---|---|---|---|---:|---|---|---|
| L2 | l2.web_platform | r3_dA_e_before_content | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dA_e_color_gate | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dA_e_fontsize_gate | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dA_e_target_reveal | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dA_h_color_table | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dA_h_priced_list | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dA_h_var_cascade | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dA_m_after_async | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dA_h_tabs_target | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dA_m_bgcolor_toggle | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dA_m_target_click | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dA_m_var_theme | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dB_e_idb_record | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dB_e_idb_two | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dB_h_idb_cursor | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dB_h_idb_upgrade | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dB_m_idb_getall | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dB_m_idb_index | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dC_e_adopted_color | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dC_e_has_child | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dC_e_nth_of | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dC_h_has_compound | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dC_m_adopted_async | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dC_h_has_nth_combo | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dC_m_nthlast_of | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_dC_m_has_child_inject | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_attr_content | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_cache_api | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_checkvisibility | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_clipboard_api | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_computedstylemap | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.web_platform | r3_fv_css_registerproperty | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_css_supports | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_cssaware_innertext | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_geom_gbcr | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_geom_offsetwidth | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_geom_scrollheight | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_view_transitions | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_fv_web_animations | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_g_dialog | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_g_durationformat | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_g_io | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_g_segmenter | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_a11_cssaware_extract | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_a3_checked_reveal | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_b1_localstorage | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_b2_sessionstorage | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_b3_cookie | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c11_domparser | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c12_treewalker | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c13_intl | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c14_crypto_uuid | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c17_textencoder | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c18_range_fragment | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c19_ci_attr | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c20_not_has | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c21_matches_has | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c23_scope_sel | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c2_template_slot | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c5_customelements | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c4_structuredclone | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c6_cssom_rules | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c7_is_where | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r3_probe_c8_matchmedia | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r4_q01_stock_list | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r4_q02_target_section | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r4_q03_pricing_var | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r4_q04_status_dashboard | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r4_q05_reader_idb | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r4_q06_notes_idb | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r4_q07_cart_idb | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r4_q08_sale_has | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | storage_indexeddb_inventory_001 | webfold | 1 | unsupported | engine_unsupported |  |
| L2 | l2.web_platform | r4_q09_widget_adopted | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_blob_value | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | r4_q10_leaderboard_nth | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_compound_key | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_cursor_advance | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_cursor_forward | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_cursor_reverse | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_getall_keys_count | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_index_query | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_index_range_count | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_keyrange_bound | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_keyrange_only_upper | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_multientry_index | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_nested_keypath | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_multistore_atomic | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_txn_abort_rollback | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_idb_upgrade_migrate | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_g_io | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_g_durationformat | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_g_dialog | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_g_segmenter | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_a11_cssaware_extract | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_b1_localstorage | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_a3_checked_reveal | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_b2_sessionstorage | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_b3_cookie | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c11_domparser | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c12_treewalker | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c13_intl | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c14_crypto_uuid | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c17_textencoder | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c18_range_fragment | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c19_ci_attr | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c1_shadow | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c20_not_has | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c21_matches_has | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c23_scope_sel | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c2_template_slot | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c4_structuredclone | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c5_customelements | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c6_cssom_rules | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c7_is_where | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_leg_probe_c8_matchmedia | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_crypto_aesgcm_roundtrip | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.web_platform | v2_wpt_crypto_digest_bytelength | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.web_platform | v2_wpt_crypto_getrandomvalues_shape | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.web_platform | v2_wpt_crypto_hmac_roundtrip | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.web_platform | v2_wpt_crypto_hmac_tamper | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.web_platform | v2_wpt_crypto_sha1_abc | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.web_platform | v2_wpt_crypto_sha256_abc | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.web_platform | v2_wpt_crypto_sha256_empty | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.web_platform | v2_wpt_css_at_property | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_css_cascade_important | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_css_constructable | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_css_focus_within | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_css_has_forgiving | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_css_is_specificity | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_css_property_inherits | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_css_nth_child_of | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_css_register_syntax | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_css_where_zero | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_dom_adoptnode | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_dom_abortsignal | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_dom_clonenode | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_dom_domparser | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_dom_event_stopprop | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_dom_event_order | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_dom_mo_attributes | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_dom_mo_chardata | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_dom_nodeiterator | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_dom_mo_childlist | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_dom_range_surround | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_dom_range_extract | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_dom_template_content | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_dom_treewalker_filter | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_enc_bom_strip | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_enc_encode_into | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_enc_fatal_throws | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_enc_encoding_prop | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_enc_nonfatal_replacement | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_enc_labels | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_enc_stream_split | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_enc_surrogate_replace | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_store_coerce_string | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_enc_utf8_astral | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_crypto_sha384_abc | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.web_platform | v2_wpt_store_cookie_multiple | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_store_cookie_readwrite | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_crypto_sha512_abc | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.web_platform | v2_wpt_store_event_fires | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_store_local_setget | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_store_key_order | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_store_overwrite_length | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_store_removeitem_missing | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_store_session_local_independent | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_url_backslash | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_url_default_port_http | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_url_empty_query | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_url_idn_punycode | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_url_lowercase_host | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_url_nonspecial_opaque | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_url_pct_space_path | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_url_rel_dot | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_url_protocol_relative | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_url_rel_dotdot | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_url_sp_getall | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_url_sp_set_replace | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_url_sp_plus_space | webfold | 1 | pass |  |  |
| L2 | l2.web_platform | v2_wpt_url_sp_sort | webfold | 1 | pass |  |  |
| L2 | l2.puppeteer | v3_pp_flow_login_filter | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.puppeteer | v3_pp_flow_records_stat | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.playwright | v3_pw_flow_records_stat | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.puppeteer | v3_pp_flow_shop_cart | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.playwright | v3_pw_flow_login_filter | webfold | 1 | fail | cdp_semantic |  |
| L2 | l2.playwright | v3_pw_flow_shop_cart | webfold | 1 | fail | cdp_semantic |  |

## Failure classes

| class | count |
|---|---:|
| cdp_semantic | 246 |
| engine_unsupported | 1 |

## Negative tasks

| layer | subset | task | engine | attempt | status | failure.class | failure.origin |
|---|---|---|---|---:|---|---|---|
| L1 | l1.raw_cdp | v2_neg_dom_getboxmodelfornode | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_emulation_devicemetrics_badwidth | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_input_dispatchkey_badtype | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_input_dispatchkey_missing_type | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_nonexistent_domain | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_page_deletecookie | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_page_navigate_badurl | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_runtime_evaluateexpression | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_runtime_getproperties_badobjid | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2_neg_target_attach_missing_targetid | webfold | 1 | pass |  |  |
| L1 | l1.raw_cdp | v2demo_negative_deprecated_probe | webfold | 1 | pass |  |  |
