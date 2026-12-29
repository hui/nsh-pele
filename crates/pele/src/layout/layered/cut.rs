use super::align::{End, Ends};
use super::{Adjacent, Graph, Groups, Kind, LEdge, LNode, LayeredOptions, compare};
use std::ops::Range;

/// An edge gets a bend point in every rank it skips. Past this many, the longest edges are
/// drawn as one direct curve instead, which keeps huge graphs from exhausting time and memory.
const MAX_DUMMIES: usize = 20000;

/// The graph with every edge cut into rank-to-rank segments.
pub struct Cut {
    pub graph: Graph,
    /// The height of every node, bend and label.
    pub h: Vec<f64>,
    /// Each edge's run of segments. One that is drawn as one direct curve has none.
    pub segments: Vec<Range<usize>>,
    /// Each edge's run of bends, its label among them.
    pub bends: Vec<Range<usize>>,
    pub label: Vec<Option<usize>>,
    /// What each segment's end is to the node it meets, when ends may move along the side of a node.
    pub ends: Option<Ends>,
    /// Whether edges with a label in each rank head down, and whether any head up.
    pub heads: Vec<(bool, bool)>,
}

/// Cuts the edges of a graph whose nodes have their ranks. `step` is the least rank span of an edge.
pub fn cut(nodes: &[LNode], edges: &[LEdge], step: usize, opt: &LayeredOptions) -> Cut {
    let real = nodes.len();
    let span: Vec<usize> = edges.iter().map(|e| nodes[e.head].rank.abs_diff(nodes[e.tail].rank)).collect();
    let direct = direct_edges(&span);
    let max_rank = nodes.iter().map(|node| node.rank).max().unwrap_or(0);

    let mut w: Vec<f64> = nodes.iter().map(|node| node.w).collect();
    let mut h: Vec<f64> = nodes.iter().map(|node| node.h).collect();
    let mut kind: Vec<Kind> = nodes.iter().map(|node| node.kind).collect();
    let mut rank: Vec<usize> = nodes.iter().map(|node| node.rank).collect();
    let mut key: Vec<f64> = nodes.iter().map(|node| node.key).collect();
    let (mut from, mut to, mut from_dx, mut to_dx) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut ends = Ends { from: Vec::new(), to: Vec::new() };
    let mut heads = vec![(false, false); max_rank + 1];
    let mut label = vec![None; edges.len()];
    let mut segments = Vec::with_capacity(edges.len());
    let mut bends = Vec::with_capacity(edges.len());
    let mut offsets = false;
    for (ei, e) in edges.iter().enumerate() {
        let (first_segment, first_bend) = (from.len(), w.len());
        if !direct[ei] {
            let (a, b) = e.down();
            let (mut a_dx, mut b_dx) = (e.tail_dx, e.head_dx);
            let (mut a_fixed, mut b_fixed) = (e.tail_fixed, e.head_fixed);
            let (mut a_end, mut b_end) = (End::Leaves, End::Arrives);
            if e.reversed {
                std::mem::swap(&mut a_dx, &mut b_dx);
                std::mem::swap(&mut a_fixed, &mut b_fixed);
                std::mem::swap(&mut a_end, &mut b_end);
            }
            offsets |= a_dx != 0.0 || b_dx != 0.0;
            let (ra, rb) = (rank[a], rank[b]);
            let label_rank = (e.label_w > 0.0).then(|| label_rank(e, ra, rb, step));
            let mut prev = a;
            for (r, head) in heads.iter_mut().enumerate().take(rb).skip(ra + 1) {
                let d = w.len();
                let is_label = label_rank == Some(r);
                w.push(if is_label { e.label_w } else { 0.0 });
                h.push(if is_label { e.label_h } else { 0.0 });
                kind.push(if is_label { Kind::Label } else { Kind::Dummy });
                rank.push(r);
                key.push(key[a] + ((key[b] - key[a]) * (r - ra) as f64) / (rb - ra) as f64);
                if is_label {
                    label[ei] = Some(d);
                    head.0 |= !e.reversed;
                    head.1 |= e.reversed;
                }
                from.push(prev);
                to.push(d);
                prev = d;
            }
            from.push(prev);
            to.push(b);
            from_dx.resize(from.len(), 0.0);
            to_dx.resize(from.len(), 0.0);
            ends.from.resize(from.len(), End::Held);
            ends.to.resize(from.len(), End::Held);
            from_dx[first_segment] = a_dx;
            to_dx[from.len() - 1] = b_dx;
            if !a_fixed {
                ends.from[first_segment] = a_end;
            }
            if !b_fixed {
                ends.to[from.len() - 1] = b_end;
            }
        }
        segments.push(first_segment..from.len());
        bends.push(first_bend..w.len());
    }

    let n = w.len();
    let mut layer_start = vec![0; max_rank + 2];
    for &r in &rank {
        layer_start[r + 1] += 1;
    }
    for r in 0..=max_rank {
        layer_start[r + 1] += layer_start[r];
    }
    let mut graph = Graph {
        real,
        max_rank,
        succ: Adjacent::new(n, from.len(), |e| Some(from[e])),
        pred: Adjacent::new(n, from.len(), |e| Some(to[e])),
        w,
        kind,
        rank,
        from,
        to,
        from_dx,
        to_dx,
        layer_start,
        order: vec![0; n],
        pos: vec![0; n],
        offsets,
        fixed: vec![false; max_rank + 1],
        group: opt.groups.as_ref().map(|groups| groups_of(groups, edges, &bends)),
        group_parent: opt.groups.as_ref().map(|groups| groups.parent.clone()).unwrap_or_default(),
    };
    first_order(&mut graph, nodes, &key);
    let spans = nodes.iter().any(|node| node.span > 0.0 && node.kind == Kind::Node);
    Cut { graph, h, segments, bends, label, ends: spans.then_some(ends), heads }
}

// The label goes halfway along. An edge that passes ranks of nodes on its way has its label in one
// of those, beside the nodes, where it takes no height of its own: the one halfway, or of the two
// either side of halfway, the one nearer the node the edge starts from, which is the lower when the
// edge runs against the flow. An edge between two neighbouring ranks has its label in the rank
// between them.
fn label_rank(e: &LEdge, ra: usize, rb: usize, step: usize) -> usize {
    let middle = ra + (rb - ra) / 2;
    let among_nodes = rb - ra >= 4;
    if step == 2 && (middle % 2 == 1) == among_nodes {
        if e.reversed { middle + 1 } else { middle - 1 }
    } else {
        middle
    }
}

// Marks the longest edges, when there would be too many bends.
fn direct_edges(span: &[usize]) -> Vec<bool> {
    let mut direct = vec![false; span.len()];
    let mut dummies: usize = span.iter().map(|&s| s.saturating_sub(1)).sum();
    if dummies > MAX_DUMMIES {
        let mut longest: Vec<usize> = (0..span.len()).filter(|&ei| span[ei] > 1).collect();
        longest.sort_by_key(|&ei| std::cmp::Reverse(span[ei]));
        for ei in longest {
            if dummies <= MAX_DUMMIES {
                break;
            }
            direct[ei] = true;
            dummies -= span[ei] - 1;
        }
    }
    direct
}

// Bends belong to the innermost group containing both edge endpoints.
fn groups_of(groups: &Groups, edges: &[LEdge], bends: &[Range<usize>]) -> Vec<Option<usize>> {
    let around = |g: Option<usize>| std::iter::successors(g, |&g| groups.parent[g]);
    let mut of = groups.of.clone();
    for (e, bends) in edges.iter().zip(bends) {
        if bends.is_empty() {
            continue;
        }
        let head: Vec<usize> = around(groups.of[e.head]).collect();
        let shared = around(groups.of[e.tail]).find(|g| head.contains(g));
        of.resize(bends.end, shared);
    }
    of
}

fn sort_rank(g: &mut Graph, r: usize, key: impl Fn(usize) -> f64) -> bool {
    let range = g.layer(r);
    let layer = &mut g.order[range];
    if layer.len() < 2 || layer.iter().any(|&v| key(v).is_nan()) {
        return false;
    }
    layer.sort_by(|&a, &b| compare(key(a), key(b)));
    true
}

// Initial order: depth-first from the top so that subtrees start out contiguous.
fn first_order(g: &mut Graph, nodes: &[LNode], key: &[f64]) {
    let n = g.w.len();
    let mut by_rank: Vec<usize> = (0..n).collect();
    by_rank.sort_by_key(|&v| g.rank[v]);
    let mut fill = g.layer_start.clone();
    let mut visited = vec![false; n];
    let mut stack = Vec::new();
    for root in by_rank {
        stack.push(root);
        while let Some(v) = stack.pop() {
            if std::mem::replace(&mut visited[v], true) {
                continue;
            }
            g.order[fill[g.rank[v]]] = v;
            fill[g.rank[v]] += 1;
            stack.extend(g.succ.of(v).iter().rev().map(|&e| g.to[e]).filter(|&w| !visited[w]));
        }
    }
    for r in 0..=g.max_rank {
        sort_rank(g, r, |v| key[v]);
    }
    if nodes.iter().any(|node| node.pin != 0) {
        for r in 0..=g.max_rank {
            sort_rank(g, r, |v| nodes.get(v).map_or(0.0, |node| f64::from(node.pin)));
        }
    }
    // Preserve port order to avoid crossings outside the group.
    let hint = |v: usize| match nodes.get(v) {
        Some(node) if matches!(node.kind, Kind::StartPort | Kind::EndPort) => node.hint,
        _ => f64::NAN,
    };
    for r in [0, g.max_rank] {
        if sort_rank(g, r, hint) {
            g.fixed[r] = true;
        }
    }
    g.set_positions();
}
