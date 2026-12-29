use super::crossings::{Style, route_crossings};
use super::layered::{Groups, Kind, LEdge, LNode, LayeredOptions, LayeredResult, layered, orient, rank};
use crate::js::{max, min};
use crate::util::hash::HashMap;
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Dir {
    #[default]
    TB,
    BT,
    LR,
    RL,
}

impl Dir {
    /// The direction a diagram names, or top to bottom for anything else.
    pub fn named(dir: &str) -> Dir {
        match dir {
            "BT" => Dir::BT,
            "LR" => Dir::LR,
            "RL" => Dir::RL,
            _ => Dir::TB,
        }
    }

    pub fn is_vertical(self) -> bool {
        matches!(self, Dir::TB | Dir::BT)
    }

    pub fn is_flipped(self) -> bool {
        matches!(self, Dir::BT | Dir::RL)
    }

    fn start(self) -> Side {
        match self {
            Dir::TB => Side::Top,
            Dir::BT => Side::Bottom,
            Dir::LR => Side::Left,
            Dir::RL => Side::Right,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CNode {
    pub w: f64,
    pub h: f64,
    pub parent: Option<usize>,
    pub is_group: bool,
    pub dir: Option<Dir>,
    pub pad_x: f64,
    pub pad_top: f64,
    pub pad_bottom: f64,
    pub min_w: f64,
    /// Declaration order; a group takes the smallest value among its members.
    pub seq: usize,
    /// How much of a side its edges may spread along, measured across the flow; 0 keeps them at its middle.
    pub span: f64,
    pub x: f64,
    pub y: f64,
}

impl CNode {
    pub fn new(w: f64, h: f64, parent: Option<usize>) -> Self {
        CNode { w, h, parent, ..CNode::default() }
    }

    pub fn shift(&mut self, ox: f64, oy: f64) {
        self.x += ox;
        self.y += oy;
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CEdge {
    pub src: usize,
    pub dst: usize,
    pub minlen: i32,
    pub label_w: f64,
    pub label_h: f64,
    /// x, y, axis; axis is 0 where the edge runs vertically into the point, 1 horizontally.
    pub route: Vec<[f64; 3]>,
    pub label_x: f64,
    pub label_y: f64,
}

impl CEdge {
    pub fn shift(&mut self, ox: f64, oy: f64) {
        for point in &mut self.route {
            point[0] += ox;
            point[1] += oy;
        }
        self.label_x += ox;
        self.label_y += oy;
    }

    // The end that the edge has on the way out of a group, or into one.
    fn end(&self, out: bool) -> usize {
        if out { self.src } else { self.dst }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

impl Side {
    fn opposite(self) -> Side {
        match self {
            Side::Top => Side::Bottom,
            Side::Right => Side::Left,
            Side::Bottom => Side::Top,
            Side::Left => Side::Right,
        }
    }

    fn axis(self) -> f64 {
        if matches!(self, Side::Top | Side::Bottom) { 0.0 } else { 1.0 }
    }

    // Moves a point onto this side of a box at the origin.
    fn project(self, [x, y]: [f64; 2], w: f64, h: f64) -> [f64; 2] {
        match self {
            Side::Top => [x, 0.0],
            Side::Bottom => [x, h],
            Side::Left => [0.0, y],
            Side::Right => [w, y],
        }
    }
}

/// Where an edge passes through the border of a group.
#[derive(Clone)]
struct Port {
    e: usize,
    inner: usize,
    out: bool,
    side: Side,
    /// Cross-flow position outside the group from a previous layout; NaN if unknown.
    hint: f64,
    x: f64,
    y: f64,
    route: Vec<[f64; 3]>,
}

#[derive(Clone)]
struct LevelEdge {
    e: usize,
    a: usize,
    b: usize,
    route: Vec<[f64; 3]>,
}

/// What a group holds, or the diagram.
#[derive(Clone)]
struct Level {
    id: Option<usize>,
    dir: Dir,
    items: Vec<usize>,
    edges: Vec<LevelEdge>,
    ports: Vec<Port>,
    port_of: HashMap<(usize, bool), usize>,
    x: f64,
    y: f64,
}

impl Level {
    fn new(id: Option<usize>, dir: Dir, items: Vec<usize>) -> Self {
        Level { id, dir, items, edges: Vec::new(), ports: Vec::new(), port_of: HashMap::default(), x: 0.0, y: 0.0 }
    }

    fn port(&self, e: usize, out: bool) -> &Port {
        &self.ports[self.port_of[&(e, out)]]
    }
}

const MAX_PORTS: usize = 40000;

/// Limit repeated layouts to small graphs.
const MAX_ORDERED_PORTS: usize = 400;
const MAX_ORDERED_EDGES: usize = 500;
/// Crossing tolerance before trying independent group ordering.
const FLAT_SLACK: f64 = 1.5;
const FLAT_SPARE: f64 = 4.0;
/// Tolerance for collinear points.
const IN_LINE: f64 = 0.5;

/// Match Mermaid: groups crossed by edges inherit their parent's direction.
pub fn inherit_crossed_directions(nodes: &mut [CNode], ends: impl IntoIterator<Item = (usize, usize)>) {
    fn ancestors(nodes: &[CNode], i: usize) -> Vec<usize> {
        let mut list = Vec::new();
        let mut parent = nodes[i].parent;
        while let Some(p) = parent.filter(|p| !list.contains(p)) {
            list.push(p);
            parent = nodes[p].parent;
        }
        list
    }
    for (src, dst) in ends {
        if src == dst {
            continue;
        }
        let (a, b) = (ancestors(nodes, src), ancestors(nodes, dst));
        for &g in a.iter().filter(|g| !b.contains(g)).chain(b.iter().filter(|g| !a.contains(g))) {
            nodes[g].dir = None;
        }
    }
}

pub fn shift_layout(nodes: &mut [CNode], edges: &mut [CEdge], ox: f64, oy: f64) {
    nodes.iter_mut().for_each(|c| c.shift(ox, oy));
    edges.iter_mut().for_each(|e| e.shift(ox, oy));
}

struct Built {
    nodes: Vec<LNode>,
    edges: Vec<LEdge>,
    /// The node that stands for each port, if it lies at the start or end of the flow.
    dummies: Vec<Option<usize>>,
}

struct Laid {
    given: Vec<u64>,
    nodes: Vec<LNode>,
    edges: Vec<LEdge>,
    size: LayeredResult,
}

/// A layout without group boxes, which coordinates node and port order across groups.
struct Flat {
    /// The cross-flow position of each node; of a group, the average of those in it.
    key: Vec<f64>,
    /// The last rank that each group reaches.
    last: Vec<Option<usize>>,
    /// The points of each edge, as rank and cross-flow position.
    points: Vec<Vec<[f64; 2]>>,
    crossings: usize,
}

struct Layout<'a> {
    nodes: &'a mut [CNode],
    edges: &'a mut [CEdge],
    opt: &'a LayeredOptions,
    /// The levels, each after the one around it. The first is the diagram's own.
    levels: Vec<Level>,
    /// The level inside each group.
    level_in: Vec<usize>,
    ordered: bool,
    flat: Option<Flat>,
    /// Whether the order of nodes and ports follows the flat layout.
    keyed: bool,
    /// Reuse unchanged levels across layout attempts.
    laid: Vec<Vec<Rc<Laid>>>,
    total: Size,
}

/// Lays out a graph whose nodes may be nested in groups. Each group is laid out on its own,
/// in its own direction, and then placed in its parent as a single box. An edge that crosses
/// a group's border passes through a port on the side facing its other end.
pub fn compound_layout(nodes: &mut [CNode], edges: &mut [CEdge], root_dir: Dir, opt: &LayeredOptions) -> Size {
    let (levels, level_in, depth) = nest(nodes, root_dir);
    let ports = limit_ports(nodes, edges, &depth);
    let laid = levels.iter().map(|_| Vec::new()).collect();
    let ordered = ports > 1 && ports <= MAX_ORDERED_PORTS && edges.len() <= MAX_ORDERED_EDGES;
    let mut layout =
        Layout { nodes, edges, opt, levels, level_in, ordered, flat: None, keyed: false, laid, total: Size::default() };
    let (loops, stray) = layout.assign_edges(&depth);
    if ordered && layout.levels.len() > 1 && layout.levels.iter().all(|level| level.dir == root_dir) {
        layout.flat = Some(layout.lay_flat(root_dir));
    }
    layout.solve();
    let total = layout.total;

    for ei in stray {
        let e = &mut edges[ei];
        let (a, b) = (&nodes[e.src], &nodes[e.dst]);
        e.route = vec![[a.x, a.y, 0.0], [b.x, b.y, 0.0]];
        e.label_x = (a.x + b.x) / 2.0;
        e.label_y = (a.y + b.y) / 2.0;
    }
    for ei in loops {
        let e = &mut edges[ei];
        let node = &nodes[e.src];
        e.label_x = node.x + node.w / 2.0 + 28.0 + e.label_w / 2.0;
        e.label_y = node.y;
    }
    total
}

// The levels, which of them is in each group, and how deep each node is.
fn nest(nodes: &mut [CNode], root_dir: Dir) -> (Vec<Level>, Vec<usize>, Vec<usize>) {
    let n = nodes.len();
    let mut children = vec![Vec::new(); n];
    let mut levels = vec![Level::new(None, root_dir, Vec::new())];
    for i in 0..n {
        match nodes[i].parent.filter(|&p| p < n && p != i && nodes[p].is_group) {
            Some(p) => children[p].push(i),
            None => {
                nodes[i].parent = None;
                levels[0].items.push(i);
            }
        }
    }
    let mut level_in = vec![0; n];
    let mut depth = vec![0; n];
    let mut placed = vec![false; n];
    let mut add = |levels: &mut Vec<Level>, children: &mut [Vec<usize>], id: usize, dir: Dir| {
        level_in[id] = levels.len();
        levels.push(Level::new(Some(id), dir, std::mem::take(&mut children[id])));
    };
    let mut q = 0;
    let mut next = 0;
    loop {
        while q < levels.len() {
            let Level { id, dir, .. } = levels[q];
            for item in levels[q].items.clone() {
                placed[item] = true;
                depth[item] = id.map_or(0, |id| depth[id] + 1);
                if nodes[item].is_group {
                    add(&mut levels, &mut children, item, nodes[item].dir.unwrap_or(dir));
                }
            }
            q += 1;
        }
        // Groups that contain each other are unreachable from the root; lift them out.
        let Some(i) = (next..n).find(|&i| !placed[i]) else { break };
        next = i + 1;
        if let Some(former) = nodes[i].parent.take() {
            children[former].retain(|&c| c != i);
        }
        levels[0].items.push(i);
        placed[i] = true;
        if nodes[i].is_group {
            add(&mut levels, &mut children, i, nodes[i].dir.unwrap_or(root_dir));
        }
    }

    for level in levels[1..].iter().rev() {
        if let (Some(id), Some(seq)) = (level.id, level.items.iter().map(|&item| nodes[item].seq).min()) {
            nodes[id].seq = seq;
        }
    }
    for level in &mut levels {
        level.items.sort_by_key(|&item| (nodes[item].seq, item));
    }
    (levels, level_in, depth)
}

// Every group border an edge crosses costs a port. Past the budget, an edge is drawn between
// the groups that hold its ends, at the level they share.
fn limit_ports(nodes: &[CNode], edges: &mut [CEdge], depth: &[usize]) -> usize {
    let mut ports = 0;
    for e in edges {
        let (a, b, a_path, b_path) = paths(nodes, depth, e);
        if a == b {
            continue;
        }
        let crossed = a_path.len() + b_path.len();
        if ports + crossed > MAX_PORTS {
            (e.src, e.dst) = (a, b);
        } else {
            ports += crossed;
        }
    }
    ports
}

// The nodes that an edge's ends are, or are in, at the level they share, and what it leaves and
// enters on the way there. The two are the same when one end is in the other.
fn paths(nodes: &[CNode], depth: &[usize], e: &CEdge) -> (usize, usize, Vec<usize>, Vec<usize>) {
    fn climb(nodes: &[CNode], at: &mut usize, path: &mut Vec<usize>) {
        if let Some(parent) = nodes[*at].parent {
            path.push(*at);
            *at = parent;
        }
    }
    let (mut a, mut b) = (e.src, e.dst);
    let (mut a_path, mut b_path) = (Vec::new(), Vec::new());
    while depth[a] > depth[b] {
        climb(nodes, &mut a, &mut a_path);
    }
    while depth[b] > depth[a] {
        climb(nodes, &mut b, &mut b_path);
    }
    while a != b && nodes[a].parent != nodes[b].parent {
        climb(nodes, &mut a, &mut a_path);
        climb(nodes, &mut b, &mut b_path);
    }
    (a, b, a_path, b_path)
}

fn append(route: &mut Vec<[f64; 3]>, part: &[[f64; 3]], level: &Level) {
    for &[x, y, axis] in part {
        let (x, y) = (x + level.x, y + level.y);
        if !route.last().is_some_and(|last| (last[0] - x).abs() < 0.01 && (last[1] - y).abs() < 0.01) {
            route.push([x, y, axis]);
        }
    }
}

impl Layout<'_> {
    fn level_around(&self, item: usize) -> usize {
        self.nodes[item].parent.map_or(0, |p| self.level_in[p])
    }

    // Whether the edge has its end in the group `item`, and not at it.
    fn passes(&self, item: usize, e: usize, out: bool) -> bool {
        self.nodes[item].is_group && self.edges[e].end(out) != item
    }

    fn inner_port(&self, item: usize, e: usize, out: bool) -> &Port {
        self.levels[self.level_in[item]].port(e, out)
    }

    fn set_side(&mut self, item: usize, e: usize, out: bool, side: Side) {
        let level = &mut self.levels[self.level_in[item]];
        level.ports[level.port_of[&(e, out)]].side = side;
    }

    // Gives every edge to the level that its ends share, and a port in each that it passes out of.
    // Returns the edges from a node to itself and those between a group and something in it.
    fn assign_edges(&mut self, depth: &[usize]) -> (Vec<usize>, Vec<usize>) {
        let (mut loops, mut stray) = (Vec::new(), Vec::new());
        for ei in 0..self.edges.len() {
            let e = &mut self.edges[ei];
            e.route.clear();
            if e.src == e.dst {
                loops.push(ei);
                continue;
            }
            let (a, b, a_path, b_path) = paths(self.nodes, depth, e);
            if a == b {
                stray.push(ei);
                continue;
            }
            let shared = self.level_around(a);
            self.levels[shared].edges.push(LevelEdge { e: ei, a, b, route: Vec::new() });
            for (path, out) in [(a_path, true), (b_path, false)] {
                for inner in path {
                    let level = self.level_around(inner);
                    let level = &mut self.levels[level];
                    level.port_of.insert((ei, out), level.ports.len());
                    level.ports.push(Port { e: ei, inner, out, side: Side::Top, hint: f64::NAN, x: 0.0, y: 0.0, route: Vec::new() });
                }
            }
        }
        (loops, stray)
    }

    fn lay_flat(&self, dir: Dir) -> Flat {
        let across = |w: f64, h: f64| if dir.is_vertical() { (w, h) } else { (h, w) };
        let n = self.nodes.len();
        let mut place = vec![0; n];
        let (mut groups, mut leaves) = (Vec::new(), Vec::new());
        for (i, node) in self.nodes.iter().enumerate() {
            let list = if node.is_group { &mut groups } else { &mut leaves };
            place[i] = list.len();
            list.push(i);
        }
        let around = |list: &[usize]| list.iter().map(|&i| self.nodes[i].parent.map(|p| place[p])).collect();
        let mut lnodes: Vec<LNode> = leaves
            .iter()
            .map(|&i| {
                let (w, h) = across(self.nodes[i].w, self.nodes[i].h);
                LNode::new(w, h, Kind::Node)
            })
            .collect();
        let is_leaf = |i: usize| !self.nodes[i].is_group;
        let (mut ledges, mut owners) = (Vec::new(), Vec::new());
        for (ei, e) in self.edges.iter().enumerate() {
            if e.src != e.dst && is_leaf(e.src) && is_leaf(e.dst) {
                let (label_w, label_h) = across(e.label_w, e.label_h);
                ledges.push(LEdge { label_w, label_h, ..LEdge::new(place[e.src], place[e.dst], e.minlen) });
                owners.push(ei);
            }
        }
        let groups = Groups { of: around(&leaves), parent: around(&groups) };
        let opt = LayeredOptions { groups: Some(groups), order_only: true, ..self.opt.clone() };
        let result = layered(&mut lnodes, &mut ledges, &opt);

        let mut key = vec![f64::NAN; n];
        let mut last = vec![None; n];
        let mut sums = vec![(0.0, 0); n];
        for (&i, lnode) in leaves.iter().zip(&lnodes) {
            key[i] = lnode.x;
            let mut parent = self.nodes[i].parent;
            while let Some(p) = parent {
                sums[p].0 += lnode.x;
                sums[p].1 += 1;
                last[p] = last[p].max(Some(lnode.rank));
                parent = self.nodes[p].parent;
            }
        }
        for (key, (sum, count)) in key.iter_mut().zip(sums) {
            if count > 0 {
                *key = sum / f64::from(count);
            }
        }
        let mut points = vec![Vec::new(); self.edges.len()];
        for (ei, ledge) in owners.into_iter().zip(ledges) {
            points[ei] = ledge.points;
        }
        Flat { key, last, points, crossings: result.crossings.min(result.declared) }
    }

    // Order outgoing ports at the group's last rank; break ties using the next rank.
    fn far_hint(&self, flat: &Flat, level: &Level, port: &Port) -> f64 {
        let points = &flat.points[port.e];
        let (Some(id), false) = (level.id, points.is_empty()) else { return f64::NAN };
        if !port.out || port.side != level.dir.start().opposite() {
            return f64::NAN;
        }
        let last = flat.last[id].map_or(-1.0, |last| last as f64);
        let at = |rank: f64| points.iter().rfind(|point| point[0] == rank).map(|point| point[1]);
        at(last).unwrap_or(flat.key[self.edges[port.e].src]) + at(last + 1.0).unwrap_or(0.0) * 1e-6
    }

    // The graph of one level. Without `sized`, only what ranks it.
    fn build(&self, level: &Level, sized: bool) -> Built {
        let vertical = level.dir.is_vertical();
        let across = |w: f64, h: f64| if vertical { (w, h) } else { (h, w) };
        let start = level.dir.start();
        let flat = self.flat.as_ref().filter(|_| self.keyed);
        let key = |item: usize| flat.map_or(f64::NAN, |flat| flat.key[item]);
        let mut local = HashMap::with_capacity_and_hasher(level.items.len(), Default::default());
        let mut nodes = Vec::with_capacity(level.items.len() + level.ports.len());
        for &item in &level.items {
            local.insert(item, nodes.len());
            let node = &self.nodes[item];
            let (w, h) = if sized { across(node.w, node.h) } else { (0.0, 0.0) };
            let span = if node.is_group { min(node.span, w - 2.0 * node.pad_x) } else { node.span };
            nodes.push(LNode { span, key: key(item), ..LNode::new(w, h, Kind::Node) });
        }
        // Where an edge meets a node, from the middle of its side, and whether it is held there.
        let meets = |item: usize, e: usize, out: bool| {
            if !sized || !self.passes(item, e, out) {
                return (0.0, false);
            }
            let port = self.inner_port(item, e, out);
            let node = &self.nodes[item];
            (if vertical { port.x - node.w / 2.0 } else { port.y - node.h / 2.0 }, true)
        };
        let mut edges = Vec::with_capacity(level.edges.len() + level.ports.len());
        for le in &level.edges {
            let e = &self.edges[le.e];
            let mut edge = LEdge::new(local[&le.a], local[&le.b], e.minlen);
            if sized {
                (edge.label_w, edge.label_h) = across(e.label_w, e.label_h);
            }
            (edge.tail_dx, edge.tail_fixed) = meets(le.a, le.e, true);
            (edge.head_dx, edge.head_fixed) = meets(le.b, le.e, false);
            edges.push(edge);
        }
        let mut dummies = Vec::with_capacity(level.ports.len());
        for port in &level.ports {
            let inner = local[&port.inner];
            if port.side != start && port.side != start.opposite() {
                nodes[inner].pin = if matches!(port.side, Side::Top | Side::Left) { -1 } else { 1 };
                dummies.push(None);
                continue;
            }
            let d = nodes.len();
            let kind = if port.side == start { Kind::StartPort } else { Kind::EndPort };
            let hint = flat.filter(|_| port.hint.is_nan()).map_or(port.hint, |flat| self.far_hint(flat, level, port));
            nodes.push(LNode { key: key(self.edges[port.e].end(!port.out)), hint, ..LNode::new(0.0, 0.0, kind) });
            dummies.push(Some(d));
            let (dx, fixed) = meets(port.inner, port.e, port.out);
            edges.push(if port.out {
                LEdge { tail_dx: dx, tail_fixed: fixed, ..LEdge::new(inner, d, 1) }
            } else {
                LEdge { head_dx: dx, head_fixed: fixed, ..LEdge::new(d, inner, 1) }
            });
        }
        Built { nodes, edges, dummies }
    }

    fn lay_out(&mut self, q: usize, mut nodes: Vec<LNode>, mut edges: Vec<LEdge>) -> Rc<Laid> {
        let mut given = Vec::new();
        if self.ordered {
            for v in &nodes {
                given.extend([v.w, v.h, f64::from(v.kind as u8), f64::from(v.pin), v.hint, v.key, v.span].map(f64::to_bits));
            }
            for e in &edges {
                given.extend([e.tail as u64, e.head as u64, e.minlen as u64, e.tail_fixed.into(), e.head_fixed.into()]);
                given.extend([e.label_w, e.label_h, e.tail_dx, e.head_dx].map(f64::to_bits));
            }
            if let Some(past) = self.laid[q].iter().find(|past| past.given == given) {
                return past.clone();
            }
        }
        let size = layered(&mut nodes, &mut edges, self.opt);
        let laid = Rc::new(Laid { given, nodes, edges, size });
        if self.ordered {
            self.laid[q].push(laid.clone());
        }
        laid
    }

    // Finds the sides of the groups that edges cross.
    fn choose_sides(&mut self) {
        for q in 0..self.levels.len() {
            for i in 0..self.levels[q].ports.len() {
                let Port { e, inner, out, side, .. } = self.levels[q].ports[i];
                if self.passes(inner, e, out) {
                    self.set_side(inner, e, out, side);
                }
            }
            let level = &self.levels[q];
            if !level.edges.iter().any(|le| self.passes(le.a, le.e, true) || self.passes(le.b, le.e, false)) {
                continue;
            }
            let Built { mut nodes, mut edges, .. } = self.build(level, false);
            orient(&nodes, &mut edges);
            rank(&mut nodes, &edges, 1);
            let start = level.dir.start();
            for (i, edge) in edges[..level.edges.len()].iter().enumerate() {
                let LevelEdge { e, a, b, .. } = self.levels[q].edges[i];
                let (leaves, arrives) = if edge.reversed { (start, start.opposite()) } else { (start.opposite(), start) };
                if self.passes(a, e, true) {
                    self.set_side(a, e, true, leaves);
                }
                if self.passes(b, e, false) {
                    self.set_side(b, e, false, arrives);
                }
            }
        }
    }

    // Lays out one level, whose groups have their sizes, around its own origin.
    fn place_level(&mut self, q: usize) {
        let Built { nodes, edges, dummies } = self.build(&self.levels[q], true);
        let laid = self.lay_out(q, nodes, edges);
        let mut level = std::mem::replace(&mut self.levels[q], Level::new(None, Dir::TB, Vec::new()));
        let group = level.id.map(|id| &self.nodes[id]);
        let (vertical, flip) = (level.dir.is_vertical(), level.dir.is_flipped());
        let (across, along) = (laid.size.width, laid.size.height);
        let (content_w, content_h) = if vertical { (across, along) } else { (along, across) };
        let (pad_x, pad_top, pad_bottom, min_w) =
            group.map_or((0.0, 0.0, 0.0, 0.0), |group| (group.pad_x, group.pad_top, group.pad_bottom, group.min_w));
        let box_w = max(content_w + 2.0 * pad_x, min_w);
        let box_h = content_h + pad_top + pad_bottom;
        let off_x = (box_w - content_w) / 2.0;
        let turn = |[x, y]: [f64; 2]| {
            let y = if flip { along - y } else { y };
            if vertical { [off_x + x, pad_top + y] } else { [off_x + y, pad_top + x] }
        };
        let axis = if vertical { 0.0 } else { 1.0 };
        let convert = |points: &[[f64; 2]]| -> Vec<[f64; 3]> {
            points.iter().map(|&point| turn(point)).map(|[x, y]| [x, y, axis]).collect()
        };

        for (&item, node) in level.items.iter().zip(&laid.nodes) {
            [self.nodes[item].x, self.nodes[item].y] = turn([node.x, node.y]);
        }
        let (edges, port_edges) = laid.edges.split_at(level.edges.len());
        for (le, edge) in level.edges.iter_mut().zip(edges) {
            le.route = convert(&edge.points);
            let e = &mut self.edges[le.e];
            if e.label_w > 0.0 {
                [e.label_x, e.label_y] = turn([edge.label_x, edge.label_y]);
            }
        }
        // Only the ports at the start or end of the flow have an edge here.
        let mut port_edges = port_edges.iter();
        for (port, dummy) in level.ports.iter_mut().zip(dummies) {
            if let Some(edge) = dummy.and_then(|_| port_edges.next()) {
                port.route = convert(&edge.points);
                let [x, y, _] = port.route[if port.out { port.route.len() - 1 } else { 0 }];
                [port.x, port.y] = port.side.project([x, y], box_w, box_h);
                let at = if port.out { port.route.len() } else { 0 };
                port.route.insert(at, [port.x, port.y, axis]);
                continue;
            }
            let item = &self.nodes[port.inner];
            let [x, y] = if self.passes(port.inner, port.e, port.out) {
                let inner = self.inner_port(port.inner, port.e, port.out);
                [item.x + (inner.x - item.w / 2.0), item.y + (inner.y - item.h / 2.0)]
            } else {
                match port.side {
                    Side::Top => [item.x, item.y - item.h / 2.0],
                    Side::Bottom => [item.x, item.y + item.h / 2.0],
                    Side::Left => [item.x - item.w / 2.0, item.y],
                    Side::Right => [item.x + item.w / 2.0, item.y],
                }
            };
            [port.x, port.y] = port.side.project([x, y], box_w, box_h);
            let axis = port.side.axis();
            port.route = vec![[x, y, axis], [port.x, port.y, axis]];
            if !port.out {
                port.route.reverse();
            }
        }
        match level.id {
            Some(id) => (self.nodes[id].w, self.nodes[id].h) = (box_w, box_h),
            None => self.total = Size { width: box_w, height: box_h },
        }
        self.levels[q] = level;
    }

    fn place(&mut self) {
        self.choose_sides();
        // Lay out children first so their sizes are known.
        for q in (0..self.levels.len()).rev() {
            self.place_level(q);
        }
        for q in 0..self.levels.len() {
            let (ox, oy) = (self.levels[q].x, self.levels[q].y);
            for i in 0..self.levels[q].items.len() {
                let item = self.levels[q].items[i];
                let node = &mut self.nodes[item];
                node.shift(ox, oy);
                if node.is_group {
                    let child = &mut self.levels[self.level_in[item]];
                    child.x = node.x - node.w / 2.0;
                    child.y = node.y - node.h / 2.0;
                }
            }
        }
        for level in &self.levels {
            for le in &level.edges {
                // The levels that an end of the edge is in, up to this one.
                let inside = |end: usize| {
                    std::iter::successors(Some(end), |&item| self.nodes[item].parent)
                        .take_while(|&item| self.nodes[item].parent != level.id)
                        .map(|item| &self.levels[self.level_around(item)])
                        .collect::<Vec<_>>()
                };
                let mut route = Vec::new();
                for outward in inside(self.edges[le.e].src) {
                    append(&mut route, &outward.port(le.e, true).route, outward);
                }
                append(&mut route, &le.route, level);
                for inward in inside(self.edges[le.e].dst).into_iter().rev() {
                    append(&mut route, &inward.port(le.e, false).route, inward);
                }
                let e = &mut self.edges[le.e];
                e.route = route;
                if e.label_w > 0.0 {
                    e.label_x += level.x;
                    e.label_y += level.y;
                }
            }
        }
    }

    fn crossings(&self) -> usize {
        route_crossings(self.nodes, self.edges, Style::of(self.opt))
    }

    // Lays the graph out again, and keeps the result only if fewer edges cross. Returns whether it did.
    fn place_again(&mut self, before: usize) -> bool {
        let first = (self.nodes.to_vec(), self.edges.to_vec(), self.levels.clone(), self.total);
        self.place();
        if self.crossings() < before {
            return true;
        }
        self.nodes.clone_from_slice(&first.0);
        self.edges.clone_from_slice(&first.1);
        self.levels = first.2;
        self.total = first.3;
        false
    }

    fn solve(&mut self) {
        // The flat layout ignores group boxes, so independent ordering may yield fewer crossings.
        self.keyed = self.flat.is_some();
        self.place();
        let mut crossings = None;
        if let Some(least) = self.flat.as_ref().map(|flat| flat.crossings) {
            let own = self.crossings();
            crossings = Some(own);
            if own as f64 > least as f64 * FLAT_SLACK + FLAT_SPARE {
                self.keyed = false;
                if self.place_again(own) {
                    // Refining the port order then rarely helps enough to justify another layout.
                    return;
                }
                self.keyed = true;
            }
        }
        if self.ordered && self.refine_ports() {
            let before = crossings.unwrap_or_else(|| self.crossings());
            if before > 0 {
                self.place_again(before);
            }
        }
    }

    // Finds where the routes outside each group lead from its ports. Returns whether that is not
    // the order that the ports have.
    fn refine_ports(&mut self) -> bool {
        let mut again = false;
        for level in &mut self.levels {
            let Some(id) = level.id else { continue };
            let group = &self.nodes[id];
            let axis = usize::from(!level.dir.is_vertical());
            let end = level.dir.start().opposite();
            let mut seen = Vec::new();
            for port in level.ports.iter_mut().filter(|port| port.side == end) {
                // Skip the straight run out of the port to find where the edge turns.
                let route = &self.edges[port.e].route;
                let (bx, by) = (level.x + port.x, level.y + port.y);
                let here = |point: &[f64; 3]| (point[0] - bx).abs() < 0.01 && (point[1] - by).abs() < 0.01;
                let at = if port.out { route.iter().rposition(here) } else { route.iter().position(here) };
                let Some(at) = at else { continue };
                let turned = |point: &&[f64; 3]| (point[axis] - route[at][axis]).abs() >= IN_LINE;
                let next = if port.out { route[at + 1..].iter().find(turned) } else { route[..at].iter().rev().find(turned) };
                let Some(next) = next else { continue };
                port.hint = next[axis] - if axis == 0 { group.x - group.w / 2.0 } else { group.y - group.h / 2.0 };
                seen.push((if axis == 0 { port.x } else { port.y }, port.hint));
            }
            seen.sort_by(|p, q| p.0.total_cmp(&q.0));
            again |= seen.windows(2).any(|pair| pair[0].1 > pair[1].1);
        }
        again
    }
}
