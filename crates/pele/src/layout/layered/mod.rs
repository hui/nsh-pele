//! Layered (Sugiyama-style) layout of one flat graph. Ranks run down the y axis; callers
//! rotate the result for other directions.
//!
//! What the layout of edges aims for, most important first. Where two aims pull apart, the one
//! higher up decides, and each names where it is carried out.
//!
//! 1. Lines can be told apart. No two touch or run along each other, and none runs through a
//!    node or a label. Ends on one side of a node have places of their own (`spread`), and
//!    curves that would pass within a few pixels turn at levels of their own (`assign_tracks`).
//! 2. Lines cross as little as the order of the nodes allows (`reduce_crossings`, and the order
//!    of the levels in `assign_tracks`).
//! 3. An edge takes the shortest and simplest way: straight if it can, else one curve, else a
//!    curve with a level run. One that passes several ranks runs in line with one of its ends
//!    and turns once, at the other (`align_labels`, `straighten`). Ends slide along their sides,
//!    and nodes move a little, where that makes an edge straight (`settle`, `snap`).
//! 4. An edge meets the middle of a side. An end with a side to itself stays there, and ends
//!    that share a side sit around the middle in the order of where they lead. An end moves off
//!    the middle only for the aims above (`settle`).
//! 5. The drawing is balanced, and what is alike is drawn alike. A label sits midway along the
//!    line that shows, the curves either side of it have much the same room to turn in, and a gap
//!    whose curves mostly cross has them all as the same plain curve rather than each on a
//!    level of its own (`head_room` in `layered`, the crossed gaps in `assign_tracks`).
//! 6. An edge leaves and reaches a node square to it, and an arrowhead points straight at the
//!    node (`route_path` in svg/edges.rs, which draws the routes).
//! 7. Nodes keep the order they were written in, where nothing above says otherwise.
//! 8. The drawing stays compact. A gap between ranks grows only to hold the levels in it, or
//!    to let curves that cross do so at a clear angle.

mod align;
mod cut;
mod order;
mod position;
mod rank;
mod route;
mod tracks;

pub use rank::{orient, rank};

use crate::js;
use crate::util::hash::HashSet;

/// The room between two edges that meet one side of a node, and the least that keeps their arrowheads apart.
const PORT_PITCH: f64 = 16.0;
const MIN_PITCH: f64 = 8.0;
/// How far out of line two points may be and still count as in line.
const IN_LINE: f64 = 0.5;
/// How far apart two edges may be at both ends and still count as twins.
const TWIN: f64 = 1.0;
/// A node, with whatever it is already in line with, moves this far at most to bring one more of
/// its edges into line.
const SNAP: f64 = 12.0;
/// Bends with no node in line with them move this far at most to bring an edge into line.
const BEND_SNAP: f64 = 24.0;
/// An end that cannot be brought into line leans towards where its edge goes, but keeps this far
/// from the ends of the part of its side that edges spread along. On a narrow node that leaves
/// it in the middle.
const LEAN_CLEAR: f64 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Node,
    Dummy,
    Label,
    StartPort,
    EndPort,
}

impl Kind {
    /// Whether this is a bend or label of an edge.
    fn is_dummy(self) -> bool {
        matches!(self, Kind::Dummy | Kind::Label)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LNode {
    pub w: f64,
    pub h: f64,
    pub kind: Kind,
    pub pin: i32,
    /// Port's cross-flow destination; NaN if unknown. Fully hinted port ranks keep this order.
    pub hint: f64,
    /// Initial cross-flow position; NaN if unknown. Used only when every node in a rank has one.
    pub key: f64,
    /// How much of the side that edges meet may be shared out between them; 0 keeps them all at its middle.
    pub span: f64,
    pub x: f64,
    pub y: f64,
    pub rank: usize,
}

impl LNode {
    pub fn new(w: f64, h: f64, kind: Kind) -> Self {
        LNode { w, h, kind, pin: 0, hint: f64::NAN, key: f64::NAN, span: 0.0, x: 0.0, y: 0.0, rank: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LEdge {
    pub tail: usize,
    pub head: usize,
    pub minlen: i32,
    pub label_w: f64,
    pub label_h: f64,
    pub tail_dx: f64,
    pub head_dx: f64,
    /// An end that is held where its offset puts it, and takes no part in sharing out a node's side.
    pub tail_fixed: bool,
    pub head_fixed: bool,
    pub reversed: bool,
    pub points: Vec<[f64; 2]>,
    pub label_x: f64,
    pub label_y: f64,
}

impl LEdge {
    pub fn new(tail: usize, head: usize, minlen: i32) -> Self {
        LEdge { tail, head, minlen, ..LEdge::default() }
    }

    /// The nodes the edge runs between, the one in the higher rank first.
    fn down(&self) -> (usize, usize) {
        if self.reversed { (self.head, self.tail) } else { (self.tail, self.head) }
    }
}

/// Groups to keep contiguous within ranks.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Groups {
    /// The group of each node.
    pub of: Vec<Option<usize>>,
    /// The group around each group.
    pub parent: Vec<Option<usize>>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LayeredOptions {
    pub node_sep: f64,
    pub edge_sep: f64,
    pub rank_sep: f64,
    pub port_sep: f64,
    /// Route edges at right angles, each on a track of its own across the gap between two ranks.
    pub tracks: bool,
    /// Draw every edge straight from point to point: none is given a level to turn onto.
    pub straight: bool,
    /// The caller sets the ends of the edges on one side of a node apart itself, so two edges
    /// between the same two nodes need no bend to keep them from being drawn as one.
    pub apart: bool,
    /// The room that the marker at the head of an edge takes. A rank of labels whose edges all
    /// head the same way sits half of this nearer their tails, so that each label is midway along
    /// the line that shows, and the curves either side of it have the same room to turn in.
    pub head_room: f64,
    pub groups: Option<Groups>,
    /// Compute cross-flow positions in `x` without full routing.
    pub order_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LayeredResult {
    pub width: f64,
    pub height: f64,
    /// With `order_only`: final crossings, and crossings before grouping or reordering.
    pub crossings: usize,
    pub declared: usize,
}

/// The edges at each node, in one list.
#[derive(Debug, Clone, Default)]
struct Adjacent {
    start: Vec<usize>,
    list: Vec<usize>,
}

impl Adjacent {
    /// Lists every edge under the node that `node_of` gives it, in order; `None` leaves it out.
    fn new(nodes: usize, edges: usize, node_of: impl Fn(usize) -> Option<usize>) -> Self {
        let mut start = vec![0; nodes + 1];
        for v in (0..edges).filter_map(&node_of) {
            start[v + 1] += 1;
        }
        for v in 0..nodes {
            start[v + 1] += start[v];
        }
        let mut fill = start.clone();
        let mut list = vec![0; start[nodes]];
        for e in 0..edges {
            if let Some(v) = node_of(e) {
                list[fill[v]] = e;
                fill[v] += 1;
            }
        }
        Adjacent { start, list }
    }

    fn of(&self, v: usize) -> &[usize] {
        &self.list[self.start[v]..self.start[v + 1]]
    }

    fn of_mut(&mut self, v: usize) -> &mut [usize] {
        &mut self.list[self.start[v]..self.start[v + 1]]
    }
}

/// The graph that gets ordered and positioned: every edge cut into rank-to-rank segments, with a
/// bend or label node in each rank that it passes.
struct Graph {
    /// How many of the nodes are the caller's. They come first.
    real: usize,
    max_rank: usize,
    w: Vec<f64>,
    kind: Vec<Kind>,
    rank: Vec<usize>,
    /// Segment endpoints, and where each segment attaches on them.
    from: Vec<usize>,
    to: Vec<usize>,
    from_dx: Vec<f64>,
    to_dx: Vec<f64>,
    succ: Adjacent,
    pred: Adjacent,
    layer_start: Vec<usize>,
    order: Vec<usize>,
    pos: Vec<usize>,
    /// Whether any segment attaches off the middle of its node.
    offsets: bool,
    /// Ranks whose order must remain fixed.
    fixed: Vec<bool>,
    /// The group of each node, when there are groups to keep together, and the group around each.
    group: Option<Vec<Option<usize>>>,
    group_parent: Vec<Option<usize>>,
}

impl Graph {
    /// The places in `order` of the nodes in a rank.
    fn layer(&self, r: usize) -> std::ops::Range<usize> {
        self.layer_start[r]..self.layer_start[r + 1]
    }

    fn set_positions(&mut self) {
        for r in 0..=self.max_rank {
            for i in self.layer(r) {
                self.pos[self.order[i]] = i - self.layer_start[r];
            }
        }
    }

    /// Half the room a node, bend or port takes across the flow, with its share of the gap beside it.
    /// A port on a group's border is a point that an edge passes through, and needs no more than a bend.
    fn half_room(&self, opt: &LayeredOptions, v: usize) -> f64 {
        self.w[v] / 2.0 + if self.kind[v] == Kind::Node { opt.node_sep } else { opt.edge_sep } / 2.0
    }
}

fn compare(a: f64, b: f64) -> std::cmp::Ordering {
    a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
}

/// How far along the flow the handles of a plain S reach, as a share of the way it travels along
/// it. Half gives an even S. One that runs more than eight times as far across as along turns
/// sooner and crosses in a straighter line, down to a quarter at sixteen times. The layout uses
/// this to tell how near two curves will pass, and the drawing to draw them.
pub fn ease(across: f64, along: f64) -> f64 {
    let across = if across == 0.0 || across.is_nan() { 1.0 } else { across.abs() };
    js::max(0.25, js::min(0.5, (4.0 * along.abs()) / across))
}

/// Places the nodes and routes the edges between them.
pub fn layered(nodes: &mut [LNode], edges: &mut [LEdge], opt: &LayeredOptions) -> LayeredResult {
    if nodes.is_empty() {
        return LayeredResult::default();
    }
    if let ([node], []) = (&mut *nodes, &*edges)
        && node.kind == Kind::Node
    {
        node.rank = 0;
        node.x = node.w / 2.0;
        node.y = node.h / 2.0;
        return LayeredResult { width: node.w, height: node.h, ..LayeredResult::default() };
    }

    // Every edge gets a middle rank of its own when labels or parallel edges need the room.
    let mut seen = HashSet::default();
    let needs_room = |e: &LEdge| e.label_w > 0.0 || !seen.insert((e.tail.min(e.head), e.tail.max(e.head)));
    let step = if edges.iter().any(needs_room) { 2 } else { 1 };
    rank::orient(nodes, edges);
    rank::rank(nodes, edges, step);
    let step = step as usize;

    let mut cut = cut::cut(nodes, edges, step, opt);
    let g = &mut cut.graph;
    let (mut crossings, mut declared) = (0, 0);
    if !g.from.is_empty() && g.max_rank > 0 {
        (crossings, declared) = order::reduce_crossings(g, nodes);
        g.set_positions();
    }
    if opt.order_only {
        let at = position::position(g, opt);
        for (node, &x) in nodes.iter_mut().zip(&at) {
            node.x = x;
        }
        // Points are (rank, cross-flow position) pairs.
        for (e, bends) in edges.iter_mut().zip(&cut.bends) {
            let (a, b) = e.down();
            let through = std::iter::once(a).chain(bends.clone()).chain([b]);
            e.points = through.map(|v| [g.rank[v] as f64, at[v]]).collect();
        }
        return LayeredResult { crossings, declared, ..LayeredResult::default() };
    }

    if let Some(ends) = &cut.ends {
        align::spread(g, nodes, ends);
    }
    let mut xs = position::position(g, opt);
    let empty = align::empty_ranks(g);
    if let Some(ends) = &cut.ends {
        let free = align::FreeEnds::new(g, ends);
        align::align_labels(g, nodes, &mut xs, &free, opt, &empty);
        align::settle(g, nodes, &xs, ends, &free, &empty);
        align::snap(g, &mut xs, &empty, opt);
        for (e, segments) in edges.iter_mut().zip(&cut.segments).filter(|(_, segments)| !segments.is_empty()) {
            let (a_dx, b_dx) = (g.from_dx[segments.start], g.to_dx[segments.end - 1]);
            (e.tail_dx, e.head_dx) = if e.reversed { (b_dx, a_dx) } else { (a_dx, b_dx) };
        }
    }
    align::align_ports(g, &mut xs, &empty);

    // A rank that holds nothing but the bends of edges is only there because some other edge has a
    // label or a twin. Its bends move onto the straight line between the ends of their edges, and
    // one that gets there is left out of the route, so that the edge is drawn as a single curve.
    let mut on_line = vec![false; xs.len()];
    if !opt.tracks {
        let sep = if opt.apart { 0.0 } else { opt.edge_sep };
        align::straighten(g, &mut xs, &empty, &cut.bends, sep, &mut on_line);
        align::past_labels(g, &mut xs, &cut.bends, opt.edge_sep, &mut on_line);
    }
    route::route(&cut, nodes, edges, &xs, &empty, &on_line, step, opt)
}
