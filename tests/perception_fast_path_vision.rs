//! The DeskDive port, webfold half: fast path first, vision only where the tree is silent.
//!
//! One test per proof line in the parent spec: both paths on one target with their latencies and
//! the escalation record; the fast path right with zero model calls; the fast path silent and
//! vision answering with the act landing on the node it named; the shared refusal vocabulary;
//! receipts and their chain; region capture; and the measured cost in the tool descriptions.

use webfold::a11y::ax_tree;
use webfold::css::{collect_stylesheet, Stylesheet};
use webfold::dom::Document;
use webfold::headless::build_dom_tree;
use webfold::layout::layout_page_with_geometry;
use webfold::perception::{
    capture_region, measure_fast_path, observe, resolve_act, tool_specs, EscalationReason,
    Grounding, ObservationPath, ObserveRequest, ReceiptChain, ReceiptError, ReceiptFacts, Refusal,
    Region, Revision, ScriptedVision, Spend, ToolCost, UnavailableVision, VisionAnswer,
    VisionError,
};

fn page(body: &str) -> (Document, Stylesheet) {
    let doc = build_dom_tree(
        &format!(
            "<html lang=\"en\"><head><title>Perception</title></head><body>{body}</body></html>"
        ),
        "http://t/",
    );
    let sheet = collect_stylesheet(&doc);
    (doc, sheet)
}

fn answer(node_id: Option<&str>, coordinates: Option<(f64, f64)>) -> VisionAnswer {
    VisionAnswer {
        node_id: node_id.map(str::to_string),
        coordinates,
        text: "what the model read".to_string(),
        served_by: "scripted-vision".to_string(),
        prompt_tokens: 12,
        completion_tokens: 3,
        micros: Some(7),
    }
}

fn small_request(instruction: &str) -> ObserveRequest<'_> {
    ObserveRequest::new(instruction)
        .region(Region::new(0.0, 0.0, 640.0, 480.0))
        .viewport(640, 480)
}

/// Proof 2: the fast path is right, so the vision path is never called and the cost receipt
/// shows zero model calls.
#[test]
fn fast_path_answers_first_and_vision_is_never_called() {
    let (doc, sheet) = page("<button id=\"save\">Save</button>");
    let mut vision = ScriptedVision::default();
    let mut chain = ReceiptChain::new();

    let obs = observe(
        &doc,
        &sheet,
        &small_request("press save"),
        &mut vision,
        &mut chain,
    );

    assert_eq!(obs.path, ObservationPath::Structural);
    assert_eq!(
        vision.calls(),
        0,
        "the fast path answered; no model was asked"
    );
    assert_eq!(obs.receipt.spend.model_calls, 0);
    assert_eq!(obs.receipt.served_by, None);
    assert!(obs.escalation.is_none(), "nothing escalated");
    assert!(obs.refusal.is_none());
    let grounding = obs.grounding.as_ref().expect("a grounded node");
    assert!(matches!(grounding, Grounding::Node { .. }));
    assert!(obs.receipt.latency.structural_ms >= 0.0);
    assert_eq!(obs.receipt.latency.vision_ms, 0.0);
    assert!(chain.verify(std::slice::from_ref(&obs.receipt)).is_ok());

    let json = obs.to_json();
    assert_eq!(json["path"], "structural");
    assert_eq!(json["receipt"]["spend"]["model_calls"], 0);
    assert_eq!(json["receipt"]["path"], "structural");
}

/// Proof 1 and 3: the same target, both paths. The fast path sees the drawn region but has no
/// actionable handle; the escalation names why; vision answers with the node id; the act lands
/// on that node and carries no coordinates.
#[test]
fn fast_path_silent_escalates_once_and_the_act_lands_on_the_vision_node() {
    let (doc, sheet) = page("<div id=\"chart\" role=\"img\" aria-label=\"a bar chart\">bars</div>");
    let chart = doc.get_element_by_id("chart").expect("fixture id");
    let chart_id = format!("ax:{chart}");
    let mut vision = ScriptedVision::new(vec![Ok(answer(Some(&chart_id), None))]);
    let mut chain = ReceiptChain::new();

    let obs = observe(
        &doc,
        &sheet,
        &small_request("read the chart"),
        &mut vision,
        &mut chain,
    );

    // The fast path saw the node but could not act on it.
    assert!(obs.nodes.iter().any(|n| n.role == "img"));
    assert!(!obs.nodes.iter().any(|n| n.actionable));
    // One escalation, one model call.
    assert_eq!(vision.calls(), 1, "escalated exactly once");
    let escalation = obs.escalation.expect("the escalation is recorded");
    assert_eq!(escalation.from, ObservationPath::Structural);
    assert_eq!(escalation.to, ObservationPath::Vision);
    assert_eq!(escalation.reason, EscalationReason::NoActionableNode);
    // The vision path answered, in the fast path's terms.
    assert_eq!(obs.path, ObservationPath::Vision);
    assert_eq!(obs.receipt.spend.model_calls, 1);
    assert_eq!(obs.receipt.served_by.as_deref(), Some("scripted-vision"));
    let grounding = obs.grounding.expect("grounded");
    assert_eq!(grounding.node_id(), Some(chart_id.as_str()));
    // Both paths' latencies are on the one receipt.
    assert!(obs.receipt.latency.structural_ms >= 0.0);
    assert!(obs.receipt.latency.capture_ms >= 0.0);
    assert!(obs.receipt.latency.vision_ms >= 0.0);

    let act =
        resolve_act(&doc, &sheet, &grounding, obs.revision, (640, 480)).expect("the act resolves");
    assert_eq!(act.node_id.as_deref(), Some(chart_id.as_str()));
    assert_eq!(act.element, Some(chart));
    assert!(
        act.coordinates.is_none(),
        "a node-grounded act needs no coordinates"
    );
}

/// Proof 4: the vision path refuses in the same vocabulary as the fast path, and the act names
/// the same failure for the same node id.
#[test]
fn refusal_vocabulary_is_shared_between_paths() {
    let (doc, sheet) = page("<button>Save</button>");
    let tree = ax_tree(&doc, &sheet);
    let rects = layout_page_with_geometry(&doc, 640, 480).1;
    let region = Region::new(0.0, 0.0, 640.0, 480.0);
    let missing = "ax:9999";

    let refused = webfold::perception::ground(&answer(Some(missing), None), &tree, &rects, region)
        .expect_err("an id that is not in the tree is refused");
    assert_eq!(refused, Refusal::NotFound(missing.to_string()));

    let act_refused = resolve_act(
        &doc,
        &sheet,
        &Grounding::Node {
            node_id: missing.to_string(),
            element: None,
            role: "button".to_string(),
            name: "Save".to_string(),
            rect: None,
        },
        Revision::of(&tree),
        (640, 480),
    )
    .expect_err("the act refuses the same id");
    assert_eq!(act_refused, refused);
    assert_eq!(act_refused.code(), "not_found");
}

/// A stale tree is refused before any node lookup: re-observe, do not act.
#[test]
fn act_refuses_a_changed_tree() {
    let (doc, sheet) = page("<button id=\"save\">Save</button>");
    let mut vision = ScriptedVision::default();
    let mut chain = ReceiptChain::new();
    let obs = observe(
        &doc,
        &sheet,
        &small_request("press save"),
        &mut vision,
        &mut chain,
    );
    let grounding = obs.grounding.expect("grounded");

    let (changed, changed_sheet) = page("<button id=\"save\">Save</button><button>Other</button>");
    let refused = resolve_act(
        &changed,
        &changed_sheet,
        &grounding,
        obs.revision,
        (640, 480),
    )
    .expect_err("a changed tree is stale");
    match refused {
        Refusal::StaleRevision { expected, found } => {
            assert_eq!(expected, obs.revision.0);
            assert_ne!(found, expected);
        }
        other => panic!("expected stale_revision, got {other:?}"),
    }
}

/// Coordinates are a fallback, never a shortcut: an answer that names a node is grounded to the
/// node even when it also gives a point, and a point-only answer is the one case that keeps
/// coordinates.
#[test]
fn coordinates_only_when_the_tree_knows_nothing() {
    let (doc, sheet) = page("<button id=\"save\">Save</button>");
    let tree = ax_tree(&doc, &sheet);
    let rects = layout_page_with_geometry(&doc, 640, 480).1;
    let region = Region::new(0.0, 0.0, 640.0, 480.0);
    let save = doc.get_element_by_id("save").expect("fixture id");
    let save_id = format!("ax:{save}");

    let both = answer(Some(&save_id), Some((1.0, 1.0)));
    let grounded = webfold::perception::ground(&both, &tree, &rects, region).expect("grounded");
    assert!(matches!(&grounded, Grounding::Node { .. }));
    let act = resolve_act(&doc, &sheet, &grounded, Revision::of(&tree), (640, 480)).unwrap();
    assert!(act.coordinates.is_none(), "the tree knew the element");

    let point_only = answer(None, Some((1.0, 1.0)));
    let grounded =
        webfold::perception::ground(&point_only, &tree, &rects, region).expect("grounded");
    assert!(matches!(&grounded, Grounding::Point { .. }));
    let act = resolve_act(&doc, &sheet, &grounded, Revision::of(&tree), (640, 480)).unwrap();
    assert_eq!(act.coordinates, Some((1.0, 1.0)));

    let neither = answer(None, None);
    assert_eq!(
        webfold::perception::ground(&neither, &tree, &rects, region),
        Err(Refusal::Ungrounded)
    );
}

/// No serving path is reachable in this lane: the default refuses in the shared vocabulary and
/// the receipt still records the fast path's cost and the escalation.
#[test]
fn unavailable_vision_refuses_without_spending() {
    let (doc, sheet) = page("<div role=\"img\" aria-label=\"a chart\">bars</div>");
    let mut vision = UnavailableVision;
    let mut chain = ReceiptChain::new();
    let obs = observe(
        &doc,
        &sheet,
        &small_request("read the chart"),
        &mut vision,
        &mut chain,
    );

    assert_eq!(obs.path, ObservationPath::Vision);
    assert!(obs.escalation.is_some());
    assert!(matches!(obs.refusal, Some(Refusal::VisionUnavailable(_))));
    assert_eq!(obs.receipt.spend.model_calls, 0);
    assert!(chain.verify(std::slice::from_ref(&obs.receipt)).is_ok());
}

/// A scripted refusal maps into the same vocabulary, not a new code.
#[test]
fn vision_refusal_maps_into_the_shared_vocabulary() {
    let (doc, sheet) = page("<div role=\"img\" aria-label=\"a chart\">bars</div>");
    let mut vision = ScriptedVision::new(vec![Err(VisionError::Refused("not a chart".into()))]);
    let mut chain = ReceiptChain::new();
    let obs = observe(
        &doc,
        &sheet,
        &small_request("read the chart"),
        &mut vision,
        &mut chain,
    );
    assert_eq!(
        obs.refusal,
        Some(Refusal::VisionRefused("not a chart".into()))
    );
    assert_eq!(obs.refusal.as_ref().unwrap().code(), "vision_refused");
}

/// Proof 5: the receipt chain verifies and a receipt edited after issue no longer does.
#[test]
fn receipt_chain_verifies_and_detects_tampering() {
    let mut chain = ReceiptChain::new();
    let r0 = chain.issue(ReceiptFacts {
        path: ObservationPath::Structural,
        revision: 1,
        ..ReceiptFacts::default()
    });
    let r1 = chain.issue(ReceiptFacts {
        path: ObservationPath::Vision,
        revision: 2,
        served_by: Some("scripted-vision".to_string()),
        spend: Spend {
            model_calls: 1,
            ..Spend::default()
        },
        ..ReceiptFacts::default()
    });
    let receipts = vec![r0, r1];
    assert_eq!(chain.verify(&receipts), Ok(()));
    assert_eq!(chain.len(), 2);

    let mut tampered = receipts.clone();
    tampered[1].spend.model_calls = 2;
    assert_eq!(
        chain.verify(&tampered),
        Err(ReceiptError::Tampered { seq: 1 })
    );

    let mut unlinked = receipts.clone();
    unlinked[1].prev = unlinked[0].prev.clone();
    assert_eq!(
        chain.verify(&unlinked),
        Err(ReceiptError::BrokenLink { seq: 1 })
    );
}

/// The region-scoped capture is the existing render path, narrowed: a real PNG of exactly the
/// region's size.
#[test]
fn region_capture_is_a_png_of_the_region() {
    let (doc, sheet) = page("<p>Hello region</p>");
    let region = Region::new(0.0, 0.0, 64.0, 32.0);
    let capture = capture_region(&doc, &sheet, region).expect("capture");
    assert_eq!(&capture.png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(capture.pixel_width, 64);
    assert_eq!(capture.pixel_height, 32);
    assert_eq!(capture.region, region);

    assert_eq!(
        capture_region(&doc, &sheet, Region::new(0.0, 0.0, 0.0, 10.0)),
        Err(Refusal::CaptureEmpty)
    );
}

/// `escalate: false` is honoured: a silent region stops at the fast path's own `NoTarget`,
/// with no capture and no model call.
#[test]
fn escalate_false_stops_at_the_fast_paths_own_refusal() {
    let (doc, sheet) = page("<div id=\"chart\" role=\"img\" aria-label=\"a bar chart\">bars</div>");
    let mut vision = ScriptedVision::new(vec![Ok(answer(None, Some((1.0, 1.0))))]);
    let mut chain = ReceiptChain::new();

    let obs = observe(
        &doc,
        &sheet,
        &small_request("read the chart").escalate(false),
        &mut vision,
        &mut chain,
    );

    assert_eq!(vision.calls(), 0, "the agent opted out of the vision look");
    assert_eq!(obs.path, ObservationPath::Structural);
    assert_eq!(obs.refusal, Some(Refusal::NoTarget));
    assert!(obs.escalation.is_none(), "nothing escalated");
    assert_eq!(obs.receipt.spend.model_calls, 0);
    assert!(chain.verify(std::slice::from_ref(&obs.receipt)).is_ok());
}

/// An unconfigured seam is asked before the capture: a zero-area region would refuse with
/// `CaptureEmpty` if the render ran first, so the `VisionUnavailable` proves it did not.
#[test]
fn unavailable_vision_refuses_before_capturing() {
    let (doc, sheet) = page("<div role=\"img\">bars</div>");
    let mut vision = UnavailableVision;
    let mut chain = ReceiptChain::new();
    let request = ObserveRequest::new("read")
        .region(Region::new(0.0, 0.0, 0.0, 10.0))
        .viewport(640, 480);

    let obs = observe(&doc, &sheet, &request, &mut vision, &mut chain);

    assert!(matches!(obs.refusal, Some(Refusal::VisionUnavailable(_))));
    assert_eq!(obs.receipt.latency.capture_ms, 0.0);
    assert_eq!(obs.receipt.spend.model_calls, 0);
}

/// The chain's head is part of verification: a chain that did not issue the receipts refuses
/// them even when their internal links and hashes are intact.
#[test]
fn a_wrong_chain_head_is_refused() {
    let mut chain = ReceiptChain::new();
    let r0 = chain.issue(ReceiptFacts {
        path: ObservationPath::Structural,
        revision: 1,
        ..ReceiptFacts::default()
    });
    let empty = ReceiptChain::new();
    assert_eq!(
        empty.verify(std::slice::from_ref(&r0)),
        Err(ReceiptError::Head {
            expected: String::new(),
            found: r0.hash.clone(),
        })
    );

    let _r1 = chain.issue(ReceiptFacts {
        path: ObservationPath::Vision,
        revision: 2,
        ..ReceiptFacts::default()
    });
    assert!(matches!(
        chain.verify(std::slice::from_ref(&r0)),
        Err(ReceiptError::Head { .. })
    ));
}

/// A node the tree marked ignored is not groundable, even when the model names its id.
#[test]
fn an_ignored_node_is_not_groundable() {
    let (doc, sheet) =
        page("<div id=\"ghost\" aria-hidden=\"true\">ghost</div><button>Save</button>");
    let tree = ax_tree(&doc, &sheet);
    let ghost = doc.get_element_by_id("ghost").expect("fixture id");
    let id = format!("ax:{ghost}");
    let node = tree
        .iter()
        .find(|n| n.id == id)
        .expect("the ignored node is retained in the tree");
    assert!(node.ignored);
    let rects = layout_page_with_geometry(&doc, 640, 480).1;
    let region = Region::new(0.0, 0.0, 640.0, 480.0);
    assert_eq!(
        webfold::perception::ground(&answer(Some(&id), None), &tree, &rects, region),
        Err(Refusal::NotFound(id))
    );
}

/// A node with no painted box is refused at act time, not acted on.
#[test]
fn act_refuses_a_node_with_no_box() {
    let (doc, sheet) = page("<button>Save</button>");
    let tree = ax_tree(&doc, &sheet);
    let text = tree
        .iter()
        .find(|n| n.role == "StaticText" && n.name == "Save" && !n.ignored)
        .expect("the button's text node");
    assert_eq!(text.el_idx, None, "a text node has no element box");
    let grounding = Grounding::Node {
        node_id: text.id.clone(),
        element: None,
        role: text.role.clone(),
        name: text.name.clone(),
        rect: None,
    };
    let refused = resolve_act(&doc, &sheet, &grounding, Revision::of(&tree), (640, 480))
        .expect_err("no box is not actionable");
    assert_eq!(refused, Refusal::NotActionable(text.id.clone()));
}

/// The measured cost is a real pass: a 2000-node page costs more than an empty one. A constant
/// `measure_fast_path` would make the two equal and fail here (the reviewer's mutation).
#[test]
fn the_measured_cost_is_a_real_pass_not_a_constant() {
    let (empty, empty_sheet) = page("");
    let mut body = String::new();
    for i in 0..2000 {
        body.push_str(&format!("<button id=\"b{i}\">B{i}</button>"));
    }
    let (heavy, heavy_sheet) = page(&body);
    let light = measure_fast_path(&empty, &empty_sheet).structural_ms;
    let heavy = measure_fast_path(&heavy, &heavy_sheet).structural_ms;
    assert!(
        heavy > light,
        "a 2000-node pass must cost more than an empty page: {light} vs {heavy}"
    );

    let a = tool_specs(ToolCost::fast_path_only(1.0));
    let b = tool_specs(ToolCost::fast_path_only(2.0));
    assert_ne!(
        a[0].description, b[0].description,
        "the cost is in the text"
    );
    assert_ne!(
        a[1].description, b[1].description,
        "the cost is in the text"
    );
}

/// The tool descriptions carry the measured cost, so an agent can read the price of each path.
#[test]
fn tool_descriptions_carry_the_measured_latency() {
    let (doc, sheet) = page("<button>Save</button>");
    let cost = measure_fast_path(&doc, &sheet).with_vision(12.5);
    let specs = tool_specs(cost);
    assert_eq!(specs.len(), 2);
    let ms = format!("{:.1} ms", cost.structural_ms);
    assert!(
        specs[0].description.contains(&ms),
        "{}",
        specs[0].description
    );
    assert!(specs[0].description.contains("0 model calls"));
    assert!(specs[0].description.contains("12.5 ms"));
    assert!(
        specs[1].description.contains(&ms),
        "{}",
        specs[1].description
    );
    assert_eq!(specs[0].name, "view_observe");
    assert_eq!(specs[1].name, "view_act");
}
