#!/usr/bin/env python3
"""Negative mutation controls for the webfold CDP server (src/cdp/*).

Protocol per AGENTS.md section 4 (Pillar 4): BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
Each mutant is a verbatim text edit of one real source file; the anchor must occur EXACTLY once
(a control that lands on the wrong code is a failed control, not a red gate). The gate for a
mutant is a focused `cargo test` whose output must contain a failing assertion (a compile error
or a timeout is not evidence that the invariant was exercised).

Usage:
    python3 tools/webfold/cdp_controls.py                 # every mutant
    python3 tools/webfold/cdp_controls.py wildcard        # one mutant by name
    python3 tools/webfold/cdp_controls.py --list

The tree is restored on every exit path and checked against the pristine bytes.
"""
import hashlib
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

# name -> (file, anchor, replacement, cargo args of the gate; a bare list of test names means
# `cargo test --lib -- <names>`; a ('--test', target, names...) tuple runs an integration test)
MUTANTS = {
    "wildcard": (
        "src/cdp/dispatch.rs",
        "        m => Err(unsupported(m)),\n",
        "        _ => Ok(empty()),\n",
        ["cdp_unknown_method_is_method_not_found"],
    ),
    "noop-allowlist": (
        "src/cdp/caps.rs",
        "    NOOP.contains(&method)\n",
        "    false && NOOP.contains(&method)\n",
        ["cdp_every_noop_allowlist_entry_is_acknowledged"],
    ),
    "report-drift": (
        "src/cdp/caps.rs",
        '    "Page.captureScreenshot",\n    "DOM.getDocument",\n',
        '    "DOM.getDocument",\n',
        ["cdp_capability_tables_match_dispatch_arms"],
    ),
    "init-scripts": (
        "src/engine.rs",
        "        self.run_init_scripts(page_id)?;\n        for script in &scripts {",
        "        for script in &scripts {",
        ("--test", "cdp_lifecycle", "init_scripts_run_before_page_scripts"),
    ),
    "loader-id": (
        "src/cdp/lifecycle.rs",
        "        let st = self.page_state(id);\n        st.loader_seq += 1;\n        st.loader_id = format!(\"wfl-{id}-{}\", st.loader_seq);\n        st.loader_id.clone()\n    }\n\n    pub(super) fn loader_id",
        "        let st = self.page_state(id);\n        st.loader_id = format!(\"wfl-{id}-{}\", st.loader_seq);\n        st.loader_id.clone()\n    }\n\n    pub(super) fn loader_id",
        ("--test", "cdp_lifecycle", "navigation_emits_chrome_ordered_lifecycle"),
    ),
    "lifecycle-gate": (
        "src/cdp/lifecycle.rs",
        "        if !self.page_state(id).lifecycle_enabled {\n            return;\n        }\n",
        "",
        ("--test", "cdp_lifecycle", "lifecycle_events_only_when_enabled"),
    ),
    "same-document": (
        "src/cdp/page.rs",
        "            || without_fragment(current) != without_fragment(url)\n",
        "            || without_fragment(current) == without_fragment(url)\n",
        ("--test", "cdp_lifecycle", "fragment_navigation_is_same_document"),
    ),
    "binding-registry": (
        "src/engine/cdp_hooks.rs",
        "    if !page.hooks.bindings.iter().any(|b| b == bare) {\n        return None;\n    }\n",
        "",
        ("--test", "cdp_lifecycle", "bindings_report_calls"),
    ),
    "box-padding": (
        "src/cdp/dom/geometry.rs",
        "    let padding = shrink(border, b, b, b, b);\n",
        "    let padding = shrink(border, 0, 0, 0, 0);\n",
        ("--test", "cdp_dom", "box_model_and_content_quads_come_from_layout"),
    ),
    "hit-test-order": (
        "src/cdp/dom/geometry.rs",
        "        .min_by_key(|r| (r.w * r.h, std::cmp::Reverse(r.el_idx)))\n",
        "        .max_by_key(|r| (r.w * r.h, std::cmp::Reverse(r.el_idx)))\n",
        ("--test", "cdp_dom", "node_for_location_hits_the_smallest_box"),
    ),
    "scroll-state": (
        "src/cdp/dom.rs",
        "    st.scroll_x = sx;\n    st.scroll_y = sy;\n",
        "    let _ = (sx, sy);\n",
        ("--test", "cdp_dom", "scroll_into_view_moves_the_viewport"),
    ),
    "hidden-style": (
        "src/cdp/dom/geometry.rs",
        "        if inline_style(doc, i, \"display\").as_deref() == Some(\"none\") {\n            return false;\n        }\n",
        "",
        ("--test", "cdp_dom", "hidden_and_unknown_nodes_have_no_box"),
    ),
    "nth-range": (
        "src/cdp/dom/selector.rs",
        "    diff % a == 0 && diff / a >= 0\n",
        "    diff % a == 0\n",
        ["supports_attributes_pseudos_and_combinators"],
    ),
    "focus-rule": (
        "src/engine/cdp_hooks.rs",
        "    crate::a11y::is_natively_focusable(doc, idx) || crate::a11y::tab_index(doc, idx).is_some()\n",
        "    crate::a11y::is_natively_focusable(doc, idx)\n",
        ("--test", "cdp_dom", "dom_focus_follows_the_focus_rules"),
    ),
    "node-id-stability": (
        "src/cdp/session.rs",
        "        if let Some(id) = self.by_ref.get(&(page, node)) {\n            return *id;\n        }\n",
        "",
        ("--test", "cdp_dom", "resolve_describe_and_attributes_agree"),
    ),
    "tab-order": (
        "src/cdp/input/keyboard.rs",
        "            (Some(p), false) => order[(p + 1) % order.len()],\n",
        "            (Some(p), false) => order[p],\n",
        ("--test", "cdp_input", "tab_and_shift_tab_walk"),
    ),
    "change-on-blur": (
        "src/cdp/input/keyboard.rs",
        "    if now != before {\n        fire(session, id, idx, \"change\"",
        "    if false && now != before {\n        fire(session, id, idx, \"change\"",
        ("--test", "cdp_input", "typing_edits_the_focused_value"),
    ),
    "label-activation": (
        "src/cdp/input/forms.rs",
        "                        if c != target {\n                            return Plan::LabelFor(c);",
        "                        if c == target {\n                            return Plan::LabelFor(c);",
        ("--test", "cdp_input", "checkboxes_radios_labels"),
    ),
    "hover-transition": (
        "src/cdp/input/mod.rs",
        "    if old != target {\n        if let Some(o) = old {",
        "    if old == target {\n        if let Some(o) = old {",
        ("--test", "cdp_input", "mouse_moves_drive_hover_events"),
    ),
    "click-needs-same-element": (
        "src/cdp/input/mod.rs",
        "    if !same {\n        return Ok(());\n    }\n",
        "",
        ("--test", "cdp_input", "a_click_runs_listeners_in_browser_order"),
    ),
    "form-urlencoding": (
        "src/cdp/input/forms.rs",
        "            b' ' => out.push('+'),\n",
        "            b' ' => out.push('_'),\n",
        ("--test", "cdp_input", "enter_and_space_activate_buttons"),
    ),
    "wheel-clamp": (
        "src/cdp/input/mod.rs",
        "    let ny = (v.scroll_y + dy as i64).clamp(0, (ch - v.vh).max(0));\n",
        "    let ny = (v.scroll_y + dy as i64).max(0);\n",
        ("--test", "cdp_input", "the_wheel_scrolls_within_the_content"),
    ),
    "maxlength": (
        "src/cdp/input/keyboard.rs",
        "        inserted = inserted.chars().take(room).collect();\n",
        "        let _ = room;\n",
        ("--test", "cdp_input", "typing_edits_the_focused_value"),
    ),
    "boolean-attributes": (
        "src/headless.rs",
        "        let has_value = after < n && attrs[after] == b'=';\n",
        "        let has_value = after < n;\n",
        ["boolean_attributes_do_not_swallow"],
    ),
    "cookie-path-boundary": (
        "src/cdp/cookies.rs",
        "                && (self.path.ends_with('/') || request_path[self.path.len()..].starts_with('/')))",
        "                && true)",
        ["set_cookie_attributes_and_matching"],
    ),
    "cookie-secure": (
        "src/cdp/cookies.rs",
        "            && (!self.secure || is_secure_context(&scheme, &host))",
        "            && true",
        ["set_cookie_attributes_and_matching"],
    ),
    "cookie-domain-scope": (
        "src/cdp/cookies.rs",
        "                if d.is_empty() || !(host == d || host.ends_with(&format!(\".{d}\"))) {\n                    return None;\n                }\n",
        "",
        ["set_cookie_attributes_and_matching"],
    ),
    "extra-headers": (
        "src/cdp/network.rs",
        "        h.retain(|(hk, _)| !hk.eq_ignore_ascii_case(&k));\n        h.push((k, v));\n",
        "        let _ = (k, v);\n",
        ("--test", "cdp_network", "extra_headers_and_user_agent"),
    ),
    "fetch-pausing": (
        "src/cdp/network.rs",
        "        let paused = net.fetch_enabled\n",
        "        let paused = false && net.fetch_enabled\n",
        ("--test", "cdp_network", "fetch_continue_can_rewrite"),
    ),
    "offline-mode": (
        "src/cdp/network.rs",
        "    if offline {\n",
        "    if false && offline {\n",
        ("--test", "cdp_network", "offline_mode_and_blocked_urls"),
    ),
    "deferred-navigate": (
        "src/cdp/page.rs",
        "                session.defer_response = true;\n                Value::Null\n",
        "                session.defer_response = false;\n                Value::Null\n",
        ("--test", "cdp_network", "fetch_fulfill_serves_the_clients_response"),
    ),
    "set-cookie-absorbed": (
        "src/cdp/network.rs",
        "            if let Some(c) = cookies::parse_set_cookie(v, url) {\n                context.cookies.set(c);\n            }\n        }\n    }\n    // document.cookie writes",
        "            let _ = (v, url);\n        }\n    }\n    // document.cookie writes",
        ("--test", "cdp_network", "the_cookie_jar_stores_matches"),
    ),
    # ---- item 6: Emulation ----
    "viewport-push": (
        "src/cdp/emulation.rs",
        "        width: st.viewport_width,\n        height: st.viewport_height,\n        device_scale_factor: emu.dsf,\n",
        "        width: 0,\n        height: st.viewport_height,\n        device_scale_factor: emu.dsf,\n",
        ("--test", "cdp_emulation", "device_metrics_set_the_viewport_script_sees_and_layout_follows"),
    ),
    "dsf-passthrough": (
        "src/cdp/emulation.rs",
        "        device_scale_factor: if emu.dsf > 0.0 { emu.dsf as f32 } else { 1.0 },\n",
        "        device_scale_factor: 1.0,\n",
        ("--test", "cdp_emulation", "screenshots_follow_the_viewport_scale_clip_and_scroll"),
    ),
    "full-page-flag": (
        "src/cdp/emulation.rs",
        "        opts.full_page = true;\n",
        "        opts.full_page = false;\n",
        ("--test", "cdp_emulation", "screenshots_follow_the_viewport_scale_clip_and_scroll"),
    ),
    "too-large-error-code": (
        "src/cdp/emulation.rs",
        "        E::ContentTooLarge { .. } => (-32000,",
        "        E::ContentTooLarge { .. } => (-32602,",
        ("--test", "cdp_emulation", "screenshots_follow_the_viewport_scale_clip_and_scroll"),
    ),
    "media-flatten": (
        "src/cdp/emulation.rs",
        "    if !uses_media {\n        return Cow::Borrowed(doc);",
        "    if true || !uses_media {\n        return Cow::Borrowed(doc);",
        ("--test", "cdp_emulation", "emulated_media_reaches_script_and_the_stylesheet"),
    ),
    "scripts-disabled": (
        "src/cdp/emulation.rs",
        "        scripts_disabled: emu.scripts_disabled,\n",
        "        scripts_disabled: false,\n",
        ("--test", "cdp_emulation", "script_execution_can_be_disabled_for_the_page_but_not_for_the_protocol"),
    ),
    "geolocation-permission": (
        "src/cdp/emulation.rs",
        "        geolocation_allowed,\n    };",
        "        geolocation_allowed: true,\n    };",
        ("--test", "cdp_emulation", "geolocation_requires_both_an_override_and_the_permission"),
    ),
    # ---- item 7: targets, contexts, Browser ----
    "context-isolation": (
        "src/cdp/session.rs",
        '        self.target_context\n            .get(&id)\n            .cloned()\n            .unwrap_or_else(|| "default".to_string())\n',
        '        let _ = id;\n        "default".to_string()\n',
        ("--test", "cdp_targets", "contexts_are_real_and_isolate_cookies"),
    ),
    "context-dispose": (
        "src/cdp/target.rs",
        "    for id in ids {\n        retire_target(session, id).await;\n    }\n    session.contexts.remove(&ctx);",
        "    let _ = ids;\n    session.contexts.remove(&ctx);",
        ("--test", "cdp_targets", "disposing_a_context_closes_exactly_its_pages"),
    ),
    "detached-session": (
        "src/cdp.rs",
        "        if session.detached.contains(&t) && has_id {",
        "        if false && session.detached.contains(&t) && has_id {",
        ("--test", "cdp_targets", "attach_detach_and_activate_manage_sessions"),
    ),
    "permission-validation": (
        "src/cdp/target.rs",
        "        if !PERMISSIONS.contains(&p.as_str()) {",
        "        if false && !PERMISSIONS.contains(&p.as_str()) {",
        ("--test", "cdp_targets", "permissions_are_per_context_and_validated"),
    ),
    "window-viewport": (
        "src/cdp/target.rs",
        "    st.viewport_width = next.width;\n    st.viewport_height = next.height;\n    push_env(session, id).await;",
        "    st.viewport_width = next.width;\n    st.viewport_height = next.height;",
        ("--test", "cdp_targets", "windows_report_and_resize_the_viewport"),
    ),
    "browser-close": (
        "src/cdp/target.rs",
        "    session.closing = true;\n    Ok(empty())",
        "    Ok(empty())",
        ("--test", "cdp_targets", "browser_close_ends_the_connection_after_closing_every_page"),
    ),
    "info-changed-url": (
        "src/cdp/target.rs",
        "pub(super) async fn announce_info_change(session: &mut Session, id: u64) {\n",
        "pub(super) async fn announce_info_change(session: &mut Session, id: u64) {\n    if true {\n        return;\n    }\n",
        ("--test", "cdp_targets", "discovery_announces_creation_url_changes_and_destruction"),
    ),
    # ---- Accessibility / CSS / DOMSnapshot / audit ----
    "ax-scope": (
        "src/cdp/inspect.rs",
        "        .filter(|n| scope.contains(&n.id))\n",
        "        .filter(|_| true)\n",
        ("--test", "cdp_inspect", "partial_and_queried_trees_are_scoped_to_the_node"),
    ),
    "ax-depth": (
        "src/cdp/inspect.rs",
        "            max.is_none_or(|d| depth_of.get(n.id.as_str()).copied().unwrap_or(0) as i64 <= d)\n",
        "            max.is_none_or(|d| depth_of.get(n.id.as_str()).copied().unwrap_or(0) as i64 <= d + 100)\n",
        ("--test", "cdp_inspect", "accessibility_tree_names_roles_and_hidden_nodes"),
    ),
    "css-media": (
        "src/cdp/inspect.rs",
        "    let sheet = collect_stylesheet(&doc).with_media(media);\n",
        "    let _ = media;\n    let sheet = collect_stylesheet(&doc);\n",
        ("--test", "cdp_inspect", "computed_style_follows_media_forced_and_real_pseudo_state"),
    ),
    "box-model-media": (
        "src/cdp/dom/geometry.rs",
        "    let sheet = crate::css::collect_stylesheet(doc).with_media(view.media);\n",
        "    let sheet = crate::css::collect_stylesheet(doc);\n",
        ("--test", "cdp_inspect", "computed_style_follows_media_forced_and_real_pseudo_state"),
    ),
    "css-live-hover": (
        "src/cdp/inspect.rs",
        "    if st.hover.is_some_and(|h| chain(doc, h).contains(&idx)) {\n        s.hover = true;\n    }\n",
        "",
        ("--test", "cdp_inspect", "computed_style_follows_media_forced_and_real_pseudo_state"),
    ),
    "css-forced-pseudo": (
        "src/cdp/inspect.rs",
        "        forced.insert(idx, set);\n",
        "        let _ = (&forced, set);\n",
        ("--test", "cdp_inspect", "computed_style_follows_media_forced_and_real_pseudo_state"),
    ),
    "css-ua-origin": (
        "src/cdp/inspect.rs",
        '    for (origin, s) in [("user-agent", ua_stylesheet()), ("regular", sheet)] {\n',
        '    for (origin, s) in [("regular", sheet)] {\n',
        ("--test", "cdp_inspect", "matched_rules_list_selectors_declarations_and_origin"),
    ),
    "snapshot-layout-guard": (
        "src/cdp/inspect.rs",
        "                    if generates_box(doc, *i) {\n",
        "                    if styled_visible(doc, *i) {\n",
        ("--test", "cdp_inspect", "dom_snapshot_joins_nodes_layout_and_styles"),
    ),
    "snapshot-media": (
        "src/cdp/inspect.rs",
        "    let styles = crate::css::StyleResolver::new(doc, &snap.sheet);\n",
        "    let plain = collect_stylesheet(doc);\n    let styles = crate::css::StyleResolver::new(doc, &plain);\n",
        ("--test", "cdp_inspect", "dom_snapshot_joins_nodes_layout_and_styles"),
    ),
    "audit-media": (
        "src/cdp/inspect.rs",
        "        None => audit_all(&snap.doc, &snap.sheet, vp),\n",
        "        None => audit_all(&snap.doc, &collect_stylesheet(&snap.doc), vp),\n",
        ("--test", "cdp_inspect", "accessibility_audit_reports_findings_and_follows_emulated_media"),
    ),
    "audit-unknown-rule": (
        "src/cdp/inspect.rs",
        "            if let Some(unknown) = ids.iter().find(|i| !known.contains(i)) {\n",
        "            if let Some(unknown) = ids.iter().find(|_| false) {\n",
        ("--test", "cdp_inspect", "accessibility_audit_reports_findings_and_follows_emulated_media"),
    ),
    'pw-css-query': (
        'src/cdp/pw/injected.rs',
        'let css = self.complex_css(&body)?;\n                                self.query(sc, &css, true)?',
        'let css = self.complex_css(&body)?;\n                                let _ = css;\n                                Vec::new()',
        ("--test", "cdp_pw", "pw_count"),
    ),
    'pw-nth': (
        'src/cdp/pw/injected.rs',
        'let idx = if n == -1 { current.len() as i64 - 1 } else { n };',
        'let idx = n + 1;',
        ("--test", "cdp_pw", "pw_nth"),
    ),
    'pw-text-engine': (
        'src/cdp/pw/injected.rs',
        'if !matcher.matches(&full, &imm) {',
        'if matcher.matches(&full, &imm) {',
        ("--test", "cdp_pw", "pw_get_by_text"),
    ),
    'pw-role-engine': (
        'src/cdp/pw/injected.rs',
        'if n.role != role || (n.ignored && !include_hidden) {',
        'if n.role == role || (n.ignored && !include_hidden) {',
        ("--test", "cdp_pw", "pw_get_by_role"),
    ),
    'pw-label-engine': (
        'src/cdp/pw/injected.rs',
        'if labels.iter().any(|l| m.matches(l, std::slice::from_ref(l)))',
        'if false && labels.iter().any(|l| m.matches(l, std::slice::from_ref(l)))',
        ("--test", "cdp_pw", "selector_engines_resolve_against_the_document"),
    ),
    'pw-visible': (
        'src/cdp/pw/host.rs',
        '        styled && self.rect_of(idx).is_some_and(|r| r.w > 0 && r.h > 0)',
        '        let _ = styled;\n        true',
        ("--test", "cdp_pw", "pw_is_hidden"),
    ),
    'pw-disabled-state': (
        'src/cdp/pw/injected.rs',
        ') && e.attr("disabled").is_some()\n                })',
        ') && false\n                })',
        ("--test", "cdp_pw", "element_states_follow_attributes_and_style"),
    ),
    'pw-fill': (
        'src/cdp/pw/injected.rs',
        '        Ok("needsinput".into())',
        '        Ok("done".into())',
        ("--test", "cdp_pw", "pw_fill"),
    ),
    'pw-select-options': (
        'src/cdp/pw/injected.rs',
        'let on = chosen.contains(&o);',
        'let on = !chosen.contains(&o);',
        ("--test", "cdp_pw", "pw_select_option"),
    ),
    'pw-hit-target': (
        'src/cdp/pw/injected.rs',
        '            if e == t {\n                return V::str("done");',
        '            if e == t + 100_000 {\n                return V::str("done");',
        ("--test", "cdp_pw", "hit_target_checks_use_the_layout"),
    ),
    'pw-strict-mode': (
        'src/cdp/pw/injected.rs',
        'if arg(args, 2).truthy() && found.len() > 1 {',
        'if false && found.len() > 1 {',
        ("--test", "cdp_pw", "strict_mode_violation_names_the_matches"),
    ),
    'pw-preview': (
        'src/cdp/pw/injected.rs',
        '"<{tag}{attr_text}>{}</{tag}>"',
        '"<{tag}{attr_text}>{}"',
        ("--test", "cdp_pw", "strict_mode_violation_names_the_matches"),
    ),
    'pw-text-content': (
        'src/cdp/pw/host.rs',
        '"textContent" => V::str(&self.with_doc(|d| text_content(d, i)).unwrap_or_default()),',
        '"textContent" => V::str(""),',
        ("--test", "cdp_pw", "pw_text_content"),
    ),
    'pw-inner-text': (
        'src/cdp/pw/host.rs',
        "V::str(t.trim_matches(|c: char| c == '\\n' || c == ' '))",
        'V::str(&t)',
        ("--test", "cdp_pw", "pw_inner_text"),
    ),
    'pw-get-attribute': (
        'src/cdp/pw/host_methods.rs',
        'self.attr(i, &n).map_or(V::Null, |v| V::str(&v))',
        'V::Null',
        ("--test", "cdp_pw", "pw_get_attribute"),
    ),
    'pw-doctype': (
        'src/cdp/pw/host.rs',
        'if self.with_doc(|d| d.has_doctype).unwrap_or(false) {',
        'if false {',
        ("--test", "cdp_pw", "pw_content"),
    ),
    'pw-doctype-parse': (
        'src/headless.rs',
        '                    doc.has_doctype = true;\n',
        '',
        ("--test", "cdp_pw", "pw_content"),
    ),
    'pw-outer-html-id': (
        'src/dom.rs',
        'if el.id.is_some() && el.attr("id").is_none() {',
        'if el.id.is_some() {',
        ("--test", "cdp_pw", "page_content_keeps_the_doctype"),
    ),
    'pw-wire-args': (
        'src/cdp/pw/mod.rs',
        'return Js::Array(a.iter().map(|x| parse_wire(x, handles)).collect());',
        'return Js::Array(Vec::new());',
        ("--test", "cdp_pw", "pw_evaluate_with_args"),
    ),
    'pw-wire-numbers': (
        'src/cdp/pw/mod.rs',
        '            } else if n.fract() == 0.0 && n.abs() < 9e15 {\n                json!(*n as i64)\n            } else {\n                json!(n)\n            }\n        }\n        Js::Str(s) => json!(s),\n        Js::Element',
        '            } else if n.fract() == 0.0 && n.abs() < 9e15 {\n                json!(0)\n            } else {\n                json!(n)\n            }\n        }\n        Js::Str(s) => json!(s),\n        Js::Element',
        ("--test", "cdp_pw", "pw_count"),
    ),
    'pw-bootstrap': (
        'src/cdp/pw/glue.rs',
        'if expr.contains("new (module.exports.InjectedScript())") {',
        'if expr.contains("new (module.exports.InjectedScriptX())") {',
        ("--test", "cdp_pw", "bootstrap_scripts_get_fixed_handles"),
    ),
    'pw-handle-registry': (
        'src/cdp/pw/glue.rs',
        '            session\n                .pw_handles\n                .insert(key.clone(), (page, other.clone()));\n',
        '',
        ("--test", "cdp_pw", "handles_hold_objects_between_calls"),
    ),
    'pw-unsupported-loud': (
        'src/cdp/pw/glue.rs',
        '        Failure::Unsupported(m) => Err((\n            -32000,\n            format!("webfold cannot run this in-page function natively: {m}"),\n        )),',
        '        Failure::Unsupported(_) => Ok(json!({"result": {"type": "undefined"}, "exceptionDetails": Value::Null})),',
        ("--test", "cdp_pw", "outside_the_supported_surface_is_an_error_not_a_success"),
    ),
    'pw-thrown': (
        'src/cdp/pw/glue.rs',
        '        Failure::Thrown(name, message) => {\n',
        '        Failure::Thrown(name, message) => {\n            if true {\n                return Ok(json!({"result": {"type": "undefined"}, "exceptionDetails": Value::Null}));\n            }\n',
        ("--test", "cdp_pw", "thrown_errors_come_back_as_exceptions"),
    ),
    'pw-switch': (
        'src/cdp/pw/eval.rs',
        'if strict_eq(&disc, &tv) {',
        'if !strict_eq(&disc, &tv) {',
        ("--test", "cdp_pw", "the_javascript_subset_behaves"),
    ),
    'pw-dom-mutation': (
        'src/cdp/pw/host.rs',
        'Some(v) => e.set_attr(name, &v),',
        'Some(_v) => {}',
        ("--test", "cdp_pw", "interpreted_functions_change_the_real_document"),
    ),
    'pptr-css-query': (
        'src/cdp/pw/puppeteer.rs',
        '"cssQuerySelector" | "pierceQuerySelector" => {',
        '"cssQuerySelectorX" | "pierceQuerySelector" => {',
        ("--test", "cdp_pw", "pptr_eval_on_selector"),
    ),
    'pptr-text-query': (
        'src/cdp/pw/puppeteer.rs',
        'if full.contains(needle) {',
        'if !full.contains(needle) {',
        ("--test", "cdp_pw", "pptr_text_selector"),
    ),
    'pptr-generator': (
        'src/cdp/pw/eval.rs',
        '("__gen_pos", V::Num(0.0))',
        '("__gen_pos", V::Num(1.0))',
        ("--test", "cdp_pw", "pptr_query_all"),
    ),
    'pptr-poller': (
        'src/cdp/pw/puppeteer.rs',
        '                if v.truthy() {\n                    Ok(Some(V::Obj(Obj::new(Kind::Promise(v)))))',
        '                if !v.truthy() {\n                    Ok(Some(V::Obj(Obj::new(Kind::Promise(v)))))',
        ("--test", "cdp_pw", "puppeteer_waits_fail_loudly_when_the_condition_is_unmet"),
    ),
    'pptr-intersection': (
        'src/cdp/pw/builtins.rs',
        'let inter = ix.max(0) * iy.max(0);',
        'let inter = 0;',
        ("--test", "cdp_pw", "pptr_click"),
    ),
    'pptr-promise': (
        'src/cdp/pw/builtins.rs',
        'settle_with(arg(args, 0), "resolved");',
        'let _ = &settle_with;',
        ("--test", "cdp_pw", "pptr_click"),
    ),
    'pptr-check-visibility': (
        'src/cdp/pw/puppeteer.rs',
        'if want.truthy() == vis {',
        'if want.truthy() != vis {',
        ("--test", "cdp_pw", "puppeteer_util_checks_visibility_and_queries_text"),
    ),
    'html-escape-text': (
        'src/dom.rs',
        '            \'<\' => out.push_str("&lt;"),\n            \'>\' => out.push_str("&gt;"),',
        '            \'<\' => out.push(\'<\'),\n            \'>\' => out.push_str("&gt;"),',
        ("--test", "cdp_pw", "serialization_escapes_text_and_attributes_like_html"),
    ),
    'html-escape-attr': (
        'src/dom.rs',
        '            \'"\' => out.push_str("&quot;"),',
        '            \'"\' => out.push(\'"\'),',
        ("--test", "cdp_pw", "serialization_escapes_text_and_attributes_like_html"),
    ),
    'html-void-elements': (
        'src/dom.rs',
        '        if is_void_tag(&el.tag_name) {\n            return;\n        }',
        '',
        ("--test", "cdp_pw", "serialization_escapes_text_and_attributes_like_html"),
    ),
    'html-decode-text': (
        'src/headless.rs',
        'let decoded = crate::dom::decode_html_entities(text.trim());',
        'let decoded = text.trim().to_string();',
        ("--test", "cdp_pw", "serialization_escapes_text_and_attributes_like_html"),
    ),
    'id-index-insert': (
        'src/dom.rs',
        'self.id_map.put(v.to_string(), idx);',
        'let _ = v;',
        ("--test", "cdp_pw", "id_changes_update_every_index"),
    ),
    'id-index-remove': (
        'src/dom.rs',
        'if self.id_map.get(&old).copied() == Some(idx) {',
        'if false && self.id_map.get(&old).copied() == Some(idx) {',
        ("--test", "cdp_pw", "id_changes_update_every_index"),
    ),
    'class-set-update': (
        'src/dom.rs',
        '            el.class_list.clear();\n',
        '',
        ("--test", "cdp_pw", "id_changes_update_every_index"),
    ),
    'pw-handle-writeback': (
        'src/cdp/pw/glue.rs',
        '                slot.1 = state.clone();',
        '                let _ = (&slot, state);',
        ("--test", "cdp_pw", "mutations_through_a_playwright_handle_persist"),
    ),
    'pw-handle-identity': (
        'src/cdp/pw/mod.rs',
        'Js::HandleRef(i) => handles.get(*i).cloned().unwrap_or(V::Undef),',
        'Js::HandleRef(_) => V::Undef,',
        ("--test", "cdp_pw", "mutations_through_a_playwright_handle_persist"),
    ),
    'object-world-node': (
        'src/cdp/pw/glue.rs',
        '                    Some((owner, _)) if owner != page => Err(other_world()),',
        '                    Some((owner, _)) if owner != page + 1_000_000 => Err(other_world()),',
        ("--test", "cdp_pw", "object_ids_belong_to_the_page_that_minted_them"),
    ),
    'object-world-handle': (
        'src/cdp/pw/glue.rs',
        '                Some((owner, _)) if *owner != page => Err(other_world()),',
        '                Some((owner, _)) if *owner != page + 1_000_000 => Err(other_world()),',
        ("--test", "cdp_pw", "object_ids_belong_to_the_page_that_minted_them"),
    ),
    'unknown-property-undefined': (
        'src/cdp/pw/host.rs',
        '    if methods.contains(&key) {',
        '    if true || methods.contains(&key) {',
        ("--test", "cdp_pw", "object_ids_belong_to_the_page_that_minted_them"),
    ),
    'release-object': (
        'src/cdp/pw/glue.rs',
        '    session.pw_handles.remove(id);',
        '    let _ = id;',
        ("--test", "cdp_pw", "released_objects_do_not_accumulate"),
    ),
    'release-group': (
        'src/cdp/pw/glue.rs',
        '        .retain(|_, h| h.group.as_deref() != Some(group));',
        '        .retain(|_, h| h.group.as_deref() != Some("never-matches") && group.is_empty());',
        ("--test", "cdp_pw", "released_objects_do_not_accumulate"),
    ),
    'release-on-navigation': (
        'src/cdp/lifecycle.rs',
        '    session.pw_handles.retain(|_, h| h.page != id);',
        '',
        ("--test", "cdp_pw", "released_objects_do_not_accumulate"),
    ),
    'release-on-close': (
        'src/cdp/target.rs',
        '    session.pw_handles.retain(|_, h| h.page != id);',
        '',
        ("--test", "cdp_pw", "released_objects_do_not_accumulate"),
    ),
    'function-expression-name': (
        'src/cdp/pw/eval.rs',
        '            scope.declare(n, callee.clone());',
        '            let _ = (n, callee);',
        ("--test", "cdp_pw", "named_function_expressions_see_their_own_name"),
    ),
    'array-length-check': (
        'src/cdp/pw/builtins.rs',
        '        if !n.is_finite() || n < 0.0 || n.fract() != 0.0 || n > MAX_ARRAY_LEN as f64 {',
        '        if n.is_nan() {',
        ("--test", "cdp_pw", "absurd_lengths_are_range_errors_not_allocations"),
    ),
    'array-index-cap': (
        'src/cdp/pw/builtins.rs',
        '                if i >= MAX_ARRAY_LEN {',
        '                if i >= usize::MAX {',
        ("--test", "cdp_pw", "absurd_lengths_are_range_errors_not_allocations"),
    ),
    'string-repeat-cap': (
        'src/cdp/pw/stdlib.rs',
        '(n as usize).saturating_mul(chars.len()) > super::builtins::MAX_STRING_LEN',
        '(n as usize).saturating_mul(chars.len()) > usize::MAX',
        ("--test", "cdp_pw", "absurd_lengths_are_range_errors_not_allocations"),
    ),
    'string-concat-cap': (
        'src/cdp/pw/eval.rs',
        '                    self.check_string_len(x.len() + y.len())?;',
        '',
        ("--test", "cdp_pw", "absurd_lengths_are_range_errors_not_allocations"),
    ),
    'array-spread-cap': (
        'src/cdp/pw/eval.rs',
        '                    self.array_len(out.len() as f64)?;',
        '',
        ("--test", "cdp_pw", "absurd_lengths_are_range_errors_not_allocations"),
    ),
    'unserializable-nan': (
        'src/cdp/pw/mod.rs',
        '    if n.is_nan() {\n        Some("NaN")',
        '    if false {\n        Some("NaN")',
        ("--test", "cdp_pw", "non_finite_numbers_keep_their_value_in_remote_objects"),
    ),
    'unserializable-negative-zero': (
        'src/cdp/pw/mod.rs',
        '    } else if n == 0.0 && n.is_sign_negative() {\n        Some("-0")',
        '    } else if false {\n        Some("-0")',
        ("--test", "cdp_pw", "non_finite_numbers_keep_their_value_in_remote_objects"),
    ),
    'unserializable-skipped-for-numbers': (
        'src/cdp/pw/mod.rs',
        '        Js::Num(n) => match unserializable_number(*n) {',
        '        Js::Num(n) => match unserializable_number(*n).filter(|_| false) {',
        ("--test", "cdp_pw", "non_finite_numbers_keep_their_value_in_remote_objects"),
    ),
    'cycle-error-text': (
        'src/cdp/pw/mod.rs',
        '            if st.path.contains(r) {\n                Err("Object reference chain is too long".to_string())',
        '            if st.path.contains(r) {\n                Err("circular".to_string())',
        ("--test", "cdp_pw", "cyclic_and_shared_results_are_bounded"),
    ),
    'detach-shared-reference': (
        'src/cdp/pw/mod.rs',
        '                    return Js::Ref(*id);',
        '                    return Js::Undef;',
        ("--test", "cdp_pw", "cyclic_and_shared_results_are_bounded"),
    ),
    'revive-shared-reference': (
        'src/cdp/pw/mod.rs',
        '        Js::Ref(i) => table.get(i.wrapping_sub(1)).cloned().unwrap_or(V::Undef),',
        '        Js::Ref(_) => V::Undef,',
        ("--test", "cdp_pw", "cyclic_and_shared_results_are_bounded"),
    ),
    'wire-reference-tag': (
        'src/cdp/pw/mod.rs',
        '        Js::Ref(id) => json!({"ref": id}),',
        '        Js::Ref(_) => json!({"v": "undefined"}),',
        ("--test", "cdp_pw", "cyclic_and_shared_results_are_bounded"),
    ),
}


def sha(path):
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


def gate_cmd(gate):
    if gate and gate[0] == "--test":
        return ["cargo", "test", "--test", gate[1], "--"] + list(gate[2:])
    return ["cargo", "test", "--lib", "--"] + list(gate)


def cargo(gate):
    env = dict(os.environ, CARGO_NET_GIT_FETCH_WITH_CLI="true")
    cmd = gate_cmd(gate)
    p = subprocess.run(cmd, cwd=ROOT, env=env, capture_output=True, text=True, timeout=1500)
    return p.returncode, p.stdout + p.stderr


def run(name):
    path_rel, anchor, repl, filters = MUTANTS[name]
    path = os.path.join(ROOT, path_rel)
    pristine = open(path, "rb").read()
    digest = sha(path)
    try:
        src = pristine.decode()
        if src.count(anchor) != 1:
            print(f"FAIL {name}: anchor occurs {src.count(anchor)} times in {path_rel}")
            return False
        rc, out = cargo(filters)
        if rc != 0:
            print(f"FAIL {name}: BASELINE not green\n{out[-2000:]}")
            return False
        print(f"[{name}] baseline GREEN")
        open(path, "w").write(src.replace(anchor, repl))
        rc, out = cargo(filters)
        red = rc != 0 and "FAILED" in out and "panicked" in out
        print(f"[{name}] mutant {'RED (assertion failed)' if red else 'NOT RED'}")
        if not red:
            print(out[-2000:])
            return False
        return True
    finally:
        with open(path, "wb") as f:
            f.write(pristine)
        assert sha(path) == digest, "restore mismatch"


def main():
    args = sys.argv[1:]
    if args == ["--list"]:
        print("\n".join(MUTANTS))
        return 0
    names = args or list(MUTANTS)
    ok = all([run(n) for n in names])
    if ok:
        # RESTORE GREEN: every gate again on the pristine tree
        for n in names:
            rc, _ = cargo(MUTANTS[n][3])
            print(f"[{n}] restore", "GREEN" if rc == 0 else "RED")
            ok = ok and rc == 0
    print("ALL CONTROLS PASS" if ok else "CONTROL FAILURE")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
