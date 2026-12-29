use super::{BEND_SNAP, Graph, IN_LINE, Kind, LEAN_CLEAR, LNode, LayeredOptions, MIN_PITCH, PORT_PITCH, SNAP, TWIN, compare};
use crate::js::{max, min};
use std::ops::Range;

/// What the end of a segment is to the node it meets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// It is not the end of an edge, or may not move along the node's side.
    Held,
    Leaves,
    Arrives,
}

/// The kinds of the ends of every segment.
pub struct Ends {
    pub from: Vec<End>,
    pub to: Vec<End>,
}

impl Ends {
    // Those on the side of a node that its edges arrive at (`up`), or on the other.
    fn on(&self, up: bool) -> &[End] {
        if up { &self.to } else { &self.from }
    }

    fn can_move(&self, e: usize, up: bool) -> bool {
        self.on(up)[e] != End::Held
    }
}

fn clamp(x: f64, lo: f64, hi: f64) -> f64 {
    max(lo, min(hi, x))
}

impl Graph {
    // The segments on one side of a node, in the order of the nodes they lead to.
    fn side(&self, v: usize, up: bool) -> Vec<usize> {
        let (list, other) = if up { (&self.pred, &self.from) } else { (&self.succ, &self.to) };
        let mut edges = list.of(v).to_vec();
        edges.sort_unstable_by_key(|&e| (self.pos[other[e]], e));
        edges
    }

    // Where the ends on one side of the nodes are, from the middle of the side.
    fn offsets_on(&mut self, up: bool) -> &mut Vec<f64> {
        if up { &mut self.to_dx } else { &mut self.from_dx }
    }

    /// The node that a segment leads to, up or down, and the place of its end there.
    fn end(&self, xs: &[f64], e: usize, up: bool) -> (usize, f64) {
        if up { (self.from[e], xs[self.from[e]] + self.from_dx[e]) } else { (self.to[e], xs[self.to[e]] + self.to_dx[e]) }
    }

    fn is_bare(&self, empty: &[bool], v: usize) -> bool {
        self.kind[v] == Kind::Dummy && empty[self.rank[v]]
    }

    // The segment of an edge that reaches the next point held in place, on the way up from segment
    // `e` or down: past the bends in ranks that hold nothing else.
    fn follow(&self, empty: &[bool], mut e: usize, up: bool) -> usize {
        loop {
            let u = if up { self.from[e] } else { self.to[e] };
            let next = if up { self.pred.of(u) } else { self.succ.of(u) };
            match next.first() {
                Some(&next) if self.is_bare(empty, u) => e = next,
                _ => return e,
            }
        }
    }
}

/// The ends of edges that may move along one side of a node.
struct SideEnds {
    ids: Vec<usize>,
    /// The least gap before each end.
    room: Vec<f64>,
    total: f64,
}

// The ends are ordered by their opposite nodes to avoid crossings.
// When there is too little room for a full pitch between each pair, the edges that leave side by
// side move closer together, since they have no arrowheads to keep apart. With less room still,
// neighbours that run the same way share a place, which keeps an arrowhead apart from an edge
// that leaves beside it.
fn side_ends(g: &Graph, v: usize, up: bool, span: f64, ends: &Ends) -> SideEnds {
    let mut ids = g.side(v, up);
    ids.retain(|&e| ends.can_move(e, up));
    let mut room = vec![0.0; ids.len()];
    let kinds = ends.on(up);
    let shares: [fn(bool, bool) -> f64; 3] =
        [|_, _| 1.0, |leaves, _| if leaves { 0.5 } else { 1.0 }, |_, same| if same { 0.0 } else { 1.0 }];
    let mut total = 0.0;
    for share in shares {
        total = 0.0;
        for k in 1..ids.len() {
            let same = kinds[ids[k]] == kinds[ids[k - 1]];
            room[k] = share(same && kinds[ids[k]] == End::Leaves, same);
            total += room[k];
        }
        if total == 0.0 || span / total >= MIN_PITCH {
            break;
        }
    }
    if total > 0.0 {
        let pitch = min(PORT_PITCH, span / total);
        room.iter_mut().for_each(|r| *r *= pitch);
        total *= pitch;
    }
    SideEnds { ids, room, total }
}

fn spread_span(g: &Graph, nodes: &[LNode], v: usize) -> Option<f64> {
    let span = min(nodes[v].span, g.w[v]);
    (span > 0.0 && nodes[v].kind == Kind::Node).then_some(span)
}

/// Gives the edges that meet one side of a node places of their own along it, around its middle.
pub fn spread(g: &mut Graph, nodes: &[LNode], ends: &Ends) {
    for v in 0..g.real {
        let Some(span) = spread_span(g, nodes, v) else { continue };
        for up in [true, false] {
            let SideEnds { ids, room, total } = side_ends(g, v, up, span, ends);
            if total == 0.0 {
                continue;
            }
            let mut at = -total / 2.0;
            for (id, room) in ids.into_iter().zip(room) {
                at += room;
                g.offsets_on(up)[id] = at;
            }
        }
    }
}

/// Aligns border ports with the ends on their nodes so edges run straight across the gap.
/// Ports are kept `edge_sep` apart while placed, more than ends on a short side get, so
/// without this an edge turns outside the border and again in the gap.
/// Leaves a rank alone unless every port can move without passing or meeting its neighbors.
pub fn align_ports(g: &Graph, xs: &mut [f64], empty: &[bool]) {
    for (r, kind) in [(0, Kind::StartPort), (g.max_rank, Kind::EndPort)] {
        let up = kind == Kind::EndPort;
        let layer = &g.order[g.layer(r)];
        let mut to: Vec<f64> = Vec::with_capacity(layer.len());
        for &v in layer {
            let [e] = *(if up { g.pred.of(v) } else { g.succ.of(v) }) else { break };
            let (_, at) = g.end(xs, g.follow(empty, e, up), up);
            if g.kind[v] != kind || to.last().is_some_and(|last| at < last + TWIN) {
                break;
            }
            to.push(at);
        }
        if to.len() == layer.len() {
            for (&v, at) in layer.iter().zip(to) {
                xs[v] = at;
            }
        }
    }
}

/// How many ends that may move along it each node has on the side its edges arrive at, and on
/// the other. An end that has a side to itself keeps to the middle; ends that share one cannot
/// all be there, so those may move.
pub struct FreeEnds {
    up: Vec<usize>,
    down: Vec<usize>,
}

impl FreeEnds {
    pub fn new(g: &Graph, ends: &Ends) -> Self {
        let mut free = FreeEnds { up: vec![0; g.w.len()], down: vec![0; g.w.len()] };
        for e in 0..g.from.len() {
            free.up[g.to[e]] += usize::from(ends.can_move(e, true));
            free.down[g.from[e]] += usize::from(ends.can_move(e, false));
        }
        free
    }

    fn on(&self, up: bool) -> &[usize] {
        if up { &self.up } else { &self.down }
    }
}

/// Brings the labels and bends of each edge into line with an end of the edge, so that it runs
/// straight from that end and turns once, at the other: with the end that has fewer edges beside
/// it on its node, which is the one nearer the middle of its side, or else with the other, and
/// as near to that as what is beside them in their ranks leaves room. The other end may then move
/// along its node to meet the line. Bends in ranks that hold nothing else are left to `straighten`.
/// An edge with no one line that all of its labels and bends have room on has each brought into
/// line with the nearest point above or below that is held in place.
pub fn align_labels(g: &Graph, nodes: &[LNode], xs: &mut [f64], free: &FreeEnds, opt: &LayeredOptions, empty: &[bool]) {
    let sep = opt.edge_sep;
    let placed = |v: usize| g.kind[v].is_dummy() && !g.is_bare(empty, v);
    // Where segment `e` ends on the way up or down, and how many ends share that side of the node
    // there: none for a point that is not on a node.
    let end = |xs: &[f64], e: usize, up: bool| {
        let (u, x) = g.end(xs, e, up);
        (x, if nodes.get(u).is_some_and(|node| node.kind == Kind::Node) { free.on(!up)[u] } else { 0 })
    };
    // The room the neighbours in its rank leave a label or bend: a full gap from a node or between
    // two labels, half of one between a label and a line that passes it.
    let room = |xs: &[f64], v: usize| {
        let layer = g.layer(g.rank[v]);
        let i = layer.start + g.pos[v];
        let clear = |other: usize| {
            let gap = if g.kind[other] == Kind::Node {
                opt.node_sep / 2.0 + sep / 2.0
            } else if g.kind[other] == g.kind[v] {
                sep
            } else {
                sep / 2.0
            };
            g.w[other] / 2.0 + g.w[v] / 2.0 + gap
        };
        let least = if i > layer.start { xs[g.order[i - 1]] + clear(g.order[i - 1]) } else { f64::NEG_INFINITY };
        let most = if i + 1 < layer.end { xs[g.order[i + 1]] - clear(g.order[i + 1]) } else { f64::INFINITY };
        (least, most)
    };
    // The place between `lo` and `hi` that is in line with one of two ends, or else nearest the first choice.
    let choose = |x: f64, up: (f64, usize), down: (f64, usize), lo: f64, hi: f64| {
        let up_first = if up.1 != down.1 { up.1 < down.1 } else { (up.0 - x).abs() <= (down.0 - x).abs() };
        let choices = if up_first { [up.0, down.0] } else { [down.0, up.0] };
        choices.into_iter().find(|&c| c >= lo && c <= hi).unwrap_or_else(|| clamp(choices[0], lo, hi))
    };
    let mut done = vec![false; g.w.len()];
    for r in 1..g.max_rank {
        for i in g.layer(r) {
            if !placed(g.order[i]) || done[g.order[i]] {
                continue;
            }
            // The edge's labels and bends from its first node to its last, and the room they share.
            let mut first = g.pred.of(g.order[i])[0];
            while g.kind[g.from[first]].is_dummy() {
                first = g.pred.of(g.from[first])[0];
            }
            let mut last = first;
            let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
            let mut chain = Vec::new();
            while g.kind[g.to[last]].is_dummy() {
                let d = g.to[last];
                last = g.succ.of(d)[0];
                if !placed(d) {
                    continue;
                }
                done[d] = true;
                chain.push(d);
                let (least, most) = room(xs, d);
                lo = lo.max(least);
                hi = hi.min(most);
            }
            if lo <= hi {
                let x = choose(xs[chain[0]], end(xs, first, true), end(xs, last, false), lo, hi);
                for d in chain {
                    xs[d] = x;
                }
                continue;
            }
            for d in chain {
                let (least, most) = room(xs, d);
                if least > most {
                    continue;
                }
                let above = end(xs, g.follow(empty, g.pred.of(d)[0], true), true);
                let below = end(xs, g.follow(empty, g.succ.of(d)[0], false), false);
                xs[d] = choose(xs[d], above, below, least, most);
            }
        }
    }
}

struct Side {
    v: usize,
    up: bool,
    span: f64,
    ends: SideEnds,
    // The ends that may move and those that are held.
    all: Vec<usize>,
}

/// Once the nodes have their places, moves an end along its side when that lets its edge run
/// straight: when the point the edge runs to, or some part of the side it runs to, is in line
/// with the end's own side. Any other end leans towards the point its edge runs to, where its
/// side is long enough, and an end with a side to itself stays in the middle. On a group, the
/// ends keep clear of the points where other edges pass through its border.
pub fn settle(g: &mut Graph, nodes: &[LNode], xs: &[f64], ends: &Ends, free: &FreeEnds, empty: &[bool]) {
    // Where the end of segment `e` on node `v` should be, from the middle of its side. The edge is
    // followed up from the segment or down, past the bends in ranks that hold nothing else, to
    // where it next comes to a point that is held in place or to another node's side.
    let wanted = |g: &Graph, e: usize, &Side { v, up, span, .. }: &Side, again: bool| {
        if free.on(up)[v] < 2 {
            return 0.0;
        }
        let e = g.follow(empty, e, up);
        let (u, point) = g.end(xs, e, up);
        // Once the other end has its place, this one comes into line with it if it can.
        if again && (point - xs[v]).abs() <= span / 2.0 + IN_LINE {
            return clamp(point - xs[v], -span / 2.0, span / 2.0);
        }
        // The part of the other side that its end may move along, if it may move.
        let mut middle = point;
        let mut width = 0.0;
        if nodes.get(u).is_some_and(|node| node.kind == Kind::Node) && ends.can_move(e, !up) && free.on(!up)[u] >= 2 {
            width = max(0.0, min(nodes[u].span, g.w[u]));
            if width > 0.0 {
                middle = xs[u];
            }
        }
        let lo = max(xs[v] - span / 2.0, middle - width / 2.0);
        let hi = min(xs[v] + span / 2.0, middle + width / 2.0);
        // Two sides with no part in line: the end leans towards the other, if its side is long enough.
        if lo > hi + IN_LINE {
            let lean = max(0.0, span / 2.0 - LEAN_CLEAR);
            return clamp(point - xs[v], -lean, lean);
        }
        // Both ends settle on one place in the part the two sides share: nearer the middle of the narrower.
        let place = (xs[v] * width + middle * span) / (width + span);
        clamp(place, lo, hi) - xs[v]
    };
    // End order and spacing stay fixed across passes; held ends divide free ends into runs.
    let mut sides = Vec::new();
    for v in 0..g.real {
        let Some(span) = spread_span(g, nodes, v) else { continue };
        for up in [true, false] {
            let side = side_ends(g, v, up, span, ends);
            if !side.ids.is_empty() {
                sides.push(Side { v, up, span, ends: side, all: g.side(v, up) });
            }
        }
    }
    // The ends of an edge follow each other, so the nodes are gone over until none moves: a few
    // times at most, in practice.
    for pass in 0..6 {
        let mut moved = false;
        for side in &sides {
            let SideEnds { ids, room, .. } = &side.ends;
            let mut k = 0;
            let mut size = 0;
            let mut lo = -side.span / 2.0;
            for i in 0..=side.all.len() {
                let held = side.all.get(i).copied();
                if held.is_some_and(|e| ends.can_move(e, side.up)) {
                    size += 1;
                    continue;
                }
                let held = held.map(|e| g.offsets_on(side.up)[e]);
                let hi = held.map_or(side.span / 2.0, |at| at - PORT_PITCH);
                // Isotonic fitting preserves order and spacing by pooling neighbours that are too close.
                let mut pools: Vec<(f64, usize)> = Vec::new();
                let mut total = 0.0;
                for j in k..k + size {
                    if j > k {
                        total += room[j];
                    }
                    pools.push((wanted(g, ids[j], side, pass > 0) - total, 1));
                    // Keep ends together when spacing forced them to share a place.
                    let mut together = j > k && room[j] == 0.0;
                    while let [.., before, last] = pools.as_mut_slice() {
                        if !together && before.0 / before.1 as f64 <= last.0 / last.1 as f64 {
                            break;
                        }
                        together = false;
                        before.0 += last.0;
                        before.1 += last.1;
                        pools.pop();
                    }
                }
                let mut before = 0.0;
                let mut j = k;
                for (sum, count) in pools {
                    // Center the run if it cannot fit between held ends.
                    let level = if hi - total < lo { (lo + hi - total) / 2.0 } else { clamp(sum / count as f64, lo, hi - total) };
                    for _ in 0..count {
                        if j > k {
                            before += room[j];
                        }
                        let at = &mut g.offsets_on(side.up)[ids[j]];
                        moved |= (*at - level - before).abs() > 0.01;
                        *at = level + before;
                        j += 1;
                    }
                }
                k += size;
                size = 0;
                if let Some(at) = held {
                    lo = at + PORT_PITCH;
                }
            }
        }
        if !moved {
            break;
        }
    }
}

// Nodes that are in line with each other and move as one.
struct Blocks {
    of: Vec<usize>,
    members: Vec<Vec<usize>>,
}

impl Blocks {
    fn join(&mut self, x: usize, y: usize) {
        let (mut keep, mut drop) = (self.of[x], self.of[y]);
        if keep == drop {
            return;
        }
        if self.members[keep].len() < self.members[drop].len() {
            (keep, drop) = (drop, keep);
        }
        let dropped = std::mem::take(&mut self.members[drop]);
        for &v in &dropped {
            self.of[v] = keep;
        }
        self.members[keep].extend(dropped);
    }
}

/// Brings edges that are nearly straight into line, by moving a node or bend a little across the
/// flow along with everything it is in line with already, where the nodes beside them leave room.
/// What is in line stays in line, so each move leaves one more edge straight.
pub fn snap(g: &Graph, xs: &mut [f64], empty: &[bool], opt: &LayeredOptions) {
    // Each edge from one point that is held in place to the next, past the bends in ranks that hold nothing else.
    let whole = (0..g.from.len()).filter(|&e| !g.is_bare(empty, g.from[e]));
    let runs: Vec<(usize, usize)> = whole.map(|e| (e, g.follow(empty, e, false))).collect();
    let off = |xs: &[f64], (e, f): (usize, usize)| xs[g.to[f]] + g.to_dx[f] - xs[g.from[e]] - g.from_dx[e];
    let n = g.w.len();
    let mut blocks = Blocks { of: (0..n).collect(), members: (0..n).map(|v| vec![v]).collect() };
    let mut near = Vec::new();
    for &run in &runs {
        let d = off(xs, run).abs();
        if d < 0.01 {
            blocks.join(g.from[run.0], g.to[run.1]);
        } else if d <= BEND_SNAP {
            near.push((d, run));
        }
    }
    near.sort_by(|a, b| compare(a.0, b.0));
    // Whether every node of a block can move by `shift` and keep its room from those beside it.
    let free = |xs: &[f64], blocks: &Blocks, id: usize, shift: f64| {
        blocks.members[id].iter().all(|&v| {
            let layer = g.layer(g.rank[v]);
            let i = layer.start + g.pos[v];
            let apart = |other: usize| g.half_room(opt, v) + g.half_room(opt, other) - 0.01;
            let clear_before = i == layer.start || {
                let other = g.order[i - 1];
                blocks.of[other] == id || xs[v] + shift - xs[other] >= apart(other)
            };
            let clear_after = i + 1 == layer.end || {
                let other = g.order[i + 1];
                blocks.of[other] == id || xs[other] - xs[v] - shift >= apart(other)
            };
            clear_before && clear_after
        })
    };
    for (_, run) in near {
        let (a, b) = (g.from[run.0], g.to[run.1]);
        let d = off(xs, run);
        if d.abs() < 0.01 {
            blocks.join(a, b);
            continue;
        }
        let (upper, lower) = (blocks.of[a], blocks.of[b]);
        if d.abs() > BEND_SNAP || upper == lower {
            continue;
        }
        // The smaller of the two blocks moves, if it can; else the other.
        let mut moves = [(upper, d), (lower, -d)];
        if blocks.members[upper].len() > blocks.members[lower].len() {
            moves.reverse();
        }
        for (id, shift) in moves {
            if d.abs() > SNAP && !blocks.members[id].iter().all(|&v| g.kind[v] == Kind::Dummy) {
                continue;
            }
            if free(xs, &blocks, id, shift) {
                for &v in &blocks.members[id] {
                    xs[v] += shift;
                }
                blocks.join(a, b);
                break;
            }
        }
    }
}

/// Marks the ranks that hold nothing but the bends of edges.
pub fn empty_ranks(g: &Graph) -> Vec<bool> {
    let only_bends = |r: usize| {
        let layer = &g.order[g.layer(r)];
        r > 0 && r < g.max_rank && !layer.is_empty() && layer.iter().all(|&v| g.kind[v] == Kind::Dummy)
    };
    (0..=g.max_rank).map(only_bends).collect()
}

// Puts the bends `run` on the straight line between the two points that their edge is held at.
fn between(g: &Graph, xs: &[f64], run: &Range<usize>) -> (f64, f64) {
    let (_, from) = g.end(xs, g.pred.of(run.start)[0], true);
    let (_, to) = g.end(xs, g.succ.of(run.end - 1)[0], false);
    (from, to)
}

fn on_way(from: f64, to: f64, run: &Range<usize>, d: usize) -> f64 {
    from + ((to - from) * (d - run.start + 1) as f64) / (run.len() + 1) as f64
}

/// Moves the bends in ranks that hold only bends onto the straight line between the nearest points
/// of their edges that are held in place, and marks the ones that can be left out of the route.
/// `bends` gives each edge's run of bends, one in every rank. `sep` is the room kept between the
/// bends of twin edges, or 0 to leave those out as well.
pub fn straighten(g: &Graph, xs: &mut [f64], empty: &[bool], bends: &[Range<usize>], sep: f64, on_line: &mut [bool]) {
    let mut want = vec![0.0; xs.len()];
    // The points that each bend's edge runs between, across the ranks that hold only bends.
    let mut ends = vec![(0.0, 0.0); xs.len()];
    for bends in bends {
        let mut d = bends.start;
        while d < bends.end {
            let stop = (d..bends.end).find(|&k| !empty[g.rank[k]]).unwrap_or(bends.end);
            if stop > d {
                let run = d..stop;
                let (from, to) = between(g, xs, &run);
                for k in run.clone() {
                    want[k] = on_way(from, to, &run, k);
                    ends[k] = (from, to);
                }
            }
            d = stop + 1;
        }
    }

    // Nothing in such a rank is in a bend's way, so each one goes onto its line and out of the
    // route. Only twins stay: bends of edges that run between the same two points, which would
    // otherwise be drawn as one. They take places a little apart, around the line.
    for r in (1..g.max_rank).filter(|&r| empty[r]) {
        let mut row = g.order[g.layer(r)].to_vec();
        row.sort_by(|&a, &b| compare(ends[a].0, ends[b].0).then(compare(ends[a].1, ends[b].1)).then(a.cmp(&b)));
        let mut rest = row.as_mut_slice();
        while let Some(&first) = rest.first() {
            let twin = |d: usize| (ends[d].0 - ends[first].0).abs() < TWIN && (ends[d].1 - ends[first].1).abs() < TWIN;
            let count = rest.iter().position(|&d| !twin(d)).unwrap_or(rest.len());
            let (twins, after) = rest.split_at_mut(count);
            // The twins keep the order the rank gave them, so that two edges do not swap sides on the way.
            twins.sort_unstable_by_key(|&d| g.pos[d]);
            for (k, &d) in twins.iter().enumerate() {
                xs[d] = want[d] + (k as f64 - (count - 1) as f64 / 2.0) * sep;
                on_line[d] |= count == 1 || sep == 0.0;
            }
            rest = after;
        }
    }
}

/// In a rank that holds labels and bends but no nodes, a bend is there to take its edge straight
/// through between the labels. Where the edge would pass clear of every label anyway, the bend
/// is left out, and the edge turns in the whole height between the ranks on either side.
pub fn past_labels(g: &Graph, xs: &mut [f64], bends: &[Range<usize>], clear: f64, on_line: &mut [bool]) {
    let labelled = |r: usize| {
        let layer = &g.order[g.layer(r)];
        layer.iter().any(|&v| g.kind[v] == Kind::Label) && layer.iter().all(|&v| g.kind[v].is_dummy())
    };
    let labelled: Vec<bool> = (0..=g.max_rank).map(|r| r > 0 && r < g.max_rank && labelled(r)).collect();
    if !labelled.contains(&true) {
        return;
    }
    for bends in bends {
        for d in bends.clone() {
            if g.kind[d] != Kind::Dummy || !labelled[g.rank[d]] {
                continue;
            }
            // The points on either side that the edge is held at, past any bends already left out.
            let mut run = d..d + 1;
            while run.start > bends.start && on_line[run.start - 1] {
                run.start -= 1;
            }
            while run.end < bends.end && on_line[run.end] {
                run.end += 1;
            }
            let (from, to) = between(g, xs, &run);
            let lo = min(from, to) - clear;
            let hi = max(from, to) + clear;
            let blocks = |&v: &usize| g.kind[v] == Kind::Label && xs[v] + g.w[v] / 2.0 > lo && xs[v] - g.w[v] / 2.0 < hi;
            if g.order[g.layer(g.rank[d])].iter().any(blocks) {
                continue;
            }
            on_line[d] = true;
            // The bends left out between the two points lie on the line between them.
            for k in run.clone() {
                xs[k] = on_way(from, to, &run, k);
            }
        }
    }
}
