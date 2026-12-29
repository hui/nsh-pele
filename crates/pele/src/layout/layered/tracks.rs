use super::{IN_LINE, compare, ease};
use crate::js::{hypot, max, min};
use crate::util::hash::HashSet;
use std::collections::BTreeMap;

/// Two plain curves that would pass too near each other turn at levels of their own: nearer than
/// `LEVEL_CLEAR` where one of them runs far across, since it stays near the other for a long way,
/// and otherwise nearer than `LEVEL_TOUCH`. `LEVEL_LEAD` is the room a plain curve is taken to keep
/// straight at each end of its gap.
const LEVEL_LEAD: f64 = 12.0;
const LEVEL_CLEAR: f64 = 8.0;
const LEVEL_TOUCH: f64 = 4.0;
/// Levels tell apart curves that run alongside each other. Where the curves of a gap cross each
/// other more often than that, runs along levels only make the crossings long and shallow, so
/// each curve is one plain S instead, and the gap is made this many times as tall as its widest
/// curve runs across (and no taller than `MAX_GAP` allows), for them to cross at a clear angle.
const CROSSED_SLOPE: f64 = 0.5;
/// Past this many edges across one gap, tracks are given out in a plain order: weighing every
/// pair of edges against each other would take too long.
const MAX_WEIGHED: usize = 400;
/// How many straight parts a curve is measured in.
const SAMPLES: usize = 16;

type Curve = [[f64; 2]; SAMPLES + 1];

/// The parts of edges that each cross one gap between ranks.
#[derive(Default)]
pub struct Pieces {
    pub from: Vec<f64>,
    pub to: Vec<f64>,
    /// The rank above the gap.
    pub rank: Vec<usize>,
    /// The bend or label that the piece ends at, if it does not end at a node.
    pub lower: Vec<Option<usize>>,
    /// Whether the piece runs far across for the height of its gap.
    pub wide: Vec<bool>,
    pub track: Vec<Option<usize>>,
    /// How many tracks there are in the piece's group.
    pub levels: Vec<usize>,
}

impl Pieces {
    pub fn push(&mut self, from: f64, to: f64, rank: usize, lower: Option<usize>) {
        self.from.push(from);
        self.to.push(to);
        self.rank.push(rank);
        self.lower.push(lower);
        self.wide.push(false);
        self.track.push(None);
        self.levels.push(0);
    }

    pub fn len(&self) -> usize {
        self.from.len()
    }

    // Where a piece begins and ends across the flow.
    fn lo(&self, k: usize) -> f64 {
        min(self.from[k], self.to[k])
    }

    fn hi(&self, k: usize) -> f64 {
        max(self.from[k], self.to[k])
    }

    fn within(&self, x: f64, k: usize) -> usize {
        usize::from(x >= self.lo(k) - IN_LINE && x <= self.hi(k) + IN_LINE)
    }

    fn mates(&self, a: usize, b: usize) -> bool {
        (self.from[a] - self.from[b]).abs() < IN_LINE || (self.to[a] - self.to[b]).abs() < IN_LINE
    }

    fn overlap(&self, a: usize, b: usize) -> bool {
        self.lo(a) < self.hi(b) - IN_LINE && self.lo(b) < self.hi(a) - IN_LINE
    }

    // Whether a and b need tracks of their own.
    fn clash(&self, a: usize, b: usize) -> bool {
        self.overlap(a, b) && !self.mates(a, b)
    }

    // How often a and b cross with a on the higher track: a's way down through b, and b's way down to itself through a.
    fn crossings(&self, a: usize, b: usize) -> usize {
        self.within(self.to[a], b) + self.within(self.from[b], a)
    }

    // Whether one of a and b could cross the other, depending on which is above.
    fn meet(&self, a: usize, b: usize) -> bool {
        self.overlap(a, b) || self.crossings(a, b) + self.crossings(b, a) > 0
    }

    fn heads_right(&self, k: usize) -> bool {
        self.from[k] < self.to[k]
    }

    // Returns pairs of list indices, smaller first. Omitted pairs cannot meet or clash.
    fn near_pairs(&self, list: &[usize]) -> Vec<(usize, usize)> {
        let mut by_lo: Vec<usize> = (0..list.len()).collect();
        by_lo.sort_by(|&a, &b| compare(self.lo(list[a]), self.lo(list[b])));
        let mut pairs = Vec::new();
        for (x, &i) in by_lo.iter().enumerate() {
            let reach = self.hi(list[i]) + 4.0 * IN_LINE;
            let near = by_lo[x + 1..].iter().take_while(|&&j| self.lo(list[j]) <= reach);
            pairs.extend(near.map(|&j| (i.min(j), i.max(j))));
        }
        pairs
    }

    // Gives the pieces of one gap in `list` their tracks, and each the number of tracks that the
    // pieces it has to do with take between them, counting its own from the first of those.
    // Returns the number of tracks. The pieces come without tracks.
    fn lay(&mut self, list: &mut [usize], curved: bool) -> usize {
        // A plain order to start from, and to keep where nothing says otherwise: the pieces that
        // reach furthest go first, so that those of one fan nest.
        list.sort_by(|&a, &b| {
            let (wide_a, wide_b) = (self.hi(a) - self.lo(a), self.hi(b) - self.lo(b));
            compare(wide_b, wide_a).then(compare(self.lo(a), self.lo(b))).then(a.cmp(&b))
        });
        let count = list.len();
        let mut group: Vec<usize> = (0..count).collect();
        let weighed = count <= MAX_WEIGHED;
        // above[j] lists the pieces that should be above list[j].
        let mut above = vec![Vec::new(); count];
        let mut clashes = vec![Vec::new(); count];
        let mut sequence: Vec<usize> = (0..count).collect();
        // Avoid storing quadratically many pairs in dense gaps.
        if weighed {
            // The order follows as many of the wishes as it can: a piece is placed once all that
            // should be above it are, and when none is free, the one with the fewest still waiting.
            let mut waiting = vec![0i32; count];
            let mut after = vec![Vec::new(); count];
            for (i, j) in self.near_pairs(list) {
                let (a, b) = (list[i], list[j]);
                if self.clash(a, b) {
                    clashes[i].push(j);
                    clashes[j].push(i);
                }
                if !self.meet(a, b) {
                    continue;
                }
                let (x, y) = (find(&mut group, i), find(&mut group, j));
                group[x] = y;
                let (ab, ba) = (self.crossings(a, b), self.crossings(b, a));
                if ab == ba {
                    continue;
                }
                let (first, second) = if ab < ba { (i, j) } else { (j, i) };
                above[second].push(first);
                after[first].push(second);
                waiting[second] += 1;
            }
            let mut left = std::mem::take(&mut sequence);
            while !left.is_empty() {
                // The first of the fewest.
                let mut pick = 0;
                for (at, &i) in left.iter().enumerate() {
                    if waiting[i] < waiting[left[pick]] {
                        pick = at;
                    }
                    if waiting[i] == 0 {
                        break;
                    }
                }
                let pick = left.remove(pick);
                sequence.push(pick);
                for &j in &after[pick] {
                    waiting[j] -= 1;
                }
            }
        }
        let mut on_track: Vec<Vec<usize>> = Vec::new();
        let mut rows = 0;
        for at in sequence {
            let k = list[at];
            let mut t = above[at].iter().filter_map(|&i| self.track[list[i]]).map(|t| t + 1).max().unwrap_or(0);
            if weighed {
                let taken: HashSet<usize> = clashes[at].iter().filter_map(|&i| self.track[list[i]]).collect();
                while taken.contains(&t) {
                    t += 1;
                }
            } else {
                while on_track.get(t).is_some_and(|row| row.iter().any(|&other| self.clash(k, other))) {
                    t += 1;
                }
                if t == on_track.len() {
                    on_track.push(Vec::new());
                }
                on_track[t].push(k);
            }
            self.track[k] = Some(t);
            rows = rows.max(t + 1);
        }
        let mut first = vec![rows; count];
        let mut last = vec![0; count];
        for (i, &k) in list.iter().enumerate() {
            let root = find(&mut group, i);
            let track = self.track[k].unwrap_or(0);
            first[root] = first[root].min(track);
            last[root] = last[root].max(track);
        }
        for (i, &k) in list.iter().enumerate() {
            let root = find(&mut group, i);
            self.levels[k] = last[root] - first[root] + 1;
            if curved {
                self.track[k] = self.track[k].map(|t| t - first[root]);
            }
        }
        rows
    }

    fn sample(&self, k: usize, h: f64) -> Curve {
        let (from, to) = (self.from[k], self.to[k]);
        let c = ease(to - from, h);
        std::array::from_fn(|i| {
            let t = i as f64 / SAMPLES as f64;
            let u = 1.0 - t;
            [
                from + (to - from) * t * t * (3.0 - 2.0 * t),
                h * (3.0 * c * t * u * u + 3.0 * (1.0 - c) * t * t * u + t * t * t),
            ]
        })
    }

    fn near(&self, a: usize, b: usize, height: f64, limit: f64) -> bool {
        let h = max(height / 2.0, height - 2.0 * LEVEL_LEAD);
        let (a, b) = (self.sample(a, h), self.sample(b, h));
        reaches(&a, &b, limit) || reaches(&b, &a, limit)
    }

    /// Gives every piece that does not run straight down a track across its gap, and counts the
    /// tracks of each gap. Two pieces in one gap share a track only where they cannot be mistaken
    /// for each other: where they do not overlap, or where they leave from or arrive at the same
    /// point, as the branches of a tree do. Which of two goes above the other is whichever makes
    /// them cross less. With `curved`, the tracks are levels for curves to turn onto, and only the
    /// pieces that would run along or too near another get one: each group of those counts its
    /// tracks from its own first. `room` is the height of the gap under each rank.
    pub fn assign_tracks(&mut self, curved: bool, room: &[f64]) -> Tracks {
        let mut tracks = Tracks { count: vec![0; room.len()], tall: vec![0.0; room.len()] };
        let mut by_rank: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for k in 0..self.len() {
            if (self.from[k] - self.to[k]).abs() >= IN_LINE {
                by_rank.entry(self.rank[k]).or_default().push(k);
            }
        }
        for (r, mut all) in by_rank {
            if !curved {
                tracks.count[r] = self.lay(&mut all, curved);
                continue;
            }
            if all.len() > MAX_WEIGHED {
                continue;
            }
            // The pieces that turn onto levels: first those that run far across and have another such
            // piece to be told apart from, then any two that would pass too near each other as plain
            // curves.
            let mut far: Vec<usize> = all.iter().copied().filter(|&k| self.wide[k]).collect();
            self.lay(&mut far, curved);
            let mut level: HashSet<usize> = far.iter().copied().filter(|&k| self.levels[k] > 1).collect();
            let pairs: Vec<(usize, usize)> = self.near_pairs(&all).into_iter().map(|(i, j)| (all[i], all[j])).collect();
            for &(a, b) in &pairs {
                let told_apart = level.contains(&a) && level.contains(&b);
                if told_apart || !self.clash(a, b) || self.heads_right(a) != self.heads_right(b) {
                    continue;
                }
                let limit = if self.wide[a] || self.wide[b] { LEVEL_CLEAR } else { LEVEL_TOUCH };
                if self.near(a, b, room[r], limit) {
                    level.extend([a, b]);
                }
            }
            for k in far {
                self.track[k] = None;
                self.levels[k] = 0;
            }
            if level.is_empty() {
                continue;
            }
            let mut crossing = 0;
            let mut alongside = 0;
            let mut beside = HashSet::default();
            for &(a, b) in &pairs {
                match (level.contains(&a), level.contains(&b)) {
                    (true, true) if self.overlap(a, b) => {
                        if self.heads_right(a) != self.heads_right(b) {
                            crossing += 1;
                        } else if !self.mates(a, b) {
                            alongside += 1;
                        }
                    }
                    (true, false) | (false, true) if self.meet(a, b) => beside.extend([a, b]),
                    _ => {}
                }
            }
            if crossing > alongside {
                let widest = all.iter().map(|&k| self.hi(k) - self.lo(k)).fold(0.0, f64::max);
                tracks.tall[r] = widest * CROSSED_SLOPE;
                continue;
            }
            // With them go the short pieces that could cross one of them, so that each has its place
            // among the levels and crosses none.
            all.retain(|k| level.contains(k) || (!self.wide[*k] && beside.contains(k)));
            self.lay(&mut all, curved);
            tracks.count[r] = all.iter().map(|&k| self.levels[k]).max().unwrap_or(0);
        }
        tracks
    }
}

/// What the gap under each rank has to hold.
pub struct Tracks {
    pub count: Vec<usize>,
    /// The height that a gap whose curves mostly cross each other should have instead of levels.
    pub tall: Vec<f64>,
}

fn find(group: &mut [usize], mut i: usize) -> usize {
    while group[i] != i {
        group[i] = group[group[i]];
        i = group[i];
    }
    i
}

fn reaches(points: &Curve, line: &Curve, limit: f64) -> bool {
    points.iter().any(|&[px, py]| {
        line.windows(2).any(|part| {
            let ([x0, y0], [x1, y1]) = (part[0], part[1]);
            let (dx, dy) = (x1 - x0, y1 - y0);
            let length = dx * dx + dy * dy;
            let along = ((px - x0) * dx + (py - y0) * dy) / if length == 0.0 { 1.0 } else { length };
            let t = max(0.0, min(1.0, along));
            hypot(px - x0 - t * dx, py - y0 - t * dy) < limit
        })
    })
}
