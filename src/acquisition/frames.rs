//! Bounded traversal of one observed frame tree: which frame edges a page may be
//! followed through, and the named refusal each refused edge carries.
//!
//! A frame edge is a *decision*, never a fetch: the traversal reads an already
//! observed child list and either retains the edge's bytes under the root's
//! authority or records why it did not. Four bound classes decide it, and each
//! refusal names the one that fired:
//!
//! | bound | refusal | what it stops |
//! |---|---|---|
//! | authority | `non_http_frame_url`, `malformed_frame_url`, `cross_origin_frame` | following an edge off the root's scheme/host/port |
//! | depth | `frame_depth_exceeded` | nesting past `max_depth` below the root |
//! | loop | `frame_loop` | an edge whose frame id is its own parent or already traversed |
//! | size | `frame_count_exceeded`, `frame_byte_budget_exceeded` | retaining more frames or bytes than the policy allows |
//!
//! The depth, loop and count bounds are the missing limits on the recursive frame
//! walk in `browser::collect`: it bounds only the number of ids it *lists*, so a
//! cyclic or deeply nested tree is bounded by the protocol frame cap rather than
//! by the caller's policy. The traversal here is a flat pass over the observed
//! pre-order list, so the depth of an edge comes from its parent's recorded depth
//! and a repeated id is refused by name instead of being followed again.
//!
//! The depth and loop bounds are one scalar decision ([`decide_edge_bounds`]) over
//! numbers and two flags; only the authority bound parses a URL, so the bounds that
//! need no text are a value the guard receives rather than inline branches.
//!
//! Every path returns a `Result`. A refused edge is a value inside a `FramePlan`; a
//! bound that ends the traversal is the `Err`. Nothing is skipped silently and no
//! bound is a default that widens when unset: a policy that names a zero bound
//! refuses the corresponding class.
//!
//! Case 39 (`https://ui.kws3.media/v4/?path=/docs/forms-timepicker--docs`) is the
//! bound's positive case: its content is inside a same-origin child frame
//! (`benchmarks/review/repairs/empty-fresh1/root/frames/0039/receipt.json`), and
//! every literal its contract requires is in that frame's retained text
//! (`.../frames/0039/after-visible.txt`).

use std::collections::{BTreeMap, BTreeSet};

/// The longest URL the authority parse accepts, in bytes.
const MAX_URL_BYTES: usize = 8192;

/// The scheme/host/port authority one frame must share with the root document.
///
/// The root document fixes the authority: a child frame on another scheme, host or
/// port is a different origin, and its content is not this page's content.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FrameAuthority {
    /// Whether the authority was reached over TLS; `http` and `https` differ.
    pub secure: bool,
    /// The lowercase host, without brackets for a literal IPv6 address.
    pub host: String,
    /// The effective port, defaulted from the scheme when the URL omits it.
    pub port: u16,
}

impl FrameAuthority {
    /// The authority of `url`, or the refusal that url earns.
    pub fn of(url: &str) -> Result<Self, FrameRefusal> {
        let (secure, rest, default) = if let Some(r) = strip_scheme(url, "https://") {
            (true, r, 443u16)
        } else if let Some(r) = strip_scheme(url, "http://") {
            (false, r, 80u16)
        } else {
            return Err(FrameRefusal::NonHttpFrameUrl);
        };
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (host, port) = split_host_port(&rest[..end], default)?;
        Ok(Self { secure, host, port })
    }

    /// Refuse `url` unless it resolves to this authority.
    pub fn permits(&self, url: &str) -> Result<(), FrameRefusal> {
        let other = FrameAuthority::of(url)?;
        if other == *self {
            Ok(())
        } else {
            Err(FrameRefusal::CrossOriginFrame)
        }
    }
}

/// Strip `prefix` from `url` after the control-character and length bound.
fn strip_scheme<'a>(url: &'a str, prefix: &str) -> Option<&'a str> {
    if url.len() > MAX_URL_BYTES || url.chars().any(char::is_control) {
        return None;
    }
    url.strip_prefix(prefix)
}

/// The lowercase host and effective port of an authority component.
fn split_host_port(authority: &str, default: u16) -> Result<(String, u16), FrameRefusal> {
    if authority.is_empty() {
        return Err(FrameRefusal::MalformedFrameUrl);
    }
    if let Some(close) = authority.rfind(']') {
        // A literal IPv6 address keeps its brackets in the URL and is compared on
        // the inner text; a port after it is the only other component.
        let host = &authority[..close + 1];
        let tail = &authority[close + 1..];
        let port = match tail.strip_prefix(':') {
            Some(p) => parse_port(p)?,
            None if tail.is_empty() => default,
            None => return Err(FrameRefusal::MalformedFrameUrl),
        };
        return Ok((host.to_ascii_lowercase(), port));
    }
    let mut parts = authority.rsplitn(2, ':');
    let last = parts.next().unwrap_or_default();
    match parts.next() {
        Some(host) => Ok((host.to_ascii_lowercase(), parse_port(last)?)),
        None => {
            if authority.chars().any(|c| c == '/' || c == '?' || c == '#') {
                return Err(FrameRefusal::MalformedFrameUrl);
            }
            Ok((authority.to_ascii_lowercase(), default))
        }
    }
}

/// The port of an explicit `:port` component, refusing a non-numeric or zero port.
fn parse_port(text: &str) -> Result<u16, FrameRefusal> {
    if text.is_empty() {
        return Err(FrameRefusal::MalformedFrameUrl);
    }
    let port: u16 = text.parse().map_err(|_| FrameRefusal::MalformedFrameUrl)?;
    if port == 0 {
        return Err(FrameRefusal::MalformedFrameUrl);
    }
    Ok(port)
}

/// The named reason one frame edge was not followed or one frame request was not
/// accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameRefusal {
    /// The URL is not `http` or `https` (`about:blank`, `data:`, `javascript:`).
    NonHttpFrameUrl,
    /// The URL is oversized, carries a control character, or has no usable authority.
    MalformedFrameUrl,
    /// The frame's scheme, host or port differs from the root document's.
    CrossOriginFrame,
    /// The enclosing frame was not observed, so the edge's depth is unknown.
    UnknownParentFrame,
    /// The edge nests deeper than the policy's `max_depth` below the root.
    FrameDepthExceeded,
    /// The frame is its own parent, or its id was already traversed in this walk.
    FrameLoop,
    /// Admitting this frame would exceed the policy's retained frame count.
    FrameCountExceeded,
    /// The retained byte total, or its addition, exceeds the policy's byte bound.
    FrameByteBudgetExceeded,
    /// Retained text exists but does not name every required literal.
    FrameTargetAbsent,
    /// Nothing retained text at all, so no target can be in it.
    StableEmptyFrameText,
}

impl FrameRefusal {
    /// The recorded name of one refusal.
    pub fn name(self) -> &'static str {
        match self {
            FrameRefusal::NonHttpFrameUrl => "non_http_frame_url",
            FrameRefusal::MalformedFrameUrl => "malformed_frame_url",
            FrameRefusal::CrossOriginFrame => "cross_origin_frame",
            FrameRefusal::UnknownParentFrame => "unknown_parent_frame",
            FrameRefusal::FrameDepthExceeded => "frame_depth_exceeded",
            FrameRefusal::FrameLoop => "frame_loop",
            FrameRefusal::FrameCountExceeded => "frame_count_exceeded",
            FrameRefusal::FrameByteBudgetExceeded => "frame_byte_budget_exceeded",
            FrameRefusal::FrameTargetAbsent => "frame_target_absent",
            FrameRefusal::StableEmptyFrameText => "stable_empty_frame_text",
        }
    }
}

/// The finite bounds one frame traversal runs under.
///
/// Every bound fails closed: `max_depth = 0` refuses every child edge, and a zero
/// count or byte bound retains no frame rather than leaving the bound unbounded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FramePolicy {
    /// The deepest child edge admitted, counted from the root document at depth 0.
    pub max_depth: usize,
    /// The most child frames retained; the next admitted frame ends the traversal.
    pub max_frames: usize,
    /// The most bytes retained across every retained frame's html plus text.
    pub max_total_bytes: usize,
    /// Every literal must appear in some retained frame's text; an empty list names
    /// no target and therefore accepts no frame.
    pub required_target: Vec<String>,
}

impl FramePolicy {
    /// A policy with the named bounds and no required target.
    pub fn new(max_depth: usize, max_frames: usize, max_total_bytes: usize) -> Self {
        Self {
            max_depth,
            max_frames,
            max_total_bytes,
            required_target: Vec::new(),
        }
    }

    /// The same bounds, requiring every literal in `required_target`.
    pub fn requiring(
        max_depth: usize,
        max_frames: usize,
        max_total_bytes: usize,
        required_target: impl IntoIterator<Item = String>,
    ) -> Self {
        Self {
            required_target: required_target.into_iter().collect(),
            ..Self::new(max_depth, max_frames, max_total_bytes)
        }
    }
}

/// One observed child frame, as the traversal reads it: pre-order, each edge
/// naming the frame that encloses it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameObservation {
    /// The frame's own identifier, unique per browsing context.
    pub id: String,
    /// The enclosing frame's identifier, which is the root's for a top-level child.
    pub parent: String,
    /// The frame's resolved URL.
    pub url: String,
    /// The frame's observed html.
    pub html: String,
    /// The frame's observed visible text.
    pub text: String,
}

impl FrameObservation {
    /// One observed child frame.
    pub fn new(
        id: impl Into<String>,
        parent: impl Into<String>,
        url: impl Into<String>,
        html: impl Into<String>,
        text: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            parent: parent.into(),
            url: url.into(),
            html: html.into(),
            text: text.into(),
        }
    }
}

/// One edge of the observed tree with the depth the traversal computed for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameEdge {
    /// The frame's own identifier.
    pub id: String,
    /// The enclosing frame's identifier.
    pub parent: String,
    /// The frame's resolved URL.
    pub url: String,
    /// Nesting distance below the root document.
    pub depth: usize,
}

/// The observed tree one traversal reads: the root that fixes the authority, and
/// its child frames in pre-order.
#[derive(Clone, Copy, Debug)]
pub struct FrameTree<'a> {
    /// The requested root document URL, which fixes the authority.
    pub root_url: &'a str,
    /// The root frame's identifier, the parent of every top-level child edge.
    pub root_id: &'a str,
    /// The observed child frames, in pre-order.
    pub children: &'a [FrameObservation],
}

/// One retained frame edge and the bytes it contributes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetainedFrame {
    /// The frame's resolved URL.
    pub url: String,
    /// The frame's observed html.
    pub html: String,
    /// The frame's observed visible text.
    pub text: String,
    /// Nesting distance below the root document.
    pub depth: usize,
    /// This frame's html plus text, in bytes.
    pub bytes: usize,
}

/// One refused edge, with the bound that refused it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameExclusion {
    /// The refused frame's identifier.
    pub id: String,
    /// The refused frame's resolved URL.
    pub url: String,
    /// The bound that refused the edge.
    pub refusal: FrameRefusal,
}

/// The frames one traversal retained, and the edges it refused.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FramePlan {
    /// The retained frames, in observed order.
    pub retained: Vec<RetainedFrame>,
    /// The refused edges, in observed order. A child of a refused frame inherits
    /// its parent's refusal, so a whole excluded subtree is named at its edge.
    pub excluded: Vec<FrameExclusion>,
    /// The retained bytes: every retained frame's html plus text.
    pub bytes: usize,
}

impl FramePlan {
    /// The retained frames' texts, in observed order.
    pub fn texts(&self) -> Vec<&str> {
        self.retained.iter().map(|f| f.text.as_str()).collect()
    }

    /// The recorded refusal of one refused edge, if the edge was refused.
    pub fn exclusion(&self, id: &str) -> Option<FrameRefusal> {
        self.excluded.iter().find(|e| e.id == id).map(|e| e.refusal)
    }
}

/// The outcome of the frame-edge bounds that need no authority parse.
///
/// One named value per bound, so the decision the guard makes over numbers and
/// flags is a value that can be stated and compared rather than a branch inside a
/// URL-parsing function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeBound {
    /// Every modelled bound admits the edge.
    Admissible,
    /// The edge nests deeper than the policy's `max_depth` below the root.
    DepthExceeded,
    /// The edge's frame id is its own parent, or was already traversed in this walk.
    Loop,
}

/// Decide the depth and loop bounds of one frame edge.
///
/// `depth` is the edge's nesting distance below the root document and `max_depth`
/// the policy's bound on it; `own_parent` says the edge's frame id is its own
/// parent's id and `repeated` says that id was already traversed in this walk. The
/// depth bound is read before the loop bound, so an edge that is both over-deep
/// and cyclic is refused as [`EdgeBound::DepthExceeded`], which is the order
/// [`edge_admissible`] applies.
///
/// Temporal and spatial cost is O(1): two integer comparisons and at most two
/// Boolean tests on values already in hand, with no scan and no allocation.
pub fn decide_edge_bounds(
    depth: u64,
    max_depth: u64,
    own_parent: bool,
    repeated: bool,
) -> EdgeBound {
    if depth > max_depth {
        EdgeBound::DepthExceeded
    } else if own_parent || repeated {
        EdgeBound::Loop
    } else {
        EdgeBound::Admissible
    }
}

/// The frame-edge guard: one observed edge against the root's authority and the
/// policy's depth and loop bounds.
///
/// This is the whole per-edge decision. A guard that returns `Ok(())` for every
/// edge admits a cross-origin or over-deep frame and follows a cycle, which is the
/// negative control for the whole traversal, so it is one named call.
///
/// The authority bound is read first because it parses a URL; the depth and loop
/// bounds are then [`decide_edge_bounds`] over the widened depths, which is the
/// same comparison on the same values (`usize` is at most 64 bits, so widening is
/// exact and lossless on every target).
pub fn edge_admissible(
    edge: &FrameEdge,
    policy: &FramePolicy,
    root: &FrameAuthority,
    traversed: &BTreeSet<String>,
) -> Result<(), FrameRefusal> {
    root.permits(&edge.url)?;
    match decide_edge_bounds(
        edge.depth as u64,
        policy.max_depth as u64,
        edge.id == edge.parent,
        traversed.contains(&edge.id),
    ) {
        EdgeBound::Admissible => Ok(()),
        EdgeBound::DepthExceeded => Err(FrameRefusal::FrameDepthExceeded),
        EdgeBound::Loop => Err(FrameRefusal::FrameLoop),
    }
}

/// The named target check for retained frame text: every required literal must
/// appear in the text of some retained frame.
///
/// This is the only place the traversal consults requested content, and it fails
/// closed on an empty list, as an `all` over no literal would otherwise accept
/// every frame without a target ever being checked.
pub fn target_visible(plan: &FramePlan, policy: &FramePolicy) -> bool {
    !policy.required_target.is_empty()
        && policy.required_target.iter().all(|literal| {
            plan.retained
                .iter()
                .any(|frame| frame.text.contains(literal.as_str()))
        })
}

/// Decide the requested-content outcome of one traversal.
///
/// `Ok(())` is the requested target found in the retained frames;
/// [`FrameRefusal::StableEmptyFrameText`] names a traversal that retained no text
/// at all, and [`FrameRefusal::FrameTargetAbsent`] names text that does not carry
/// every required literal. Both are refusals, never a partial acceptance.
pub fn check_frame_target(plan: &FramePlan, policy: &FramePolicy) -> Result<(), FrameRefusal> {
    if target_visible(plan, policy) {
        return Ok(());
    }
    if plan.texts().iter().all(|text| text.trim().is_empty()) {
        return Err(FrameRefusal::StableEmptyFrameText);
    }
    Err(FrameRefusal::FrameTargetAbsent)
}

/// Traverse one observed frame tree under its policy.
///
/// Per-edge refusals are collected as values; a bound that ends the traversal is
/// the `Err` ([`FrameRefusal::FrameCountExceeded`] or
/// [`FrameRefusal::FrameByteBudgetExceeded`]), because past that point the
/// remaining edges were never examined.
///
/// Temporal cost is O(n · m · L) in the observed edges `n`, the required literals
/// `m`, and the longest retained text `L`: one pass over the pre-order list, an
/// authority parse and one `BTreeSet`/`BTreeMap` probe per edge (O(log n) each,
/// closing at the found or absent key), and `m` substring searches over the
/// retained texts in the target check. Spatial cost is O(n · L) in the retained
/// and excluded vectors plus one identifier per traversed frame: one bounded copy
/// of each retained frame's bytes and one refusal per excluded edge.
pub fn check_frames(tree: &FrameTree<'_>, policy: &FramePolicy) -> Result<FramePlan, FrameRefusal> {
    let root = FrameAuthority::of(tree.root_url)?;
    let mut plan = FramePlan::default();
    let mut depths: BTreeMap<&str, usize> = BTreeMap::new();
    let mut refused: BTreeMap<&str, FrameRefusal> = BTreeMap::new();
    let mut traversed: BTreeSet<String> = BTreeSet::new();
    depths.insert(tree.root_id, 0);
    for child in tree.children {
        let id = child.id.as_str();
        // A frame that encloses itself has no enclosing depth to count from, and
        // the reason it is refused is the cycle, not a missing parent.
        let depth = if child.id == child.parent {
            Err(FrameRefusal::FrameLoop)
        } else {
            // A child of a refused frame inherits that refusal, so an excluded
            // subtree is named once at its edge instead of at every descendant.
            match refused.get(child.parent.as_str()).copied() {
                Some(refusal) => Err(refusal),
                None => depths
                    .get(child.parent.as_str())
                    .map(|d| d + 1)
                    .ok_or(FrameRefusal::UnknownParentFrame)
                    .and_then(|depth| {
                        let edge = FrameEdge {
                            id: child.id.clone(),
                            parent: child.parent.clone(),
                            url: child.url.clone(),
                            depth,
                        };
                        edge_admissible(&edge, policy, &root, &traversed).map(|()| depth)
                    }),
            }
        };
        let depth = match depth {
            Ok(depth) => depth,
            Err(refusal) => {
                refused.insert(id, refusal);
                plan.excluded.push(FrameExclusion {
                    id: child.id.clone(),
                    url: child.url.clone(),
                    refusal,
                });
                continue;
            }
        };
        if plan.retained.len() >= policy.max_frames {
            return Err(FrameRefusal::FrameCountExceeded);
        }
        let bytes = child
            .html
            .len()
            .checked_add(child.text.len())
            .ok_or(FrameRefusal::FrameByteBudgetExceeded)?;
        let total = plan
            .bytes
            .checked_add(bytes)
            .ok_or(FrameRefusal::FrameByteBudgetExceeded)?;
        if total > policy.max_total_bytes {
            return Err(FrameRefusal::FrameByteBudgetExceeded);
        }
        plan.retained.push(RetainedFrame {
            url: child.url.clone(),
            html: child.html.clone(),
            text: child.text.clone(),
            depth,
            bytes,
        });
        plan.bytes = total;
        depths.insert(id, depth);
        traversed.insert(child.id.clone());
    }
    Ok(plan)
}
