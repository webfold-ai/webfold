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
