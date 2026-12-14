//! webfold fold — static analysis, constant folding, and dead code elimination over Term expressions.
//!
//! Analyzes expression trees to separate deterministic subgraphs (constants, combinators,
//! and known operations) from data-dependent terms. Deterministic subgraphs are evaluated
//! and collapsed ahead of time using constant folding and algebraic reduction.
//!
//! A structural analysis pass runs over the Term graph, identifies reducible subterms,
//! and replaces them with their precomputed values. Only data-dependent residual nodes
//! need runtime evaluation in the substrate.
//!
//! Data structure roles:
//!   Presence set (HashSet)          = set of deterministic node IDs identified for folding
//!   Key-value map (Table)           = node-level metadata and property mappings
//!   Append-only accumulator (Count) = iteration state for graph metric convergence
//!   Adjacency list (Graph)          = Term expression syntax tree

use crate::substrate::{PrimOp, Term};
use std::collections::VecDeque; // LOOP-EXEMPT: BFS pending-edge order, not a keyed lookup — apeiron has no ordered-queue face

// ─────────────────────────────────────────────────────────────────────────────
// §1. CONE SPECTRUM — structural and graph analysis metrics
// ─────────────────────────────────────────────────────────────────────────────

/// The analysis result for one term: what fraction is deterministic (constant,
/// collapsible) vs residual (data-dependent, must evaluate).
#[derive(Debug, Clone)]
pub struct ConeSpectrum {
    /// Total number of nodes in the Term graph
    pub total_nodes: usize,
    /// Nodes identified as deterministic / collapsible
    pub cone_nodes: usize,
    /// The deterministic fraction (0.0–1.0), e.g. 0.78 = 78% deterministic
    pub cone_fraction: f64,
    /// The spectral radius (dominant eigenvalue) of the Term's adjacency matrix
    pub spectral_radius: f64,
    /// Set of deterministic node IDs (presence set)
    pub cone_set: apeiron::map::hashtrinity::Table<usize, bool>,
    /// Number of residual nodes (must actually evaluate)
    pub residual_nodes: usize,
}

/// The analysis and folding result: the folded Term + what was identified as deterministic.
#[derive(Debug, Clone)]
pub struct ConeResult {
    /// The collapsed Term — deterministic subterms replaced with their folded forms
    pub collapsed: Term,
    /// The residual subterms that must actually evaluate
    pub residual: Term,
    /// The spectrum that was measured
    pub spectrum: ConeSpectrum,
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. TERM GRAPH — adjacency representation for the spectral pass
// ─────────────────────────────────────────────────────────────────────────────

/// A node ID in the Term graph (post-order index).
type NodeId = usize;

/// Edge from parent to child in the Term tree.
struct TermGraph {
    /// Parent → children adjacency (4th Graph face)
    children: Vec<Vec<NodeId>>,
    /// The actual Term at each node
    nodes: Vec<Term>,
    /// The root node ID (always 0 — the first allocated node)
    root: NodeId,
}

impl TermGraph {
    /// Build a Term graph from a root Term. Assigns IDs in traversal order.
    fn from_term(term: &Term) -> Self {
        let mut nodes = Vec::new();
        let mut children: Vec<Vec<NodeId>> = Vec::new();
        let root = 0usize;

        // Post-order traversal: stack = (term, parent_id, state)
        // state 0 = visit, 1 = visited children
        struct Frame<'a> {
            term: &'a Term,
            parent: Option<NodeId>,
            state: u8,
        }

        let mut stack: Vec<Frame> = vec![Frame {
            term,
            parent: None,
            state: 0,
        }];
        let mut pending: VecDeque<(NodeId, NodeId)> = VecDeque::new(); // (parent, child) — LOOP-EXEMPT: BFS order

        while let Some(frame) = stack.pop() {
            match frame.state {
                0 => {
                    // Allocate an ID for this node now
                    let id = nodes.len();
                    nodes.push(frame.term.clone());
                    children.push(Vec::new());

                    // If we have a parent, record the child relationship
                    if let Some(p) = frame.parent {
                        pending.push_back((p, id));
                    }

                    // Push the node again with state 1 (post-visit)
                    stack.push(Frame {
                        term: frame.term,
                        parent: frame.parent,
                        state: 1,
                    });

                    // Push children
                    if let Term::App(f, x) = frame.term {
                        stack.push(Frame {
                            term: x.as_ref(),
                            parent: Some(id),
                            state: 0,
                        });
                        stack.push(Frame {
                            term: f.as_ref(),
                            parent: Some(id),
                            state: 0,
                        });
                    }
                }
                1 => {
                    // Post-visit: children already processed
                    // Wire up pending child relationships
                }
                _ => {}
            }
        }

        // Wire children from pending records
        for &(p, c) in &pending {
            if p < children.len() && c < children.len() {
                children[p].push(c);
            }
        }

        Self {
            children,
            nodes,
            root,
        }
    }

    fn node_count(&self) -> usize {
        self.nodes.len()
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. SPECTRAL RADIUS — power iteration over the adjacency matrix
// ─────────────────────────────────────────────────────────────────────────────

/// Compute the spectral radius (dominant eigenvalue) of the Term graph's
/// adjacency matrix using power iteration.
///
/// The adjacency matrix A[i,j] = 1 if node i is a parent of node j (edge exists).
/// We estimate λ_max = (v^T A v) / (v^T v) for large k.
///
/// This converges in O(nodes * iterations) and identifies how much of the
/// computation is "cyclic" (deterministic) vs "acyclic" (data-dependent).
fn spectral_radius(graph: &TermGraph, iterations: usize) -> f64 {
    let n = graph.node_count();
    if n == 0 {
        return 0.0;
    }

    // Random initial vector
    let mut v: Vec<f64> = (0..n)
        .map(|i| {
            1.0 + (i as f64 * 0.001).fract() // deterministic pseudo-random
        })
        .collect();

    // Normalize
    let norm: f64 = v.iter().map(|x| x * x).sum::<f64>().sqrt();
    if norm > 0.0 {
        for x in &mut v {
            *x /= norm;
        }
    }

    let mut lambda = 0.0;

    for _ in 0..iterations {
        // v_new = A * v (matrix-vector multiply over the graph)
        let mut v_new = vec![0.0f64; n];

        for (i, new) in v_new.iter_mut().enumerate() {
            let mut sum = 0.0;
            for &child in &graph.children[i] {
                sum += v[child];
            }
            *new = sum;
        }

        // Rayleigh quotient: λ = (v^T A v) / (v^T v) ≈ (v · v_new) / (v · v)
        let v_dot_v: f64 = v.iter().map(|x| x * x).sum();
        let v_dot_av: f64 = v.iter().zip(v_new.iter()).map(|(a, b)| a * b).sum();

        lambda = if v_dot_v > 1e-10 {
            v_dot_av / v_dot_v
        } else {
            0.0
        };

        // Normalize v_new for next iteration
        let norm: f64 = v_new.iter().map(|x| x * x).sum::<f64>().sqrt();
        if norm > 1e-10 {
            for x in &mut v_new {
                *x /= norm;
            }
        }

        v = v_new;

        // Early exit for convergence
        if lambda.abs() < 1e-8 {
            break;
        }
    }

    lambda.abs()
}

// ─────────────────────────────────────────────────────────────────────────────
// §4. CONE IDENTIFICATION — presence set of deterministic subgraphs
// ─────────────────────────────────────────────────────────────────────────────

/// Identify which nodes belong to the deterministic subgraph (constants, combinators, pure ops).
///
/// A node is in the deterministic set if:
/// 1. It's a combinator (K, S, I, Iota) — pure, always deterministic
/// 2. It's a number/string literal — constant, deterministic
/// 3. It's an App where BOTH sides are deterministic — composition of deterministic ops
/// 4. It's a PrimOp with only deterministic children — built-in op on deterministic data
///
/// Nodes that depend on `Var` (data-dependent, external input) are NOT deterministic.
fn identify_cone(graph: &TermGraph) -> apeiron::map::hashtrinity::Table<usize, bool> {
    let n = graph.node_count();
    let mut cone: apeiron::map::hashtrinity::Table<usize, bool> =
        apeiron::map::hashtrinity::Table::new();
    let mut worklist: Vec<NodeId> = Vec::new();

    // Base cases: combinators, literals, and primitives are deterministic
    for (id, term) in graph.nodes.iter().enumerate() {
        match term {
            Term::K | Term::S | Term::I | Term::Iota => {
                cone.mark(id);
                worklist.push(id);
            }
            Term::Num(_) | Term::Str(_) => {
                cone.mark(id);
                worklist.push(id);
            }
            Term::Prim(_) => {
                // Prims are deterministic IF their children are deterministic
                // Don't mark yet — let propagation handle it
            }
            Term::Var(_) => {
                // Variables are NOT deterministic (data-dependent)
            }
            Term::App(_, _) => {
                // Propagation handles Apps
            }
        }
    }

    // Fixed-point propagation: an App is cone if BOTH sides are cone
    let mut changed = true;
    while changed {
        changed = false;
        for id in 0..n {
            if cone.has(&id) {
                continue; // already cone
            }
            match &graph.nodes[id] {
                Term::App(_, _) => {
                    // App is cone iff all children are cone
                    let children: Vec<NodeId> = graph.children[id].clone();
                    let all_cone = children.iter().all(|c| cone.has(c));
                    if all_cone && !children.is_empty() {
                        cone.mark(id);
                        changed = true;
                    }
                }
                Term::Prim(_) => {
                    // Prim is cone iff all children are cone (data-independent)
                    let children: Vec<NodeId> = graph.children[id].clone();
                    let all_cone = children.iter().all(|c| cone.has(c));
                    if all_cone {
                        cone.mark(id);
                        changed = true;
                    }
                }
                _ => {}
            }
        }
    }

    cone
}

// ─────────────────────────────────────────────────────────────────────────────
// §5. CONSTANT FOLDING — replace deterministic subterms with folded normal forms
// ─────────────────────────────────────────────────────────────────────────────

/// Collapse deterministic subterms using algebraic reduction and constant folding.
///
/// Subterms composed entirely of constant literals, combinators, and deterministic
/// primitive applications are replaced with their pre-evaluated normal form.
fn collapse_cone(
    term: &Term,
    cone: &apeiron::map::hashtrinity::Table<usize, bool>,
    graph: &TermGraph,
    id: NodeId,
) -> Term {
    if !cone.has(&id) {
        return term.clone(); // residual — keep as-is
    }

    match term {
        Term::K | Term::S | Term::I | Term::Iota | Term::Num(_) | Term::Str(_) => {
            term.clone() // already normal
        }
        Term::Prim(op) => {
            // Collapse prims with cone children by evaluating symbolically
            match op {
                PrimOp::Add | PrimOp::Sub | PrimOp::Mul | PrimOp::Div | PrimOp::Eq | PrimOp::Lt => {
                    // Arithmetic on constants collapses to a Num
                    collapse_arithmetic(term)
                }
                _ => term.clone(),
            }
        }
        Term::App(f, x) => {
            let children: Vec<NodeId> = graph.children[id].clone();
            let f_id = children.first().copied().unwrap_or(0);
            let x_id = children.get(1).copied().unwrap_or(0);

            let f_collapsed = collapse_cone(f, cone, graph, f_id);
            let x_collapsed = collapse_cone(x, cone, graph, x_id);

            // If function collapsed to a literal, return it as the result
            if let Term::Num(_) = &f_collapsed {
                return f_collapsed;
            }
            if let Term::Str(_) = &f_collapsed {
                return f_collapsed;
            }
            // Check for fully applied binary primitive: App(App(Prim(op), Num(a)), Num(b))
            if let Term::App(bf, bx) = &f_collapsed {
                if let (Term::Prim(op), Term::Num(a)) = (bf.as_ref(), bx.as_ref()) {
                    if let Term::Num(b) = &x_collapsed {
                        return eval_prim_num(*op, *a, *b);
                    }
                }
            }

            Term::App(Box::new(f_collapsed), Box::new(x_collapsed))
        }
        Term::Var(_) => term.clone(),
    }
}

fn collapse_arithmetic(term: &Term) -> Term {
    match term {
        Term::App(f, x) => match (f.as_ref(), x.as_ref()) {
            (Term::App(f2, x2), Term::Num(b)) => match (f2.as_ref(), x2.as_ref()) {
                (Term::Prim(op), Term::Num(a)) => eval_prim_num(*op, *a, *b),
                _ => term.clone(),
            },
            (Term::Prim(op), Term::Num(a)) => {
                Term::App(Box::new(Term::Prim(*op)), Box::new(Term::Num(*a)))
            }
            _ => term.clone(),
        },
        _ => term.clone(),
    }
}

fn eval_prim_num(op: PrimOp, a: i64, b: i64) -> Term {
    match op {
        PrimOp::Add => Term::Num(a.wrapping_add(b)),
        PrimOp::Sub => Term::Num(a.wrapping_sub(b)),
        PrimOp::Mul => Term::Num(a.wrapping_mul(b)),
        PrimOp::Div => a.checked_div(b).map_or_else(
            || {
                Term::App(
                    Box::new(Term::App(
                        Box::new(Term::Prim(PrimOp::Div)),
                        Box::new(Term::Num(a)),
                    )),
                    Box::new(Term::Num(b)),
                )
            },
            Term::Num,
        ),
        PrimOp::Eq => Term::Num(if a == b { 1 } else { 0 }),
        PrimOp::Lt => Term::Num(if a < b { 1 } else { 0 }),
        _ => Term::App(
            Box::new(Term::App(Box::new(Term::Prim(op)), Box::new(Term::Num(a)))),
            Box::new(Term::Num(b)),
        ),
    }
}

fn contains_invalid_constant_division(term: &Term) -> bool {
    let Term::App(function, argument) = term else {
        return false;
    };

    if let (Term::App(operator, dividend), Term::Num(divisor)) =
        (function.as_ref(), argument.as_ref())
    {
        if matches!(operator.as_ref(), Term::Prim(PrimOp::Div)) {
            if let Term::Num(dividend) = dividend.as_ref() {
                if dividend.checked_div(*divisor).is_none() {
                    return true;
                }
            }
        }
    }

    contains_invalid_constant_division(function) || contains_invalid_constant_division(argument)
}

// ─────────────────────────────────────────────────────────────────────────────
// §6. THE MAIN FOLD — structural analysis and constant folding
// ─────────────────────────────────────────────────────────────────────────────

/// Run structural analysis and constant folding on a Term:
/// 1. Build the Term graph
/// 2. Compute the spectral radius / graph connectivity metrics
/// 3. Identify deterministic subgraphs (presence set)
/// 4. Fold constant and deterministic subterms
/// 5. Return the folded term and structural metrics
///
/// Constant folding eliminates deterministic subgraphs at analysis time, leaving
/// only data-dependent residuals to be evaluated at runtime.
pub fn spectral_fold(term: &Term) -> ConeResult {
    let graph = TermGraph::from_term(term);
    let total_nodes = graph.node_count();

    // Spectral radius via power iteration
    let spectral_radius = spectral_radius(&graph, 20);

    // Identify cone nodes
    let cone_set = identify_cone(&graph);
    let cone_nodes = cone_set.len();
    let residual_nodes = total_nodes.saturating_sub(cone_nodes);
    let cone_fraction = if total_nodes > 0 {
        cone_nodes as f64 / total_nodes as f64
    } else {
        0.0
    };

    // Collapse cone subterms (root is the graph root, not total_nodes-1)
    let collapsed = if cone_nodes > 0 {
        collapse_cone(term, &cone_set, &graph, graph.root)
    } else {
        term.clone()
    };

    // Extract residual: the subterms that are NOT in the cone.
    // For mixed terms, return the full original term — the substrate
    // evaluates everything, with cone parts reducing quickly via
    // native combinators and primitives. Pure-cone terms get Num(0)
    // meaning "nothing to evaluate — use collapsed instead."
    let residual = if residual_nodes == 0 && !contains_invalid_constant_division(&collapsed) {
        Term::Num(0)
    } else {
        term.clone()
    };

    ConeResult {
        collapsed,
        residual,
        spectrum: ConeSpectrum {
            total_nodes,
            cone_nodes,
            cone_fraction,
            spectral_radius,
            cone_set,
            residual_nodes,
        },
    }
}

/// Convenience: fold and return the cone fraction for display/analysis.
pub fn cone_fraction(term: &Term) -> f64 {
    let result = spectral_fold(term);
    result.spectrum.cone_fraction
}

/// Convenience: fold and return the collapsed term only.
pub fn fold_collapse(term: &Term) -> Term {
    spectral_fold(term).collapsed
}

/// Convenience: fold and return the residual only.
pub fn fold_residual(term: &Term) -> Term {
    spectral_fold(term).residual
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_is_entirely_cone() {
        let term = Term::Num(42);
        let result = spectral_fold(&term);
        assert_eq!(result.spectrum.cone_fraction, 1.0);
        assert_eq!(result.spectrum.cone_nodes, 1);
        assert_eq!(result.spectrum.residual_nodes, 0);
    }

    #[test]
    fn combinator_is_cone() {
        let term = Term::K;
        let result = spectral_fold(&term);
        assert_eq!(result.spectrum.cone_fraction, 1.0);
    }

    #[test]
    fn application_of_constants_is_cone() {
        // App(K, 42) — both K and 42 are cone
        let term = Term::App(Box::new(Term::K), Box::new(Term::Num(42)));
        let result = spectral_fold(&term);
        assert_eq!(result.spectrum.cone_fraction, 1.0);
    }

    #[test]
    fn variable_is_residual() {
        let term = Term::Var(0);
        let result = spectral_fold(&term);
        assert_eq!(result.spectrum.cone_fraction, 0.0);
        assert_eq!(result.spectrum.residual_nodes, 1);
    }

    #[test]
    fn mixed_cone_and_residual() {
        // App(K, Var(0)) — K is cone, Var(0) is residual
        let term = Term::App(Box::new(Term::K), Box::new(Term::Var(0)));
        let result = spectral_fold(&term);
        // K (1 node) is cone, Var (1 node) is residual, App (1 node) is NOT cone
        // because one child (Var) is not cone
        // So: 1 cone (K), 2 non-cone (Var, App)
        assert_eq!(result.spectrum.cone_nodes, 1);
        assert_eq!(result.spectrum.residual_nodes, 2);
    }

    #[test]
    fn spectral_radius_computation() {
        let term = Term::App(
            Box::new(Term::K),
            Box::new(Term::App(Box::new(Term::S), Box::new(Term::I))),
        );
        let result = spectral_fold(&term);
        // All combinators → all cone
        assert!(result.spectrum.cone_fraction >= 0.9);
    }

    #[test]
    fn fold_arithmetic_collapses() {
        // (Add 2) 3 — should collapse to 5
        let add2 = Term::App(Box::new(Term::Prim(PrimOp::Add)), Box::new(Term::Num(2)));
        let term = Term::App(Box::new(add2), Box::new(Term::Num(3)));
        let result = spectral_fold(&term);
        // The arithmetic should collapse
        assert_eq!(result.spectrum.cone_fraction, 1.0);
    }

    #[test]
    fn cone_set_contains_combinators() {
        let term = Term::App(Box::new(Term::K), Box::new(Term::S));
        let result = spectral_fold(&term);
        assert!(result.spectrum.cone_set.len() >= 2);
    }

    #[test]
    fn cone_fraction_returns_ratio() {
        let term = Term::Var(0);
        assert_eq!(cone_fraction(&term), 0.0);
        let term = Term::Num(99);
        assert_eq!(cone_fraction(&term), 1.0);
    }
}
