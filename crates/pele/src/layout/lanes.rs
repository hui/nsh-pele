//! Layout for swimlanes. Every top-level group is a lane: a band that runs the length of the
//! diagram along the flow. Ranks are shared by all lanes, so a step sits level with the steps
//! that happen at the same time in other lanes, and each node stays inside its own lane.

use super::compound::{CEdge, CNode, Dir, Size};
use super::layered::{Kind, LEdge, LNode, LayeredOptions, orient, rank};
use crate::js::{max, min, round};
use crate::util::hash::HashSet;
use std::ops::Range;

const LANE_HEAD: f64 = 34.0;
pub const LANE_PAD: f64 = 24.0;
const SWEEPS: usize = 8;
const MAX_DUMMIES: usize = 20000;
const MAX_HOPS: usize = 10000;
const ROUTE_BUDGET: usize = 2_000_000;
/// Parallel lines closer than this are drawn as one.
const NEAR: f64 = 4.0;
const ROUNDS: usize = 3;
const RELAY: usize = 8;
const TURN: f64 = 20.0;
/// The room a lane keeps beside a handoff along its margin, and how much of it is between the
/// handoff and the lane's items.
const MARGIN: f64 = 20.0;
const LEG: f64 = 14.0;
const CLOSE: f64 = 3.0;

fn sign(n: f64) -> f64 {
    if n == 0.0 { 0.0 } else { n.signum() }
}

/// Turns places across and along the flow into points.
#[derive(Clone, Copy)]
struct Axes {
    sideways: bool,
    flipped: bool,
    /// The sum of a place along the flow and the same place seen from the end.
    span: f64,
}

impl Axes {
    fn flip(self, along: f64) -> f64 {
        if self.flipped { self.span - along } else { along }
    }

    fn point(self, [across, along]: [f64; 2]) -> [f64; 2] {
        if self.sideways { [self.flip(along), across] } else { [across, self.flip(along)] }
    }

    fn axis(self) -> f64 {
        if self.sideways { 1.0 } else { 0.0 }
    }

    // The size of something across the flow and along it.
    fn turn(self, w: f64, h: f64) -> (f64, f64) {
        if self.sideways { (h, w) } else { (w, h) }
    }
}

/// A node or a bend, in its rank.
#[derive(Clone, Default)]
struct Item {
    rank: usize,
    lane: usize,
    size: f64,
    depth: f64,
    bend: bool,
    /// The items it is joined to in the ranks before and after.
    up: Vec<usize>,
    down: Vec<usize>,
    /// Its place across the flow.
    at: f64,
}

struct Lanes<'a> {
    nodes: &'a mut [CNode],
    edges: &'a mut [CEdge],
    opt: &'a LayeredOptions,
    axes: Axes,
    lanes: Vec<usize>,
    is_lane: Vec<bool>,
    /// The nodes that are ranked and placed, and what stands for each in its rank.
    real: Vec<usize>,
    ranked: Vec<LNode>,
    lane_of: Vec<usize>,
    /// The relations between those, and the edge that each is.
    relations: Vec<LEdge>,
    edge_of: Vec<usize>,
    step: usize,
    /// Room a lane keeps around its items, so that the groups drawn around them stay inside it.
    pads: Vec<f64>,
    end_pad: f64,
}

struct Placed {
    size: Size,
    routed: Vec<bool>,
    margins: Vec<bool>,
    work: usize,
}

pub fn lane_layout(nodes: &mut [CNode], edges: &mut [CEdge], dir: Dir, opt: &LayeredOptions, lane_pad: f64) -> Size {
    if nodes.is_empty() {
        return Size::default();
    }
    let mut lanes = Lanes::new(nodes, edges, dir, opt, lane_pad);
    let mut plain = vec![false; lanes.relations.len()];
    let mut margins = vec![false; lanes.pads.len()];
    let mut placed = lanes.place(&plain, &margins);
    // A handoff that was given a simple route needs no room kept for it through the ranks it
    // passes, so the lanes are laid out again without it. A handoff that then loses its route
    // goes back to the ranked one. Routing is most of the work, so a large graph is laid out once.
    for round in 0..ROUNDS {
        if placed.work > ROUTE_BUDGET / RELAY {
            break;
        }
        let next: Vec<bool> = plain.iter().zip(&placed.routed).map(|(&on, &routed)| (round == 0 || on) && routed).collect();
        if next == plain && placed.margins == margins {
            break;
        }
        plain = next;
        margins = placed.margins;
        placed = lanes.place(&plain, &margins);
    }
    if plain.iter().zip(&placed.routed).any(|(&on, &routed)| on && !routed) {
        placed = lanes.place(&vec![false; plain.len()], &vec![false; margins.len()]);
    }
    placed.size
}

impl<'a> Lanes<'a> {
    fn new(nodes: &'a mut [CNode], edges: &'a mut [CEdge], dir: Dir, opt: &'a LayeredOptions, lane_pad: f64) -> Self {
        let n = nodes.len();
        let axes = Axes { sideways: !dir.is_vertical(), flipped: dir.is_flipped(), span: 0.0 };
        // Lanes in the order they were written. The graph lists groups last-declared first.
        let lanes: Vec<usize> = (0..n).rev().filter(|&i| nodes[i].parent.is_none() && nodes[i].is_group).collect();
        let mut slot = vec![None; n];
        for (k, &id) in lanes.iter().enumerate() {
            slot[id] = Some(k);
        }
        let mut has_child = vec![false; n];
        for parent in nodes.iter().filter_map(|node| node.parent) {
            has_child[parent] = true;
        }
        // What gets ranked and placed: nodes, and groups that are empty and so act as nodes.
        let real: Vec<usize> = (0..n).filter(|&i| slot[i].is_none() && (!nodes[i].is_group || !has_child[i])).collect();
        let mut item_of = vec![None; n];
        for (k, &i) in real.iter().enumerate() {
            item_of[i] = Some(k);
        }
        let ranked: Vec<LNode> = real
            .iter()
            .map(|&i| {
                let (across, along) = axes.turn(nodes[i].w, nodes[i].h);
                LNode::new(across, along, Kind::Node)
            })
            .collect();

        let (mut relations, mut edge_of) = (Vec::new(), Vec::new());
        let mut step = 1;
        let mut seen = HashSet::default();
        for (ei, e) in edges.iter().enumerate() {
            let (Some(a), Some(b)) = (item_of[e.src], item_of[e.dst]) else { continue };
            if a == b {
                continue;
            }
            if !seen.insert((a.min(b), a.max(b))) || e.label_w > 0.0 {
                step = 2;
            }
            let (label_w, label_h) = axes.turn(e.label_w, e.label_h);
            relations.push(LEdge { label_w, label_h, ..LEdge::new(a, b, e.minlen) });
            edge_of.push(ei);
        }

        let mut pads = vec![lane_pad; lanes.len().max(1)];
        let mut end_pad = lane_pad;
        let lane_of = real
            .iter()
            .map(|&i| {
                let mut top = i;
                let mut room = lane_pad;
                for _ in 0..MAX_HOPS {
                    let Some(parent) = nodes[top].parent else { break };
                    top = parent;
                    if slot[top].is_none() {
                        room += nodes[top].pad_x.max(nodes[top].pad_top).max(nodes[top].pad_bottom);
                    }
                }
                let lane = slot[top].unwrap_or(0);
                pads[lane] = max(pads[lane], room);
                end_pad = max(end_pad, room);
                lane
            })
            .collect();
        let is_lane = slot.iter().map(Option::is_some).collect();
        let mut lanes = Lanes { nodes, edges, opt, axes, lanes, is_lane, real, ranked, lane_of, relations, edge_of, step, pads, end_pad };
        orient(&lanes.ranked, &mut lanes.relations);
        rank(&mut lanes.ranked, &lanes.relations, step as i32);
        lanes
    }

    // The items a relation joins, the one in the higher rank first.
    fn ends(&self, k: usize) -> (usize, usize) {
        let e = &self.relations[k];
        if e.reversed { (e.head, e.tail) } else { (e.tail, e.head) }
    }

    fn span(&self, k: usize) -> usize {
        let (a, b) = self.ends(k);
        self.ranked[b].rank - self.ranked[a].rank
    }

    // The items: the real ones, then a bend for every rank a relation passes through. Also each
    // relation's bends, and the one that is its label.
    fn items(&self, plain: &[bool]) -> (Vec<Item>, Vec<Range<usize>>, Vec<Option<usize>>) {
        let mut items: Vec<Item> = self
            .ranked
            .iter()
            .zip(&self.lane_of)
            .map(|(v, &lane)| Item { rank: v.rank, lane, size: v.w, depth: v.h, ..Item::default() })
            .collect();
        let bent = |k: &usize| !plain[*k] && self.span(*k) > 1;
        let direct = (0..plain.len()).filter(bent).map(|k| self.span(k) - 1).sum::<usize>() > MAX_DUMMIES;
        let mut bends = Vec::with_capacity(plain.len());
        let mut labels = vec![None; plain.len()];
        for (k, e) in self.relations.iter().enumerate() {
            let (a, b) = self.ends(k);
            let (ra, rb) = (items[a].rank, items[b].rank);
            let first = items.len();
            let mut prev = a;
            if !direct && bent(&k) {
                let middle = ra + (rb - ra) / 2;
                let label_rank = if self.step == 2 && middle.is_multiple_of(2) { middle - 1 } else { middle };
                for r in ra + 1..rb {
                    // The edge crosses from its first lane to its last one evenly along the way.
                    let (from, to) = (items[a].lane as f64, items[b].lane as f64);
                    let lane = (from + round(((to - from) * (r - ra) as f64) / (rb - ra) as f64)) as usize;
                    let d = items.len();
                    items.push(Item { rank: r, lane, bend: true, up: vec![prev], ..Item::default() });
                    if e.label_w > 0.0 && r == label_rank {
                        (items[d].size, items[d].depth) = (e.label_w, e.label_h);
                        labels[k] = Some(d);
                    }
                    items[prev].down.push(d);
                    prev = d;
                }
            }
            items[prev].down.push(b);
            items[b].up.push(prev);
            bends.push(first..items.len());
        }
        (items, bends, labels)
    }

    fn gap(&self, a: &Item, b: &Item) -> f64 {
        if a.bend || b.bend { self.opt.edge_sep } else { self.opt.node_sep }
    }

    // How much of a lane the items of one rank take, side by side.
    fn run_size(&self, items: &[Item], run: &[usize]) -> f64 {
        run.windows(2).fold(items[run[0]].size, |size, pair| {
            let (a, b) = (&items[pair[0]], &items[pair[1]]);
            size + (self.gap(a, b) + b.size)
        })
    }

    // Across the flow: each lane's items start centered, then line up with their neighbours in
    // the same lane as far as the lane and the items beside them allow.
    fn place_across(&self, items: &mut [Item], rows: &[Vec<usize>], starts: &[f64], pads: &[f64]) {
        let runs = |items: &[Item], row: &[usize]| -> Vec<Vec<usize>> {
            row.chunk_by(|&a, &b| items[a].lane == items[b].lane).map(<[usize]>::to_vec).collect()
        };
        for row in rows {
            for run in runs(items, row) {
                let lane = items[run[0]].lane;
                let room = starts[lane] + pads[lane] + (starts[lane + 1] - pads[lane]);
                let mut at = (room - self.run_size(items, &run)) / 2.0;
                for (k, &i) in run.iter().enumerate() {
                    items[i].at = at + items[i].size / 2.0;
                    if let Some(&next) = run.get(k + 1) {
                        at += items[i].size + self.gap(&items[i], &items[next]);
                    }
                }
            }
        }
        for pass in 0..4 {
            for s in 1..rows.len() {
                let downward = pass % 2 == 0;
                let row = &rows[if downward { s } else { rows.len() - 1 - s }];
                let want: Vec<f64> = row
                    .iter()
                    .map(|&i| {
                        let near = if downward { &items[i].up } else { &items[i].down };
                        let same = near.iter().map(|&j| &items[j]).filter(|other| other.lane == items[i].lane);
                        let (sum, count) = same.fold((0.0, 0), |(sum, count), other| (sum + other.at, count + 1));
                        if count > 0 { sum / f64::from(count) } else { items[i].at }
                    })
                    .collect();
                let mut want = want.into_iter();
                for run in runs(items, row) {
                    let lane = items[run[0]].lane;
                    let mut floor = starts[lane] + pads[lane];
                    for (k, (&i, want)) in run.iter().zip(want.by_ref()).enumerate() {
                        items[i].at = max(want, floor + items[i].size / 2.0);
                        if let Some(&next) = run.get(k + 1) {
                            floor = items[i].at + items[i].size / 2.0 + self.gap(&items[i], &items[next]);
                        }
                    }
                    let mut ceil = starts[lane + 1] - pads[lane];
                    for (k, &i) in run.iter().enumerate().rev() {
                        items[i].at = min(items[i].at, ceil - items[i].size / 2.0);
                        if k > 0 {
                            ceil = items[i].at - items[i].size / 2.0 - self.gap(&items[run[k - 1]], &items[i]);
                        }
                    }
                }
            }
        }
    }

    // The room after each rank is for the relations that turn there or are only as long as they
    // were asked to be. Where just plain handoffs and straight lines pass, the ranks close up,
    // as far as the label of a handoff between them leaves it a line to sit on.
    fn room_after(&self, items: &[Item], bends: &[Range<usize>], plain: &[bool], ranks: usize) -> Vec<f64> {
        let full = self.opt.rank_sep / self.step as f64;
        if !plain.contains(&true) {
            return vec![full; ranks];
        }
        let mut sep = vec![full / CLOSE; ranks];
        for (k, e) in self.relations.iter().enumerate() {
            let (a, b) = self.ends(k);
            let passed = items[a].rank..items[b].rank;
            if plain[k] {
                if e.label_h > 0.0 && passed.len() <= self.step {
                    let shallow = min(items[a].depth, items[b].depth);
                    let room = min(full, (e.label_h + 2.0 * TURN - shallow / 2.0) / passed.len() as f64);
                    sep[passed].iter_mut().for_each(|sep| *sep = max(*sep, room));
                }
                continue;
            }
            if bends[k].is_empty() || passed.len() as i64 <= self.step as i64 * i64::from(e.minlen) {
                sep[passed].fill(full);
                continue;
            }
            let chain: Vec<usize> = std::iter::once(a).chain(bends[k].clone()).chain([b]).collect();
            for pair in chain.windows(2) {
                let (u, v) = (&items[pair[0]], &items[pair[1]]);
                if u.lane != v.lane || (u.at - v.at).abs() >= 0.5 {
                    sep[u.rank] = full;
                }
            }
        }
        sep
    }

    // Groups inside a lane are drawn around their members, deepest first.
    fn wrap_groups(&mut self) {
        let n = self.nodes.len();
        let mut inner: Vec<(usize, usize)> = Vec::new();
        for i in (0..n).filter(|&i| self.nodes[i].is_group && !self.is_lane[i] && self.real.binary_search(&i).is_err()) {
            let around = std::iter::successors(self.nodes[i].parent, |&p| self.nodes[p].parent);
            inner.push((around.take(MAX_HOPS).count(), i));
        }
        inner.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        const EMPTY: [f64; 4] = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        let mut boxes = vec![EMPTY; n];
        let is_lane = &self.is_lane;
        let grow = |boxes: &mut [[f64; 4]], c: &CNode| {
            if let Some(group) = c.parent.filter(|&parent| !is_lane[parent]) {
                let [l, t, r, b] = boxes[group];
                boxes[group] = [l.min(c.x - c.w / 2.0), t.min(c.y - c.h / 2.0), r.max(c.x + c.w / 2.0), b.max(c.y + c.h / 2.0)];
            }
        };
        for &i in &self.real {
            grow(&mut boxes, &self.nodes[i]);
        }
        for (_, g) in inner {
            let [l, t, r, b] = boxes[g];
            if l == f64::INFINITY {
                continue;
            }
            let c = &mut self.nodes[g];
            c.w = max(r - l + 2.0 * c.pad_x, c.min_w);
            c.x = (l + r) / 2.0;
            c.y = (t - c.pad_top + b + c.pad_bottom) / 2.0;
            c.h = b - t + c.pad_top + c.pad_bottom;
            grow(&mut boxes, c);
        }
    }

    // Lays the ranked items out and routes the relations. A plain relation is a handoff that takes
    // a simple route of its own, and so keeps no room through the ranks it passes.
    fn place(&mut self, plain: &[bool], margins: &[bool]) -> Placed {
        let pads: Vec<f64> = self.pads.iter().zip(margins).map(|(&room, &on)| if on { max(room, MARGIN) } else { room }).collect();
        let (mut items, bends, labels) = self.items(plain);
        let rows = order_rows(&items);

        // Lane breadth: enough for its fullest rank, and for its title.
        let mut breadth = vec![0.0; pads.len()];
        let mut head = if self.lanes.is_empty() { 0.0 } else { LANE_HEAD };
        for (k, &lane) in self.lanes.iter().enumerate() {
            breadth[k] = max(0.0, self.nodes[lane].min_w - 2.0 * pads[k]);
            head = max(head, self.nodes[lane].pad_top);
        }
        for run in rows.iter().flat_map(|row| row.chunk_by(|&a, &b| items[a].lane == items[b].lane)) {
            let lane = items[run[0]].lane;
            breadth[lane] = max(breadth[lane], self.run_size(&items, run));
        }
        let mut starts = vec![0.0];
        for (breadth, pad) in breadth.iter().zip(&pads) {
            starts.push(starts[starts.len() - 1] + breadth + 2.0 * pad);
        }
        self.place_across(&mut items, &rows, &starts, &pads);

        // Along the flow: one band per rank, after the lane titles.
        let sep = self.room_after(&items, &bends, plain, rows.len());
        let mut at = head + self.end_pad;
        let mut bands = Vec::with_capacity(rows.len());
        for (r, row) in rows.iter().enumerate() {
            let depth = row.iter().map(|&i| items[i].depth).fold(0.0, f64::max);
            bands.push((at, at + depth));
            at += depth + if r + 1 == rows.len() { 0.0 } else { sep[r] };
        }
        let length = at + self.end_pad;
        let total = starts[starts.len() - 1];
        let axes = Axes { span: head + length, ..self.axes };

        for (item, &i) in items.iter().zip(&self.real) {
            let (start, end) = bands[item.rank];
            [self.nodes[i].x, self.nodes[i].y] = axes.point([item.at, (start + end) / 2.0]);
        }
        for (k, &lane) in self.lanes.iter().enumerate() {
            let lane = &mut self.nodes[lane];
            let across = (starts[k] + starts[k + 1]) / 2.0;
            // The bands are flipped around the titles, which stay at the start.
            (lane.x, lane.y) = if axes.sideways { (length / 2.0, across) } else { (across, length / 2.0) };
            let size = starts[k + 1] - starts[k];
            (lane.w, lane.h) = if axes.sideways { (length, size) } else { (size, length) };
            lane.pad_top = head;
        }
        self.wrap_groups();
        self.route_ranked(&items, &bends, &labels, &bands, axes);

        let mut placed = Placed {
            size: if axes.sideways { Size { width: length, height: total } } else { Size { width: total, height: length } },
            routed: vec![false; plain.len()],
            margins: vec![false; pads.len()],
            work: 0,
        };
        let points: usize = self.edges.iter().map(|e| e.route.len()).sum();
        placed.work = plain.len() * (self.real.len() + self.edges.len() + points);
        if placed.work <= ROUTE_BUDGET {
            let real = &items[..self.real.len()];
            let along: Vec<f64> = real.iter().map(|item| (bands[item.rank].0 + bands[item.rank].1) / 2.0).collect();
            let label_at = |e: &CEdge| {
                let (across, along) = axes.turn(e.label_x, e.label_y);
                [across, axes.flip(along)]
            };
            let labels = self.edges.iter().map(label_at).collect();
            let mut handoffs = Handoffs { edges: self.edges, items: real, along: &along, labels, axes, size: [total, length] };
            for (k, e) in self.relations.iter().enumerate() {
                let around = (placed.work <= ROUTE_BUDGET / RELAY).then_some((&starts[..], &pads[..]));
                let (routed, lane) = handoffs.route(e, self.edge_of[k], around);
                placed.routed[k] = routed;
                if let Some(lane) = lane {
                    placed.margins[lane] = true;
                }
            }
        }
        placed
    }

    // Routes every relation through its ranks.
    fn route_ranked(&mut self, items: &[Item], bends: &[Range<usize>], labels: &[Option<usize>], bands: &[(f64, f64)], axes: Axes) {
        for e in self.edges.iter_mut() {
            e.route.clear();
        }
        for (k, bends) in bends.iter().enumerate() {
            let (a, b) = self.ends(k);
            let (a, b) = (&items[a], &items[b]);
            let band = |item: &Item| bands[item.rank];
            let mut points = vec![[a.at, band(a).1 - (band(a).1 - band(a).0 - a.depth) / 2.0]];
            for d in &items[bends.clone()] {
                let (start, end) = band(d);
                points.push([d.at, start]);
                if end > start {
                    points.push([d.at, end]);
                }
            }
            points.push([b.at, band(b).0 + (band(b).1 - band(b).0 - b.depth) / 2.0]);
            let mut route: Vec<[f64; 3]> = points.into_iter().map(|p| axes.point(p)).map(|[x, y]| [x, y, axes.axis()]).collect();
            if self.relations[k].reversed {
                route.reverse();
            }
            let out = &mut self.edges[self.edge_of[k]];
            [out.label_x, out.label_y] = if let Some(label) = labels[k] {
                let (start, end) = band(&items[label]);
                axes.point([items[label].at, (start + end) / 2.0])
            } else {
                let (first, last) = (route[0], route[route.len() - 1]);
                [(first[0] + last[0]) / 2.0, (first[1] + last[1]) / 2.0]
            };
            out.route = route;
        }
        // An edge that starts or ends at a lane or a group runs straight to its border.
        for e in self.edges.iter_mut().filter(|e| e.route.is_empty() && e.src != e.dst) {
            let (a, b) = (&self.nodes[e.src], &self.nodes[e.dst]);
            let ([ax, ay], [bx, by]) = (border(a, b), border(b, a));
            let flat = if (bx - ax).abs() > (by - ay).abs() { 1.0 } else { 0.0 };
            e.route = vec![[ax, ay, flat], [bx, by, flat]];
            e.label_x = (ax + bx) / 2.0;
            e.label_y = (ay + by) / 2.0;
        }
    }
}

// Order within each rank: by lane first, then by where the item's neighbours sit.
fn order_rows(items: &[Item]) -> Vec<Vec<usize>> {
    let ranks = items.iter().map(|item| item.rank + 1).max().unwrap_or(1);
    let mut rows = vec![Vec::new(); ranks];
    for (i, item) in items.iter().enumerate() {
        rows[item.rank].push(i);
    }
    let mut pos = vec![0.0; items.len()];
    let mut key = vec![0.0; items.len()];
    let settle = |row: &mut Vec<usize>, key: &[f64], pos: &mut [f64]| {
        row.sort_by(|&a, &b| items[a].lane.cmp(&items[b].lane).then(key[a].total_cmp(&key[b])).then(a.cmp(&b)));
        for (k, &i) in row.iter().enumerate() {
            pos[i] = k as f64;
        }
    };
    for row in &mut rows {
        for (k, &i) in row.iter().enumerate() {
            key[i] = k as f64;
        }
        settle(row, &key, &mut pos);
    }
    for sweep in 0..SWEEPS {
        let downward = sweep % 2 == 0;
        for s in 1..ranks {
            let row = &mut rows[if downward { s } else { ranks - 1 - s }];
            for &i in row.iter() {
                let near = if downward { &items[i].up } else { &items[i].down };
                let sum: f64 = near.iter().map(|&j| pos[j]).sum();
                key[i] = if near.is_empty() { pos[i] } else { sum / near.len() as f64 };
            }
            settle(row, &key, &mut pos);
        }
    }
    rows
}

/// Finds simple routes for the relations between lanes. A handoff can leave towards the other
/// lane, then arrive along the flow (or vice versa). In particular, a decision's return branch
/// must not leave through its incoming side and retrace the path past the preceding step.
struct Handoffs<'a> {
    edges: &'a mut [CEdge],
    items: &'a [Item],
    /// The middle of each item along the flow.
    along: &'a [f64],
    /// The middle of each edge's label, across the flow and along it.
    labels: Vec<[f64; 2]>,
    axes: Axes,
    /// The size of the diagram across the flow and along it.
    size: [f64; 2],
}

type Area = [f64; 4];

// The area that a stretch covers.
fn stretch([a, b]: [[f64; 2]; 2]) -> Area {
    [min(a[0], b[0]), min(a[1], b[1]), max(a[0], b[0]), max(a[1], b[1])]
}

fn around([x, y]: [f64; 2], w: f64, h: f64) -> Area {
    [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0]
}

fn overlaps(a: Area, b: Area) -> bool {
    a[2] > b[0] && a[0] < b[2] && a[3] > b[1] && a[1] < b[3]
}

fn stretches<T: Copy>(points: &[T]) -> impl DoubleEndedIterator<Item = [T; 2]> + '_ {
    points.windows(2).map(|pair| [pair[0], pair[1]])
}

impl Handoffs<'_> {
    // Whether an area is clear of the items, but for the two it may touch, and of the labels of other edges.
    fn clear(&self, area: Area, ends: Option<(usize, usize)>, ei: usize) -> bool {
        let blocks = |(i, item): (usize, &Item)| {
            ends.is_none_or(|(a, b)| i != a && i != b)
                && overlaps(area, around([item.at, self.along[i]], item.size + 8.0, item.depth + 8.0))
        };
        // A step's own loop keeps its label inside the step's box, and has no place here.
        let covers = |(i, e): (usize, &CEdge)| {
            let (w, h) = self.axes.turn(e.label_w, e.label_h);
            i != ei && e.label_w > 0.0 && e.src != e.dst && overlaps(area, around(self.labels[i], w, h))
        };
        !self.items.iter().enumerate().any(blocks) && !self.edges.iter().enumerate().any(covers)
    }

    fn others(&self, ei: usize) -> impl Iterator<Item = &CEdge> {
        self.edges.iter().enumerate().filter(move |&(i, _)| i != ei).map(|(_, e)| e)
    }

    // How many other relations have a stretch inside an area. A stretch's whole box counts,
    // including its curve.
    fn crossings(&self, area: Area, ei: usize) -> usize {
        let inside = |[a, b]: [[f64; 3]; 2]| overlaps(stretch([[a[0], a[1]], [b[0], b[1]]]), area);
        self.others(ei).filter(|e| stretches(&e.route).any(inside)).count()
    }

    fn meets(&self, [x, y]: [f64; 2], ei: usize) -> usize {
        let here = |point: Option<&[f64; 3]>| point.is_some_and(|p| (p[0] - x).abs() < 1.0 && (p[1] - y).abs() < 1.0);
        self.others(ei).filter(|e| here(e.route.first()) || here(e.route.last())).count()
    }

    // Two relations drawn along one line read as a single path. Those that leave the same step
    // or arrive at the same step may share a trunk; any other pair must not.
    fn retraces(&self, [a, b]: [[f64; 2]; 2], ei: usize) -> bool {
        let (line, run) = if (b[0] - a[0]).abs() < 0.5 { (0, 1) } else { (1, 0) };
        let (lo, hi) = (min(a[run], b[run]), max(a[run], b[run]));
        let e = &self.edges[ei];
        self.others(ei).filter(|other| other.src != e.src && other.dst != e.dst).any(|other| {
            stretches(&other.route).any(|[p, q]| {
                (p[line] - a[line]).abs() < NEAR
                    && (q[line] - a[line]).abs() < NEAR
                    && min(hi, max(p[run], q[run])) - max(lo, min(p[run], q[run])) > 1.0
            })
        })
    }

    // The longest stretch that the label fits on, as the place of the label.
    fn label_place(&self, points: &[[f64; 2]], e: &LEdge, ei: usize) -> Option<[f64; 2]> {
        let (w, h) = (self.edges[ei].label_w, self.edges[ei].label_h);
        let mut found = None;
        let mut longest = -1.0;
        for [a, b] in stretches(points) {
            let at = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let (across, along) = ((b[0] - a[0]).abs(), (b[1] - a[1]).abs());
            let run = across + along;
            let short = if across > 0.0 { across < e.label_w + 8.0 } else { along < e.label_h + 8.0 };
            if run <= longest || short {
                continue;
            }
            let area = around(at, e.label_w, e.label_h);
            let outside = area[0] < 0.0 || area[2] > self.size[0] || area[1] < 0.0 || area[3] > self.size[1];
            // Include the ends here: the label must clear both shapes it connects.
            // A label moved onto a handoff must not cover a return path that keeps its
            // ranked route. A segment's whole box is kept clear, including its curve.
            if outside || !self.clear(area, None, ei) || self.crossings(around(self.axes.point(at), w, h), ei) > 0 {
                continue;
            }
            found = Some(at);
            longest = run;
        }
        found
    }

    // Takes the route through `points`, across the flow and along it, if nothing blocks it.
    fn attempt(&mut self, points: &[[f64; 2]], margin: f64, e: &LEdge, ei: usize) -> bool {
        for [a, b] in stretches(points) {
            let [x0, y0, x1, y1] = stretch([a, b]);
            let area = [x0 - margin, y0 - margin, x1 + margin, y1 + margin];
            if !self.clear(area, Some((e.tail, e.head)), ei) || self.retraces([self.axes.point(a), self.axes.point(b)], ei) {
                return false;
            }
        }
        if self.edges[ei].label_w > 0.0 {
            let Some(at) = self.label_place(points, e, ei) else { return false };
            self.labels[ei] = at;
            [self.edges[ei].label_x, self.edges[ei].label_y] = self.axes.point(at);
        }
        // A point short of each corner and one past it keep the turn close to the corner, so
        // that the line stays under its label and the handoff takes little room.
        let mut way = vec![points[0]];
        for (p, [a, b]) in stretches(points).enumerate() {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let run = dx.abs() + dy.abs();
            let first = if p > 0 { TURN } else { 0.0 };
            let last = if p + 2 < points.len() { TURN } else { 0.0 };
            if run > first + last + 1.0 {
                if first > 0.0 {
                    way.push([a[0] + (dx / run) * first, a[1] + (dy / run) * first]);
                }
                if last > 0.0 {
                    way.push([b[0] - (dx / run) * last, b[1] - (dy / run) * last]);
                }
            }
            way.push(b);
        }
        let axis = self.axes.axis();
        let points = way.iter().enumerate().map(|(p, &at)| {
            let crosswise = if p == 0 { way[0][0] != way[1][0] } else { at[0] != way[p - 1][0] };
            let [x, y] = self.axes.point(at);
            [x, y, if crosswise { 1.0 - axis } else { axis }]
        });
        self.edges[ei].route = points.collect();
        true
    }

    // Gives a relation between two lanes a simple route, if there is one. Returns whether it did,
    // and the lane whose margin the route takes. `lanes` gives where the lanes start and their
    // room, to look for routes around the steps between.
    fn route(&mut self, e: &LEdge, ei: usize, lanes: Option<(&[f64], &[f64])>) -> (bool, Option<usize>) {
        let (a, b) = (&self.items[e.tail], &self.items[e.head]);
        if a.lane == b.lane || (b.at - a.at).abs() < 1.0 {
            return (false, None);
        }
        let (ac, bc, aa, ba) = (a.at, b.at, self.along[e.tail], self.along[e.head]);
        let (dc, da) = (sign(bc - ac), sign(ba - aa));
        // Try the two single-corner routes, keeping the ranked route when a node or another label blocks them.
        let across_first = [[ac + dc * a.size / 2.0, aa], [bc, aa], [bc, ba - da * b.depth / 2.0]];
        let along_first = [[ac, aa + da * a.depth / 2.0], [ac, ba], [bc - dc * b.size / 2.0, ba]];
        if self.attempt(&across_first, 2.0, e, ei) || self.attempt(&along_first, 2.0, e, ei) {
            return (true, None);
        }
        // With both corners blocked, as for a return past the steps between, the handoff goes
        // around: out to the margin of a lane, along it, and back in level with its end. It
        // takes the margin that crosses the fewest other relations and shares the fewest ends
        // with them, then the shortest way.
        let Some((starts, pads)) = lanes else { return (false, None) };
        let mut ways = Vec::new();
        for lane in [a.lane.max(b.lane), a.lane.min(b.lane)] {
            // A lane that keeps no margin yet has less room there, and the handoff stays inside it.
            let inset = max(pads[lane] - LEG, min(pads[lane] / 2.0, MARGIN - LEG));
            for ch in [starts[lane] + inset, starts[lane + 1] - inset] {
                if (ch - ac).abs() < a.size / 2.0 + 4.0 || (ch - bc).abs() < b.size / 2.0 + 4.0 {
                    continue;
                }
                let points = [
                    [ac + sign(ch - ac) * a.size / 2.0, aa],
                    [ch, aa],
                    [ch, ba],
                    [bc + sign(ch - bc) * b.size / 2.0, ba],
                ];
                let drawn = points.map(|p| self.axes.point(p));
                let mut cost = (self.meets(drawn[0], ei) + self.meets(drawn[3], ei)) as f64 * 1e6;
                for [p, q] in stretches(&drawn) {
                    cost += self.crossings(stretch([p, q]), ei) as f64 * 1e6 + (q[0] - p[0]).abs() + (q[1] - p[1]).abs();
                }
                ways.push((cost, points, lane));
            }
        }
        ways.sort_by(|p, q| p.0.total_cmp(&q.0));
        for (_, points, lane) in ways {
            if self.attempt(&points, 1.0, e, ei) {
                return (true, Some(lane));
            }
        }
        (false, None)
    }
}

// The point where the line from one box's center to another's leaves the first box. When the
// other center is inside the box, the point is on the nearest side instead.
fn border(from: &CNode, to: &CNode) -> [f64; 2] {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let (hw, hh) = (max(from.w / 2.0, 0.5), max(from.h / 2.0, 0.5));
    if dx.abs() < hw && dy.abs() < hh {
        let to_side = hw - dx.abs();
        let to_end = hh - dy.abs();
        return if to_side < to_end {
            [from.x + if dx < 0.0 { -hw } else { hw }, to.y]
        } else {
            [to.x, from.y + if dy < 0.0 { -hh } else { hh }]
        };
    }
    let scale = |half: f64, d: f64| if d == 0.0 { f64::INFINITY } else { half / d.abs() };
    let scale = min(scale(hw, dx), scale(hh, dy));
    [from.x + dx * scale, from.y + dy * scale]
}
