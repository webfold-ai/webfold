//! D4 frames: the bounded frame-tree traversal — the frame-edge guard's authority,
//! depth and loop bounds, the count and byte bounds, the named refusal of each,
//! and the case 39 target.
//!
//! Case 39 (`https://ui.kws3.media/v4/?path=/docs/forms-timepicker--docs`) has its
//! requested content in a same-origin child frame. Its contract is read from
//! `tests/fixtures/review/repairs/recovery-native-trace/contracts.json` (case 39), and
//! its frame evidence from the recorded capture that contract cites:
//! `tests/fixtures/review/repairs/empty-fresh1/root/frames/0039/receipt.json` (frame
//! URL `.../v4/iframe.html?viewMode=docs&id=forms-timepicker--docs`, retained html
//! and visible text), with the client shell the case starts from at
//! `tests/fixtures/review/live-pages/static/page-39/input.html`.
//!
//! Every test below reads that recorded evidence or names one of the production
//! refusals. The negative control for the whole file is
//! `frame_edge_guard_refuses_every_unauthorised_deep_and_cyclic_edge`: replacing
//! `frames::edge_admissible` with an unconditional `Ok(())` turns that test red at
//! its own diagnostic.

use std::collections::BTreeSet;
use webfold::acquisition::coordinator::select_frames;
use webfold::acquisition::frames::{
    check_frame_target, check_frames, edge_admissible, target_visible, FrameAuthority, FrameEdge,
    FrameObservation, FramePlan, FramePolicy, FrameRefusal, FrameTree,
};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/review");

/// The requested root URL of case 39.
const CASE_39_ROOT: &str = "https://ui.kws3.media/v4/?path=/docs/forms-timepicker--docs";
/// The root frame id the recorded case 39 tree is walked from.
const ROOT_ID: &str = "root-frame";
/// The same-origin child frame that carries case 39's content, as `receipt.json` records it.
const CASE_39_FRAME_URL: &str =
    "https://ui.kws3.media/v4/iframe.html?viewMode=docs&id=forms-timepicker--docs";

/// The literals the case 39 contract requires, in the order that contract lists them.
const CASE_39_REQUIRED: &[&str] = &[
    "Timepicker component that allows you to select time.",
    "value",
    "style",
    "class",
    "placeholder",
    "disabled",
    "time_24hr",
    "min_time",
    "max_time",
    "options",
    "ui_color",
    "color",
    "readonly",
    "timeChange",
    "ready",
    "open",
    "close",
    "Native input change event",
    "Import the SCSS",
    "Timepicker.scss",
    "@use",
];

/// The literal the case 39 contract forbids from visible text.
const CASE_39_FORBIDDEN: &str = "No Preview";

fn recorded(path: &str) -> String {
    std::fs::read_to_string(format!("{ROOT}/{path}")).expect("recorded evidence is readable")
}

/// The case 39 policy: one level of child frames, four retained frames, 2 MiB, and
/// the contract's required literals.
fn case_39_policy() -> FramePolicy {
    FramePolicy::requiring(
        1,
        4,
        2 * 1024 * 1024,
        CASE_39_REQUIRED.iter().map(|l| (*l).to_string()),
    )
}

/// The recorded case 39 child frame, read from the capture its contract cites.
fn case_39_frame() -> FrameObservation {
    FrameObservation::new(
        "frame-0039",
        ROOT_ID,
        CASE_39_FRAME_URL,
        recorded("repairs/empty-fresh1/root/frames/0039/rendered.html"),
        recorded("repairs/empty-fresh1/root/frames/0039/after-visible.txt"),
    )
}

/// One child edge with the given identity, URL and content.
fn child(id: &str, parent: &str, url: &str, text: &str) -> FrameObservation {
    FrameObservation::new(id, parent, url, "<p>frame</p>", text)
}

/// Assert one named refusal, with the name in the message so a red run attributes it.
fn assert_refused<T: std::fmt::Debug>(
    result: Result<T, FrameRefusal>,
    expected: FrameRefusal,
    what: &str,
) {
    match result {
        Ok(plan) => panic!("{what}: expected {}, got a plan {plan:?}", expected.name()),
        Err(refusal) => assert_eq!(
            refusal,
            expected,
            "{what}: expected refusal {}, got {}",
            expected.name(),
            refusal.name()
        ),
    }
}

/// The traversal keeps the case 39 content: the frame is same-origin, one level
/// deep, and every literal its contract requires is in the retained frame text.
#[test]
fn frame_traversal_retains_the_case_39_evidence_frame_and_its_target() {
    let frame = case_39_frame();
    let policy = case_39_policy();
    let plan = check_frames(
        &FrameTree {
            root_url: CASE_39_ROOT,
            root_id: ROOT_ID,
            children: std::slice::from_ref(&frame),
        },
        &policy,
    )
    .expect("the recorded case 39 frame is same-origin and within every bound");

    assert_eq!(plan.retained.len(), 1, "the case 39 frame was not retained");
    assert_eq!(plan.excluded.len(), 0, "{:?}", plan.excluded);
    assert_eq!(plan.retained[0].url, CASE_39_FRAME_URL);
    assert_eq!(
        plan.retained[0].depth, 1,
        "a top-level child sits at depth 1"
    );
    assert_eq!(
        plan.retained[0].bytes,
        frame.html.len() + frame.text.len(),
        "the retained byte count is not this frame's html plus text"
    );
    assert_eq!(plan.bytes, plan.retained[0].bytes);
    // The retained frame is the case 39 target: every literal its contract names
    // is in the recorded frame text (the per-literal binding is the next test).
    assert_eq!(
        check_frame_target(&plan, &policy),
        Ok(()),
        "the recorded case 39 frame did not satisfy the contract"
    );
}

/// The case 39 positive case, kept apart from the traversal so a failure names the
/// content and not the bound.
#[test]
fn frame_target_holds_for_every_case_39_contract_literal() {
    let frame = case_39_frame();
    let policy = case_39_policy();
    let plan = check_frames(
        &FrameTree {
            root_url: CASE_39_ROOT,
            root_id: ROOT_ID,
            children: std::slice::from_ref(&frame),
        },
        &policy,
    )
    .expect("the recorded case 39 frame is within every bound");
    assert_eq!(
        check_frame_target(&plan, &policy),
        Ok(()),
        "the recorded case 39 frame text does not satisfy the contract"
    );
    // Every literal is bound to the frozen contract, not to this test's copy of it.
    let contract = recorded("repairs/recovery-native-trace/contracts.json");
    for literal in CASE_39_REQUIRED {
        assert!(
            contract.contains(&format!("\"value\": \"{literal}\"")),
            "case 39 contract no longer requires {literal:?}"
        );
        let single = FramePolicy::requiring(1, 4, 2 * 1024 * 1024, [literal.to_string()]);
        assert!(
            target_visible(&plan, &single),
            "{literal:?} is not required"
        );
        let stripped = frame.text.replace(literal, "");
        assert!(
            !stripped.contains(literal),
            "{literal:?}: removing it left the literal present, so the negative \
             case below would not isolate the requirement"
        );
        let without = FramePlan {
            retained: vec![webfold::acquisition::frames::RetainedFrame {
                url: frame.url.clone(),
                html: frame.html.clone(),
                text: stripped.clone(),
                depth: 1,
                bytes: frame.html.len() + stripped.len(),
            }],
            excluded: Vec::new(),
            bytes: frame.html.len() + stripped.len(),
        };
        assert!(
            !target_visible(&without, &single),
            "{literal:?} was not required: the stripped frame still passed"
        );
    }
    // The CSS-hidden placeholder the contract forbids from visible text is absent
    // from the retained text while still present in the retained html.
    assert!(
        !frame.text.contains(CASE_39_FORBIDDEN),
        "the recorded visible text already carries the forbidden placeholder"
    );
    assert!(
        frame.html.contains(CASE_39_FORBIDDEN),
        "the forbidden placeholder is not in the recorded html either"
    );
}

/// The negative control for the whole traversal. Each refused edge names the bound
/// that refused it, and disabling `edge_admissible` admits every one of them.
#[test]
fn frame_edge_guard_refuses_every_unauthorised_deep_and_cyclic_edge() {
    let root = FrameAuthority::of(CASE_39_ROOT).expect("the case 39 root is https");
    let policy = FramePolicy::new(2, 4, 1 << 20);
    let traversed: BTreeSet<String> = ["frame-1".to_string()].into_iter().collect();

    // Authority: another host, another port, and a scheme downgrade are all
    // cross-origin for this root, and a non-http scheme is refused before that.
    for (url, expected) in [
        (
            "https://evil.example/v4/iframe.html",
            FrameRefusal::CrossOriginFrame,
        ),
        (
            "https://ui.kws3.media:8443/v4/iframe.html",
            FrameRefusal::CrossOriginFrame,
        ),
        (
            "http://ui.kws3.media/v4/iframe.html",
            FrameRefusal::CrossOriginFrame,
        ),
        ("about:blank", FrameRefusal::NonHttpFrameUrl),
        ("data:text/html,<p>x</p>", FrameRefusal::NonHttpFrameUrl),
        (
            "https://ui.kws3.media\n/v4/iframe.html",
            FrameRefusal::NonHttpFrameUrl,
        ),
        ("https:///v4/iframe.html", FrameRefusal::MalformedFrameUrl),
        (
            "https://ui.kws3.media:0/v4/iframe.html",
            FrameRefusal::MalformedFrameUrl,
        ),
    ] {
        let edge = FrameEdge {
            id: "frame-x".to_string(),
            parent: ROOT_ID.to_string(),
            url: url.to_string(),
            depth: 1,
        };
        assert_refused(
            edge_admissible(&edge, &policy, &root, &traversed),
            expected,
            &format!("edge {url:?}"),
        );
    }

    // Depth: an edge one level past the policy's `max_depth` is refused, and the
    // last admitted depth is not.
    for (depth, admitted) in [(2usize, true), (3, false), (9, false)] {
        let edge = FrameEdge {
            id: format!("frame-depth-{depth}"),
            parent: ROOT_ID.to_string(),
            url: CASE_39_FRAME_URL.to_string(),
            depth,
        };
        let verdict = edge_admissible(&edge, &policy, &root, &traversed);
        if admitted {
            assert_eq!(verdict, Ok(()), "depth {depth} should be admitted");
        } else {
            assert_refused(
                verdict,
                FrameRefusal::FrameDepthExceeded,
                &format!("depth {depth}"),
            );
        }
    }

    // Loop: a frame that is its own parent, and a frame id already traversed.
    let self_parent = FrameEdge {
        id: "frame-loop".to_string(),
        parent: "frame-loop".to_string(),
        url: CASE_39_FRAME_URL.to_string(),
        depth: 1,
    };
    assert_refused(
        edge_admissible(&self_parent, &policy, &root, &traversed),
        FrameRefusal::FrameLoop,
        "a frame that is its own parent",
    );
    let repeat = FrameEdge {
        id: "frame-1".to_string(),
        parent: ROOT_ID.to_string(),
        url: CASE_39_FRAME_URL.to_string(),
        depth: 1,
    };
    assert_refused(
        edge_admissible(&repeat, &policy, &root, &traversed),
        FrameRefusal::FrameLoop,
        "a frame id already traversed",
    );

    // The same refusals through the traversal, where a refused child also carries
    // its descendants under the same refusal.
    let children = vec![
        child("frame-1", ROOT_ID, CASE_39_FRAME_URL, "Timepicker"),
        child("frame-loop", "frame-loop", CASE_39_FRAME_URL, "cycle"),
        child("frame-deep", "frame-1", CASE_39_FRAME_URL, "nested"),
        child("frame-x", ROOT_ID, "https://evil.example/x", "off-origin"),
        child(
            "frame-x-child",
            "frame-x",
            "https://evil.example/x",
            "off-origin child",
        ),
        child(
            "frame-orphan",
            "frame-never-observed",
            CASE_39_FRAME_URL,
            "orphan",
        ),
        child("frame-1", ROOT_ID, CASE_39_FRAME_URL, "frame-1 again"),
    ];
    let shallow = FramePolicy::new(1, 4, 1 << 20);
    let plan = check_frames(
        &FrameTree {
            root_url: CASE_39_ROOT,
            root_id: ROOT_ID,
            children: &children,
        },
        &shallow,
    )
    .expect("per-edge refusals are values, not a traversal abort");
    assert_eq!(
        plan.retained.iter().map(|f| f.depth).collect::<Vec<_>>(),
        vec![1],
        "only the same-origin top-level frame is retained"
    );
    assert_eq!(plan.exclusion("frame-loop"), Some(FrameRefusal::FrameLoop));
    assert_eq!(
        plan.exclusion("frame-deep"),
        Some(FrameRefusal::FrameDepthExceeded),
        "a frame nested under a retained frame past max_depth is not refused by depth"
    );
    assert_eq!(
        plan.exclusion("frame-x"),
        Some(FrameRefusal::CrossOriginFrame)
    );
    assert_eq!(
        plan.exclusion("frame-x-child"),
        Some(FrameRefusal::CrossOriginFrame),
        "an excluded subtree's descendants do not carry the edge's refusal"
    );
    assert_eq!(
        plan.exclusion("frame-orphan"),
        Some(FrameRefusal::UnknownParentFrame)
    );
    assert_eq!(
        plan.exclusion("frame-1"),
        Some(FrameRefusal::FrameLoop),
        "a frame id already traversed is not refused by the loop bound"
    );
}

/// The size bounds end the traversal with the `Err` that names them, and no bound
/// is widened by being left at zero.
#[test]
fn frame_count_and_byte_bounds_end_the_traversal_by_name() {
    let children: Vec<FrameObservation> = (0..4)
        .map(|i| {
            child(
                &format!("frame-{i}"),
                ROOT_ID,
                CASE_39_FRAME_URL,
                "Timepicker",
            )
        })
        .collect();
    let tree = FrameTree {
        root_url: CASE_39_ROOT,
        root_id: ROOT_ID,
        children: &children,
    };
    // The bound that is one frame short of the four observed children aborts.
    assert_refused(
        check_frames(&tree, &FramePolicy::new(1, 3, 1 << 20)),
        FrameRefusal::FrameCountExceeded,
        "a fourth frame under a count bound of three",
    );
    assert_refused(
        check_frames(&tree, &FramePolicy::new(1, 0, 1 << 20)),
        FrameRefusal::FrameCountExceeded,
        "a zero count bound",
    );
    // Four frames of 16 bytes each (12 html + 4 text) against a byte bound of 20.
    let small: Vec<FrameObservation> = (0..4)
        .map(|i| child(&format!("f-{i}"), ROOT_ID, CASE_39_FRAME_URL, "1234"))
        .collect();
    let small_tree = FrameTree {
        root_url: CASE_39_ROOT,
        root_id: ROOT_ID,
        children: &small,
    };
    let frame_bytes = "<p>frame</p>".len() + "1234".len();
    assert_refused(
        check_frames(&small_tree, &FramePolicy::new(1, 8, 4 * frame_bytes - 1)),
        FrameRefusal::FrameByteBudgetExceeded,
        "a byte bound one byte short of the retained total",
    );
    assert_refused(
        check_frames(&small_tree, &FramePolicy::new(1, 8, 0)),
        FrameRefusal::FrameByteBudgetExceeded,
        "a zero byte bound",
    );
    // The bound is exact, not off by one: the same four frames at the exact total.
    let exact = check_frames(&small_tree, &FramePolicy::new(1, 8, 4 * frame_bytes))
        .expect("the exact retained total is within the bound");
    assert_eq!(exact.bytes, 4 * frame_bytes);
    assert_eq!(exact.retained.len(), 4);
}

/// The requested-content decision: the frozen client shell the case starts from
/// carries none of the frame's content, and a blank frame names no target.
#[test]
fn frame_target_refuses_the_frozen_client_shell_and_a_blank_frame() {
    let shell = recorded("live-pages/static/page-39/input.html");
    let policy = case_39_policy();
    let frame = FrameObservation::new(
        "frame-39",
        ROOT_ID,
        CASE_39_FRAME_URL,
        shell.clone(),
        &shell,
    );
    let plan = check_frames(
        &FrameTree {
            root_url: CASE_39_ROOT,
            root_id: ROOT_ID,
            children: std::slice::from_ref(&frame),
        },
        &policy,
    )
    .expect("the shell is same-origin and within every bound");
    assert_eq!(
        plan.retained.len(),
        1,
        "the frozen shell frame was not retained"
    );
    assert!(!target_visible(&plan, &policy));
    assert_refused(
        check_frame_target(&plan, &policy),
        FrameRefusal::FrameTargetAbsent,
        "the frozen case 39 client shell",
    );
    // A frame with no text at all is the stable-empty control, and it is a
    // different refusal from text that lacks the target.
    for blank in ["", "   \n\t "] {
        let empty = check_frames(
            &FrameTree {
                root_url: CASE_39_ROOT,
                root_id: ROOT_ID,
                children: std::slice::from_ref(&child(
                    "frame-blank",
                    ROOT_ID,
                    CASE_39_FRAME_URL,
                    blank,
                )),
            },
            &policy,
        )
        .expect("a blank frame is still a same-origin edge");
        assert_refused(
            check_frame_target(&empty, &policy),
            FrameRefusal::StableEmptyFrameText,
            &format!("blank frame {blank:?}"),
        );
    }
    // A policy naming no target admits nothing, so the check fails closed.
    let untargeted = FramePolicy::new(1, 4, 1 << 20);
    let plan = check_frames(
        &FrameTree {
            root_url: CASE_39_ROOT,
            root_id: ROOT_ID,
            children: std::slice::from_ref(&child(
                "frame-any",
                ROOT_ID,
                CASE_39_FRAME_URL,
                "any text at all",
            )),
        },
        &untargeted,
    )
    .expect("within bounds");
    assert!(!target_visible(&plan, &untargeted));
    assert_refused(
        check_frame_target(&plan, &untargeted),
        FrameRefusal::FrameTargetAbsent,
        "a policy that names no target",
    );
}

/// The coordinator derives the authority from the requested root and refuses a
/// root that is not `http`/`https` before any edge is examined.
#[test]
fn frame_plan_from_the_coordinator_binds_the_root_authority() {
    let policy = case_39_policy();
    let frame = case_39_frame();
    let plan = select_frames(CASE_39_ROOT, ROOT_ID, std::slice::from_ref(&frame), &policy)
        .expect("the recorded case 39 frame is within every bound");
    assert_eq!(plan.retained.len(), 1);
    assert_eq!(check_frame_target(&plan, &policy), Ok(()));

    // The same frame under a different requested root is cross-origin for it: the
    // edge is refused by name and nothing is retained.
    let other = select_frames(
        "https://other.example/v4/",
        ROOT_ID,
        std::slice::from_ref(&frame),
        &policy,
    )
    .expect("a per-edge refusal is a value in the plan, not a traversal abort");
    assert_eq!(
        other.retained.len(),
        0,
        "a cross-origin frame was retained: {:?}",
        other
            .retained
            .iter()
            .map(|f| f.url.as_str())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        other.exclusion("frame-0039"),
        Some(FrameRefusal::CrossOriginFrame),
        "the case 39 frame under another root was not refused by authority"
    );
    assert_refused(
        check_frame_target(&other, &policy),
        FrameRefusal::StableEmptyFrameText,
        "a plan that retained no text at all",
    );
    for root in [
        "about:blank",
        "file:///tmp/page.html",
        "ftp://ui.kws3.media/v4/",
    ] {
        assert_refused(
            select_frames(root, ROOT_ID, std::slice::from_ref(&frame), &policy).map(|_| ()),
            FrameRefusal::NonHttpFrameUrl,
            &format!("root {root:?}"),
        );
    }
}
