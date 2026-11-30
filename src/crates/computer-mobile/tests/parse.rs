//! Parser tests. Cases marked "tapflow" are ported from tapflow's
//! `packages/android-agent/src/__tests__/uiTree.test.ts` (MIT, Copyright (c) 2026 tapflow
//! contributors, commit b701b84; see docs/third-party/tapflow-MIT.txt), re-expressed against our schema.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use computer_mobile::perception::{extract_hierarchy, parse_uiautomator, Extracted, MAX_NODES};
use computer_mobile::{Role, Selector, TreeError, TreeOrigin};

fn attrs(over: &[(&str, &str)]) -> String {
    let mut base: Vec<(&str, &str)> = vec![
        ("index", "0"),
        ("text", ""),
        ("resource-id", ""),
        ("class", "android.view.View"),
        ("package", "com.example.app"),
        ("content-desc", ""),
        ("checkable", "false"),
        ("checked", "false"),
        ("clickable", "false"),
        ("enabled", "true"),
        ("focusable", "false"),
        ("focused", "false"),
        ("scrollable", "false"),
        ("long-clickable", "false"),
        ("password", "false"),
        ("selected", "false"),
        ("bounds", "[0,0][0,0]"),
    ];
    for (k, v) in over {
        match base.iter_mut().find(|(bk, _)| bk == k) {
            Some(slot) => slot.1 = v,
            None => base.push((k, v)),
        }
    }
    base.iter()
        .map(|(k, v)| format!("{k}=\"{v}\""))
        .collect::<Vec<_>>()
        .join(" ")
}

fn node(over: &[(&str, &str)]) -> String {
    format!("<node {} />", attrs(over))
}

/// 1080x2400 root, matching a typical portrait emulator.
fn wrap(inner: &str) -> String {
    format!(
        "<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>\n<hierarchy rotation=\"0\">\n<node {}>\n{inner}\n</node>\n</hierarchy>",
        attrs(&[("class", "android.widget.FrameLayout"), ("bounds", "[0,0][1080,2400]")])
    )
}

fn parse(xml: &str) -> computer_mobile::UiTree {
    parse_uiautomator(xml, 411, TreeOrigin::Uiautomator).unwrap()
}

fn round(n: f64) -> f64 {
    (n * 10_000.0).round() / 10_000.0
}

// tapflow: maps a clickable Button to the schema with a 0-1 normalised frame
#[test]
fn a_clickable_button_gets_a_normalised_frame() {
    let t = parse(&wrap(&node(&[
        ("class", "android.widget.Button"),
        ("text", "Login"),
        ("resource-id", "com.example.app:id/login"),
        ("clickable", "true"),
        ("bounds", "[270,1200][810,1350]"),
    ])));
    let n = &t.nodes[0];
    assert_eq!(n.role, Role::Button);
    assert_eq!(n.label, "Login");
    assert_eq!(n.identifier.as_deref(), Some("com.example.app:id/login"));
    assert_eq!(
        (n.frame.x, n.frame.y, n.frame.width, n.frame.height),
        (0.25, 0.5, 0.5, 0.0625)
    );
    assert_eq!((n.px.x1, n.px.y1, n.px.x2, n.px.y2), (270, 1200, 810, 1350));
    assert!(n.enabled && n.clickable);
    assert_eq!(n.class, "android.widget.Button");
    assert_eq!(n.package, "com.example.app");
    assert_eq!(
        (t.display.width, t.display.height, t.display.dpi),
        (1080, 2400, 411)
    );
}

// tapflow: derives the screen size from the root node so landscape dumps normalise correctly
#[test]
fn the_root_node_sets_the_display_in_any_orientation() {
    let xml = format!(
        "<?xml version='1.0'?>\n<hierarchy rotation=\"1\">\n<node {}>\n{}\n</node>\n</hierarchy>",
        attrs(&[
            ("class", "android.widget.FrameLayout"),
            ("bounds", "[0,0][2400,1080]")
        ]),
        node(&[
            ("class", "android.widget.Button"),
            ("text", "OK"),
            ("clickable", "true"),
            ("bounds", "[600,270][1800,810]")
        ])
    );
    let t = parse(&xml);
    let f = t.nodes[0].frame;
    assert_eq!((f.x, f.y, f.width, f.height), (0.25, 0.25, 0.5, 0.5));
    assert_eq!((t.display.width, t.display.height), (2400, 1080));
    assert_eq!(t.display.rotation.quarter_turns(), 1);
}

// tapflow: keeps text-bearing and interactive nodes, drops inert containers and zero-area nodes
#[test]
fn inert_containers_and_zero_area_nodes_are_dropped() {
    let t = parse(&wrap(
        &[
            node(&[
                ("class", "android.widget.LinearLayout"),
                ("bounds", "[0,0][1080,2400]"),
            ]),
            node(&[
                ("class", "android.widget.TextView"),
                ("text", "Welcome"),
                ("bounds", "[0,100][1080,200]"),
            ]),
            node(&[
                ("class", "android.view.View"),
                ("clickable", "true"),
                ("bounds", "[0,300][1080,400]"),
            ]),
            node(&[
                ("class", "android.widget.Button"),
                ("text", "Ghost"),
                ("clickable", "true"),
                ("bounds", "[500,500][500,600]"),
            ]),
        ]
        .join("\n"),
    ));
    let labels: Vec<_> = t.nodes.iter().map(|n| n.label.as_str()).collect();
    assert_eq!(labels, vec!["Welcome", ""]);
    assert_eq!(t.nodes[0].role, Role::Text);
    assert_eq!(t.nodes[1].role, Role::Other);
}

// tapflow: keeps a node that has an id even when neither clickable nor labelled; drops window decor
#[test]
fn an_id_keeps_a_node_but_the_window_decor_is_dropped() {
    let t = parse(&wrap(
        &[
            node(&[
                ("class", "android.widget.SeekBar"),
                ("resource-id", "form.volume"),
                ("focusable", "true"),
                ("bounds", "[27,1089][1053,1205]"),
            ]),
            node(&[
                ("class", "android.view.View"),
                ("resource-id", "tab.form"),
                ("selected", "true"),
                ("bounds", "[0,2127][255,2337]"),
            ]),
            node(&[
                ("class", "android.widget.LinearLayout"),
                ("bounds", "[0,0][1080,2400]"),
            ]),
            node(&[
                ("class", "android.widget.FrameLayout"),
                ("resource-id", "android:id/content"),
                ("bounds", "[0,0][1080,2337]"),
            ]),
            node(&[
                ("class", "android.view.View"),
                ("resource-id", "android:id/navigationBarBackground"),
                ("bounds", "[0,2337][1080,2400]"),
            ]),
            node(&[
                ("class", "android.widget.ProgressBar"),
                ("resource-id", "android:id/progress"),
                ("bounds", "[500,1000][580,1080]"),
            ]),
        ]
        .join("\n"),
    ));
    let got: Vec<_> = t
        .nodes
        .iter()
        .map(|n| (n.identifier.clone().unwrap(), n.role))
        .collect();
    assert_eq!(
        got,
        vec![
            ("form.volume".to_string(), Role::Slider),
            ("tab.form".to_string(), Role::Other),
            ("android:id/progress".to_string(), Role::Other),
        ]
    );
}

// tapflow: never lets a frame reach past the screen by rounding (the 2337/2400 case and 400 random boxes)
#[test]
fn a_frame_never_reaches_past_the_screen_by_rounding() {
    let t = parse(&wrap(&node(&[
        ("class", "android.widget.Button"),
        ("text", "Bottom bar"),
        ("clickable", "true"),
        ("bounds", "[0,2337][1080,2400]"),
    ])));
    assert!(t.nodes[0].frame.y + t.nodes[0].frame.height <= 1.0);
    let mut seed = 7u64;
    let mut rnd = || {
        seed = (seed * 16807) % 2_147_483_647;
        seed as f64 / 2_147_483_647.0
    };
    let rows: Vec<String> = (0..2000)
        .map(|_| {
            let x1 = (rnd() * 1079.0) as i64;
            let y1 = (rnd() * 2399.0) as i64;
            let x2 = x1 + 1 + (rnd() * (1080 - x1) as f64) as i64;
            let y2 = y1 + 1 + (rnd() * (2400 - y1) as f64) as i64;
            node(&[
                ("class", "android.widget.Button"),
                ("text", "b"),
                ("clickable", "true"),
                (
                    "bounds",
                    &format!("[{x1},{y1}][{},{}]", x2.min(1080), y2.min(2400)),
                ),
            ])
        })
        .collect();
    let t = parse(&wrap(&rows.join("\n")));
    assert!(t.nodes.len() > 1900);
    for n in &t.nodes {
        assert!(n.frame.x + n.frame.width <= 1.0, "{:?}", n.frame);
        assert!(n.frame.y + n.frame.height <= 1.0, "{:?}", n.frame);
        assert!(
            n.frame.x >= 0.0 && n.frame.y >= 0.0 && n.frame.width > 0.0 || n.frame.width == 0.0
        );
    }
}

// tapflow: maps the closed role vocabulary from widget classes
#[test]
fn widget_classes_map_to_the_closed_role_vocabulary() {
    let cases = [
        ("android.widget.EditText", Role::Input),
        ("androidx.appcompat.widget.AppCompatEditText", Role::Input),
        ("android.widget.CheckBox", Role::Checkbox),
        ("android.widget.RadioButton", Role::Checkbox),
        ("android.widget.Switch", Role::Switch),
        ("android.widget.ToggleButton", Role::Switch),
        ("android.widget.SeekBar", Role::Slider),
        (
            "com.google.android.material.tabs.TabLayout$TabView",
            Role::Tab,
        ),
        ("android.widget.ImageButton", Role::Button),
        ("android.widget.ImageView", Role::Image),
        ("androidx.recyclerview.widget.RecyclerView", Role::List),
        ("android.widget.ListView", Role::List),
        ("android.widget.ScrollView", Role::List),
        ("android.widget.TextView", Role::Text),
        ("android.view.ViewGroup", Role::Other),
    ];
    let rows: Vec<String> = cases
        .iter()
        .enumerate()
        .map(|(i, (cls, _))| {
            node(&[
                ("class", cls),
                ("text", "x"),
                ("clickable", "true"),
                ("bounds", &format!("[0,{}][100,{}]", i * 100, i * 100 + 50)),
            ])
        })
        .collect();
    let t = parse(&wrap(&rows.join("\n")));
    let roles: Vec<_> = t.nodes.iter().map(|n| n.role).collect();
    assert_eq!(roles, cases.iter().map(|c| c.1).collect::<Vec<_>>());
    let classes: Vec<_> = t.nodes.iter().map(|n| n.class.as_str()).collect();
    assert_eq!(classes, cases.iter().map(|c| c.0).collect::<Vec<_>>());
}

// tapflow: clips partially off-screen bounds into 0-1 and drops fully off-screen nodes
#[test]
fn off_screen_bounds_are_clipped_or_dropped() {
    let t = parse(&wrap(
        &[
            node(&[
                ("class", "android.widget.Button"),
                ("text", "Top"),
                ("clickable", "true"),
                ("bounds", "[0,-100][1080,100]"),
            ]),
            node(&[
                ("class", "android.widget.Button"),
                ("text", "Bottom"),
                ("clickable", "true"),
                ("bounds", "[0,2300][1080,2600]"),
            ]),
            node(&[
                ("class", "android.widget.Button"),
                ("text", "Gone"),
                ("clickable", "true"),
                ("bounds", "[0,2400][1080,2600]"),
            ]),
        ]
        .join("\n"),
    ));
    let labels: Vec<_> = t.nodes.iter().map(|n| n.label.as_str()).collect();
    assert_eq!(labels, vec!["Top", "Bottom"]);
    let f0 = t.nodes[0].frame;
    assert_eq!((f0.x, f0.y, f0.width, f0.height), (0.0, 0.0, 1.0, 0.0416));
    let f1 = t.nodes[1].frame;
    assert_eq!(
        (f1.x, f1.y, f1.width, f1.height),
        (0.0, round(2300.0 / 2400.0), 1.0, 0.0417)
    );
    assert_eq!((t.nodes[0].px.y1, t.nodes[1].px.y2), (0, 2400));
}

// tapflow: falls back to content-desc when text is empty and omits empty identifiers
#[test]
fn content_description_labels_a_node_without_text() {
    let t = parse(&wrap(&node(&[
        ("class", "android.widget.ImageButton"),
        ("content-desc", "Open menu"),
        ("clickable", "true"),
        ("bounds", "[0,0][108,108]"),
    ])));
    assert_eq!(t.nodes[0].label, "Open menu");
    assert_eq!(t.nodes[0].identifier, None);
}

// tapflow: decodes XML entities in text and content-desc
#[test]
fn xml_entities_in_text_are_decoded() {
    let t = parse(&wrap(&node(&[
        ("class", "android.widget.TextView"),
        ("text", "Tom &amp; Jerry &lt;3 &quot;hi&quot; &#x41;&#66;"),
        ("bounds", "[0,0][500,100]"),
    ])));
    assert_eq!(t.nodes[0].label, "Tom & Jerry <3 \"hi\" AB");
}

// tapflow: reflects enabled="false"
#[test]
fn a_disabled_node_says_so() {
    let t = parse(&wrap(&node(&[
        ("class", "android.widget.Button"),
        ("text", "Pay"),
        ("clickable", "true"),
        ("enabled", "false"),
        ("bounds", "[0,0][500,100]"),
    ])));
    assert!(!t.nodes[0].enabled);
}

// tapflow: throws on output that is not a uiautomator hierarchy
#[test]
fn output_that_is_not_a_hierarchy_is_an_error_not_an_empty_tree() {
    for bad in [
        "ERROR: could not get idle state.",
        "",
        "   \n",
        "<html></html>",
    ] {
        match parse_uiautomator(bad, 411, TreeOrigin::Uiautomator) {
            Err(TreeError::NotAHierarchy(m)) => assert!(!m.is_empty()),
            other => panic!("{bad:?} -> {other:?}"),
        }
    }
}

#[test]
fn a_hierarchy_with_no_node_or_no_bounds_is_an_error() {
    assert!(matches!(
        parse_uiautomator(
            "<hierarchy rotation=\"0\"></hierarchy>",
            411,
            TreeOrigin::Uiautomator
        ),
        Err(TreeError::Parse(_))
    ));
    let xml = format!(
        "<hierarchy rotation=\"0\">{}</hierarchy>",
        node(&[
            ("class", "android.widget.Button"),
            ("text", "x"),
            ("clickable", "true"),
            ("bounds", "[0,0][0,0]")
        ])
    );
    assert_eq!(
        parse_uiautomator(&xml, 411, TreeOrigin::Uiautomator),
        Err(TreeError::NoUsableBounds)
    );
}

#[test]
fn malformed_xml_is_a_parse_error() {
    let xml = format!(
        "<hierarchy rotation=\"0\"><node {}>",
        attrs(&[("bounds", "[0,0][10,10]")])
    );
    // An unclosed document is tolerated by the reader until EOF; a mismatched tag is not.
    let bad = format!("{xml}</wrong></hierarchy>");
    assert!(matches!(
        parse_uiautomator(&bad, 411, TreeOrigin::Uiautomator),
        Err(TreeError::Parse(_))
    ));
}

#[test]
fn a_password_fields_text_is_never_returned() {
    let t = parse(&wrap(&node(&[
        ("class", "android.widget.EditText"),
        ("text", "hunter2-secret"),
        ("content-desc", "hunter2-too"),
        ("hint", "Password"),
        ("password", "true"),
        ("clickable", "true"),
        ("bounds", "[0,0][500,100]"),
    ])));
    let n = &t.nodes[0];
    assert_eq!(n.label, "");
    assert_eq!(n.placeholder, None);
    assert!(!serde_json::to_string(&t).unwrap().contains("hunter2"));
}

#[test]
fn hostile_dumps_are_bounded() {
    // Too many nodes: refused whole, not truncated.
    let rows: Vec<String> = (0..MAX_NODES + 1)
        .map(|_| {
            node(&[
                ("class", "android.widget.Button"),
                ("text", "x"),
                ("clickable", "true"),
                ("bounds", "[0,0][10,10]"),
            ])
        })
        .collect();
    assert!(matches!(
        parse_uiautomator(&wrap(&rows.join("")), 411, TreeOrigin::Uiautomator),
        Err(TreeError::Parse(m)) if m.contains("more than")
    ));
    // Too large.
    let big = format!("<hierarchy>{}</hierarchy>", " ".repeat(9 * 1024 * 1024));
    assert!(matches!(
        parse_uiautomator(&big, 411, TreeOrigin::Uiautomator),
        Err(TreeError::Parse(_))
    ));
    // Huge text is truncated, not stored.
    let long = "A".repeat(100_000);
    let t = parse(&wrap(&node(&[
        ("class", "android.widget.TextView"),
        ("text", &long),
        ("bounds", "[0,0][10,10]"),
    ])));
    assert_eq!(t.nodes[0].label.chars().count(), 1024);
    // Entities are not expanded beyond the five and character references (no billion laughs).
    let xml = "<?xml version='1.0'?><!DOCTYPE hierarchy [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;&a;&a;&a;&a;\">]><hierarchy rotation=\"0\"><node text=\"&b;\" class=\"android.widget.TextView\" bounds=\"[0,0][10,10]\"/></hierarchy>";
    let r = parse_uiautomator(xml, 411, TreeOrigin::Uiautomator);
    if let Ok(t) = r {
        assert!(t.nodes.iter().all(|n| n.label.len() < 100));
    }
    // A node's attributes cannot smuggle structure: markup in text is just text.
    let t = parse(&wrap(&node(&[
        ("class", "android.widget.TextView"),
        ("text", "&lt;node bounds=&quot;[0,0][1,1]&quot;/&gt;"),
        ("bounds", "[0,0][10,10]"),
    ])));
    assert_eq!(t.nodes.len(), 1);
}

#[test]
fn a_realistic_dump_reads_as_a_login_screen() {
    let xml = include_str!("fixtures/login_screen.xml");
    let t = parse_uiautomator(xml, 411, TreeOrigin::Uiautomator).unwrap();
    // Document order, decor dropped, the scroll container kept (scrollable + id).
    let ids: Vec<_> = t
        .nodes
        .iter()
        .map(|n| n.identifier.clone().unwrap_or_default())
        .collect();
    assert_eq!(
        ids,
        vec![
            "com.example.app:id/title",
            "com.example.app:id/email",
            "com.example.app:id/password",
            "com.example.app:id/remember",
            "com.example.app:id/login",
            "com.example.app:id/delete",
            "com.example.app:id/feed",
        ]
    );
    let by = |sel: Selector| t.find(&sel).map(|n| n.index).collect::<Vec<_>>();
    assert_eq!(
        by(Selector {
            label: Some("Log in".into()),
            ..Selector::default()
        }),
        vec![4]
    );
    assert_eq!(
        by(Selector {
            role: Some(Role::Input),
            ..Selector::default()
        }),
        vec![1, 2]
    );
    let email = &t.nodes[1];
    assert_eq!(
        (email.placeholder.as_deref(), email.focused, email.clickable),
        (Some("Email"), true, true)
    );
    let password = &t.nodes[2];
    assert_eq!(
        (password.label.as_str(), password.placeholder.as_deref()),
        ("", None)
    );
    assert!(t.nodes[3].checked && t.nodes[3].role == Role::Checkbox);
    assert!(!t.nodes[5].enabled);
    assert!(t.nodes[6].scrollable && t.nodes[6].role == Role::List);
}

#[test]
fn dump_output_is_cut_down_to_the_hierarchy() {
    let xml = include_str!("fixtures/login_screen.xml");
    let with_trailer = format!("{xml}\nUI hierchary dumped to: /dev/tty\n");
    match extract_hierarchy(&with_trailer) {
        Extracted::Hierarchy(h) => {
            assert!(h.starts_with("<?xml") && h.ends_with("</hierarchy>"));
            assert!(!h.contains("dumped to"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        extract_hierarchy("TAPFLOW_UIDUMP_UNSUPPORTED java.lang.ClassNotFoundException"),
        Extracted::Unsupported
    );
    assert!(matches!(
        extract_hierarchy("ERROR java.lang.IllegalStateException: boom"),
        Extracted::HelperError(m) if m.starts_with("ERROR")
    ));
    assert!(matches!(
        extract_hierarchy("ERROR: could not get idle state."),
        Extracted::HelperError(_)
    ));
    assert!(matches!(extract_hierarchy(""), Extracted::Other(m) if m == "(empty output)"));
    assert!(matches!(
        extract_hierarchy("<hierarchy rotation=\"0\"><node"),
        Extracted::Other(m) if m.contains("cut short")
    ));
}
