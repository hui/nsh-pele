use super::cut::Cut;
use super::tracks::{Pieces, Tracks};
use super::{Kind, LEdge, LNode, LayeredOptions, LayeredResult};
use crate::js::{max, min};
use std::ops::Range;

/// Where edges are not given levels, a gap between ranks grows to keep the edges that cross it at
/// least this steep, up to this many times its usual height. Shallower than that, the edges of a
/// wide rank are hard to tell apart.
const MIN_SLOPE: f64 = 0.125;
const MAX_GAP: f64 = 3.0;

/// A curve is one plain S unless it runs more than this many times as far across as the gap is
/// high, and so does another that it would run along. Then each turns onto a level of its own
/// to run across on.
const LEVEL_WIDE: f64 = 2.0;

/// The room that the tracks or levels of a gap keep.
struct Room {
    /// From the ranks on either side, to leave a curve room to turn in.
    margin: f64,
    /// From each other when the gap has to grow to hold them.
    least: f64,
    /// The most they spread to when the gap has room to spare.
    most: f64,
}

const TRACKS: Room = Room { margin: 18.0, least: 10.0, most: 14.0 };
const LEVELS: Room = Room { margin: 28.0, least: 12.0, most: 12.0 };

/// Sets the height of every rank and gap, and with that the places of the nodes and the points
/// of the edges. `on_line` marks the bends that are left out.
#[expect(clippy::too_many_arguments, reason = "each is a separate result of the steps before")]
pub fn route(
    cut: &Cut, nodes: &mut [LNode], edges: &mut [LEdge], xs: &[f64], empty: &[bool], on_line: &[bool], step: usize,
    opt: &LayeredOptions,
) -> LayeredResult {
    let g = &cut.graph;
    let max_rank = g.max_rank;
    let mut pieces = Pieces::default();
    let mut piece_runs = vec![0..0; edges.len()];
    let has_pieces = opt.tracks || (cut.ends.is_some() && !opt.straight);
    if has_pieces {
        for (ei, run) in piece_runs.iter_mut().enumerate() {
            *run = cut_pieces(cut, xs, empty, on_line, ei, opt, &mut pieces);
        }
    }

    // The room under each rank. Edges that are not cut into pieces need more where they run far across.
    let mut gap = gaps(cut, xs, has_pieces, step, opt);
    // A rank between two ranks of nodes, which holds labels and bends only.
    let mut between = vec![true; max_rank + 1];
    for node in nodes.iter() {
        between[node.rank] = false;
    }
    for r in 1..max_rank {
        let (down, up) = cut.heads[r];
        if opt.tracks || !between[r] || down == up {
            continue;
        }
        let shift = min(opt.head_room / 2.0, gap[if down { r - 1 } else { r }] / 2.0);
        gap[r - 1] += if down { -shift } else { shift };
        gap[r] += if down { shift } else { -shift };
    }

    // The rank that the pieces leaving each rank arrive at, past any that hold only bends, and
    // the room between the two, which grows to hold the gap's tracks or levels.
    let space = if opt.tracks { TRACKS } else { LEVELS };
    let mut below = vec![0; max_rank + 1];
    let mut tracks = Tracks { count: Vec::new(), tall: Vec::new() };
    if has_pieces {
        let mut room = vec![0.0; max_rank + 1];
        for r in (0..max_rank).filter(|&r| !empty[r]) {
            let next = (r + 1..max_rank).find(|&next| !empty[next]).unwrap_or(max_rank);
            room[r] = gap[r..next].iter().sum();
            below[r] = next;
        }
        for k in 0..pieces.len() {
            pieces.wide[k] = (pieces.from[k] - pieces.to[k]).abs() > LEVEL_WIDE * room[pieces.rank[k]];
        }
        tracks = pieces.assign_tracks(!opt.tracks, &room);
        for r in 0..max_rank {
            if tracks.count[r] > 0 {
                gap[r] += max(0.0, 2.0 * space.margin + (tracks.count[r] - 1) as f64 * space.least - room[r]);
            } else if tracks.tall[r] > 0.0 {
                gap[r] += max(0.0, min(MAX_GAP * opt.rank_sep, tracks.tall[r]) - room[r]);
            }
        }
    }

    // The top and bottom of each rank.
    let mut band = Vec::with_capacity(max_rank + 1);
    let mut y = 0.0;
    for (r, gap) in gap.iter().enumerate() {
        let h = g.order[g.layer(r)].iter().map(|&v| cut.h[v]).fold(0.0, f64::max);
        band.push((y, y + h));
        y += h + gap;
    }
    let (mut min_x, mut max_x) = (f64::INFINITY, f64::NEG_INFINITY);
    for (x, w) in xs.iter().zip(&g.w) {
        min_x = min_x.min(x - w / 2.0);
        max_x = max_x.max(x + w / 2.0);
    }
    place_nodes(cut, nodes, xs, min_x, &band);

    // Where a piece runs across its gap, or would on another track of its group: its tracks sit
    // in the middle of the gap, the first at the top.
    let track_y = |piece: usize, track: usize| {
        let r = pieces.rank[piece];
        let (top, bottom) = (band[r].1, band[below[r]].0);
        let count = if opt.tracks { tracks.count[r] } else { pieces.levels[piece] } as f64;
        let pitch = if count > 1.0 { min(space.most, (bottom - top - 2.0 * space.margin) / (count - 1.0)) } else { 0.0 };
        (top + bottom) / 2.0 + (track as f64 - (count - 1.0) / 2.0) * pitch
    };
    // An edge runs straight through its rank at a bend or label. A bare bend beside labels keeps
    // to the middle half, which leaves the curves either side of it more room and still keeps them
    // clear of the labels' corners.
    let pass = |points: &mut Vec<[f64; 2]>, d: usize| {
        let r = g.rank[d];
        let (top, bottom) = band[r];
        let inset = if g.kind[d] == Kind::Dummy && between[r] && !opt.tracks { (bottom - top) / 4.0 } else { 0.0 };
        points.push([xs[d] - min_x, top + inset]);
        if bottom > top {
            points.push([xs[d] - min_x, bottom - inset]);
        }
    };
    for (ei, e) in edges.iter_mut().enumerate() {
        let (first, last) = e.down();
        let (first, last) = (&nodes[first], &nodes[last]);
        let (first_dx, last_dx) = if e.reversed { (e.head_dx, e.tail_dx) } else { (e.tail_dx, e.head_dx) };
        let mut points = vec![[first.x + first_dx, first.y + first.h / 2.0]];
        for k in piece_runs[ei].clone() {
            let (from, to) = (pieces.from[k] - min_x, pieces.to[k] - min_x);
            match pieces.track[k] {
                Some(track) if opt.tracks || pieces.wide[k] => {
                    let across = track_y(k, track);
                    points.extend([[from, across], [to, across]]);
                }
                // A short piece among levels runs straight until it is past the level before its
                // own, and turns in one S from there, so that it crosses none of them.
                Some(track) if track > 0 => points.push([from, track_y(k, track - 1)]),
                _ => {}
            }
            if let Some(d) = pieces.lower[k] {
                pass(&mut points, d);
            }
        }
        if piece_runs[ei].is_empty() {
            for d in cut.bends[ei].clone().filter(|&d| !on_line[d]) {
                pass(&mut points, d);
            }
        }
        points.push([last.x + last_dx, last.y - last.h / 2.0]);
        if e.reversed {
            points.reverse();
        }
        if let Some(label) = cut.label[ei] {
            let (top, bottom) = band[g.rank[label]];
            e.label_x = xs[label] - min_x;
            e.label_y = (top + bottom) / 2.0;
        } else if e.label_w > 0.0 {
            let (a, b) = (points[0], points[points.len() - 1]);
            e.label_x = (a[0] + b[0]) / 2.0;
            e.label_y = (a[1] + b[1]) / 2.0;
        }
        e.points = points;
    }
    LayeredResult { width: max_x - min_x, height: y, ..LayeredResult::default() }
}

// An edge is cut where it passes a rank that holds something, and each piece crosses one gap.
// With `tracks`, every piece that does not run straight gets a track to run across on at
// right angles. Otherwise, where edges spread along their nodes, a piece gets one only if it
// needs a level to turn onto. Returns the edge's run of pieces.
fn cut_pieces(
    cut: &Cut, xs: &[f64], empty: &[bool], on_line: &[bool], ei: usize, opt: &LayeredOptions, pieces: &mut Pieces,
) -> Range<usize> {
    let g = &cut.graph;
    let start = pieces.len();
    let (segments, bends) = (&cut.segments[ei], &cut.bends[ei]);
    // An edge that keeps a bend to stay clear of its twin is drawn through the bend, as it is.
    // So is one that has a bend left out in a rank of labels: its curve crosses that rank.
    let as_is = !opt.tracks && bends.clone().any(|d| empty[g.rank[d]] != on_line[d]);
    if segments.is_empty() || as_is {
        return start..start;
    }
    let (first, last) = (segments.start, segments.end - 1);
    let mut x = xs[g.from[first]] + g.from_dx[first];
    let mut rank = g.rank[g.from[first]];
    for d in bends.clone().filter(|&d| !empty[g.rank[d]]) {
        pieces.push(x, xs[d], rank, Some(d));
        x = xs[d];
        rank = g.rank[d];
    }
    pieces.push(x, xs[g.to[last]] + g.to_dx[last], rank, None);
    start..pieces.len()
}

fn gaps(cut: &Cut, xs: &[f64], has_pieces: bool, step: usize, opt: &LayeredOptions) -> Vec<f64> {
    let g = &cut.graph;
    // Ranks that hold only border ports or their pass-through dummies need little room of their own.
    let port_only = |r: usize, kind: Kind| {
        let layer = &g.order[g.layer(r)];
        layer.iter().any(|&v| g.kind[v] == kind) && layer.iter().all(|&v| g.kind[v] == kind || g.kind[v] == Kind::Dummy)
    };
    let start_ranks = if port_only(0, Kind::StartPort) { step } else { 0 };
    let end_ranks = if port_only(g.max_rank, Kind::EndPort) { step } else { 0 };
    // The longest way across that any edge travels in the gap below each rank.
    let mut run = vec![0.0; g.max_rank + 1];
    for e in 0..g.from.len() {
        let across = (xs[g.from[e]] + g.from_dx[e] - xs[g.to[e]] - g.to_dx[e]).abs();
        let run = &mut run[g.rank[g.from[e]]];
        *run = f64::max(*run, across);
    }
    let step = step as f64;
    let gap = |r: usize| {
        if r == g.max_rank {
            return 0.0;
        }
        let in_ports = r < start_ranks || r + end_ranks >= g.max_rank;
        let usual = if in_ports { opt.port_sep } else { opt.rank_sep } / step;
        if has_pieces { usual } else { max(usual, min((MAX_GAP * opt.rank_sep) / step, run[r] * MIN_SLOPE)) }
    };
    (0..=g.max_rank).map(gap).collect()
}

// Where edges spread along their nodes, a rank whose nodes only send edges on stands on one
// line, and a rank whose nodes only receive them hangs from one, so that the edges of nodes of
// different heights set out from, or arrive at, the same level. In any other rank the nodes
// are centered.
fn place_nodes(cut: &Cut, nodes: &mut [LNode], xs: &[f64], min_x: f64, band: &[(f64, f64)]) {
    let g = &cut.graph;
    let mut arrives = vec![false; g.max_rank + 1];
    let mut leaves = vec![false; g.max_rank + 1];
    if cut.ends.is_some() {
        for (v, node) in nodes.iter().enumerate().filter(|(_, node)| node.kind == Kind::Node) {
            arrives[node.rank] |= !g.pred.of(v).is_empty();
            leaves[node.rank] |= !g.succ.of(v).is_empty();
        }
    }
    for (node, x) in nodes.iter_mut().zip(xs) {
        let (top, bottom) = band[node.rank];
        node.x = x - min_x;
        node.y = match (node.kind, arrives[node.rank], leaves[node.rank]) {
            (Kind::Node, false, true) => bottom - node.h / 2.0,
            (Kind::Node, true, false) => top + node.h / 2.0,
            _ => (top + bottom) / 2.0,
        };
    }
}
