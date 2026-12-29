use super::compound::{CEdge, CNode};
use super::layered::{LayeredOptions, ease};
use crate::js::{hypot, max, min};

/// Ignore crossings within this distance of a shared node.
const FAN: f64 = 24.0;
/// Tolerance for collinear points.
const IN_LINE: f64 = 0.5;
const CURVE_PIECES: usize = 3;
const CORNER_PIECES: usize = 2;
/// Match the renderer's corner handles.
const HANDLE: f64 = 0.62;

/// How the routes between points are drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Curved,
    Stepped,
    Linear,
}

impl Style {
    pub fn of(opt: &LayeredOptions) -> Self {
        if opt.tracks {
            Style::Stepped
        } else if opt.straight {
            Style::Linear
        } else {
            Style::Curved
        }
    }
}

type Point = [f64; 2];

struct Segment {
    owner: usize,
    /// Whether it belongs to the first and to the last part of its route.
    ends: (bool, bool),
    /// The end further left, then the one further right.
    a: Point,
    b: Point,
}

impl Segment {
    fn low(&self) -> f64 {
        min(self.a[1], self.b[1])
    }

    fn high(&self) -> f64 {
        max(self.a[1], self.b[1])
    }

    fn at_end(&self, last: bool) -> bool {
        if last { self.ends.1 } else { self.ends.0 }
    }
}

struct Segments {
    list: Vec<Segment>,
    // The last segment as it runs.
    from: Point,
    to: Point,
}

impl Segments {
    fn add(&mut self, owner: usize, ends: (bool, bool), mut p: Point, q: Point) {
        let (from, to) = (self.from, self.to);
        let on = p == to && ((q[1] == p[1] && from[1] == p[1]) || (q[0] == p[0] && from[0] == p[0]));
        let same_part = self.list.last().is_some_and(|last| last.owner == owner && last.ends == ends);
        if on && same_part && (p[0] - from[0]) * (q[0] - p[0]) + (p[1] - from[1]) * (q[1] - p[1]) > 0.0 {
            self.list.pop();
            p = from;
        }
        (self.from, self.to) = (p, q);
        let (a, b) = if p[0] <= q[0] { (p, q) } else { (q, p) };
        self.list.push(Segment { owner, ends, a, b });
    }
}

struct Route<'a> {
    points: &'a [[f64; 3]],
    style: Style,
}

impl Route<'_> {
    fn delta(&self, i: usize) -> Point {
        let (p, q) = (self.points[i - 1], self.points[i]);
        [q[0] - p[0], q[1] - p[1]]
    }

    fn aligned(&self, i: usize) -> bool {
        self.delta(i).iter().any(|d| d.abs() < 0.01)
    }

    fn length(&self, i: usize) -> f64 {
        let [dx, dy] = self.delta(i);
        dx.abs() + dy.abs()
    }

    fn turns(&self, i: usize) -> bool {
        self.style == Style::Curved
            && i > 0
            && i + 1 < self.points.len()
            && self.aligned(i)
            && self.aligned(i + 1)
            && self.length(i) >= 0.01
            && self.length(i + 1) >= 0.01
            && (self.delta(i)[0].abs() < 0.01) != (self.delta(i + 1)[0].abs() < 0.01)
    }

    // Approximates the route as it is drawn with straight segments.
    fn cut(&self, owner: usize, out: &mut Segments) {
        let last = self.points.len() - 1;
        let [x, y, _] = self.points[0];
        let mut at = [x, y];
        for i in 1..=last {
            let ends = (i == 1, i == last);
            let [x1, y1, axis] = self.points[i];
            let (p, q) = (at, [x1, y1]);
            let [x0, y0] = p;
            at = q;
            let down = axis == 0.0;
            if self.turns(i) {
                // Adjacent corners share a leg, so each gets half.
                let before = if self.turns(i - 1) { self.length(i) / 2.0 } else { self.length(i) };
                let after = if self.turns(i + 1) { self.length(i + 1) / 2.0 } else { self.length(i + 1) };
                let u = self.delta(i).map(|d| d / self.length(i));
                let v = self.delta(i + 1).map(|d| d / self.length(i + 1));
                let start = [x1 - u[0] * before, y1 - u[1] * before];
                out.add(owner, ends, p, start);
                let c1 = [x1 - u[0] * before * (1.0 - HANDLE), y1 - u[1] * before * (1.0 - HANDLE)];
                let c2 = [x1 + v[0] * after * (1.0 - HANDLE), y1 + v[1] * after * (1.0 - HANDLE)];
                at = [x1 + v[0] * after, y1 + v[1] * after];
                let turn = (ends.0, ends.1 || i + 1 == last);
                let mut from = start;
                for piece in 1..=CORNER_PIECES {
                    let t = piece as f64 / CORNER_PIECES as f64;
                    let u = 1.0 - t;
                    let on = |k: usize| {
                        u * u * u * start[k] + 3.0 * u * u * t * c1[k] + 3.0 * u * t * t * c2[k] + t * t * t * at[k]
                    };
                    let to = [on(0), on(1)];
                    out.add(owner, turn, from, to);
                    from = to;
                }
            } else if self.aligned(i) || self.style == Style::Linear {
                out.add(owner, ends, p, q);
            } else if self.style == Style::Stepped {
                let (m1, m2) = if down {
                    let my = (y0 + y1) / 2.0;
                    ([x0, my], [x1, my])
                } else {
                    let mx = (x0 + x1) / 2.0;
                    ([mx, y0], [mx, y1])
                };
                out.add(owner, ends, p, m1);
                out.add(owner, ends, m1, m2);
                out.add(owner, ends, m2, q);
            } else {
                let c = if down { ease(x1 - x0, y1 - y0) } else { ease(y1 - y0, x1 - x0) };
                let mut from = p;
                for piece in 1..=CURVE_PIECES {
                    let t = piece as f64 / CURVE_PIECES as f64;
                    let u = 1.0 - t;
                    let across = t * t * (3.0 - 2.0 * t);
                    let along = 3.0 * c * t * u * u + 3.0 * (1.0 - c) * t * t * u + t * t * t;
                    let (tx, ty) = if down { (across, along) } else { (along, across) };
                    let to = [x0 + (x1 - x0) * tx, y0 + (y1 - y0) * ty];
                    out.add(owner, ends, from, to);
                    from = to;
                }
            }
        }
    }

    // The straight run at the start of the route, or at its end.
    fn run(&self, last: bool) -> [Point; 2] {
        let points: Vec<Point> = self.points.iter().map(|p| [p[0], p[1]]).collect();
        let n = points.len();
        let at = |k: usize| if last { points[n - 1 - k] } else { points[k] };
        let same = |a: Point, b: Point, c: Point, k: usize| (a[k] - b[k]).abs() < IN_LINE && (a[k] - c[k]).abs() < IN_LINE;
        let mut k = 1;
        while k + 1 < n && (0..2).any(|axis| same(at(0), at(k), at(k + 1), axis)) {
            k += 1;
        }
        [at(0), at(k)]
    }
}

fn on_run([[x0, y0], [x1, y1]]: [Point; 2], [x, y]: Point) -> bool {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let length = dx * dx + dy * dy;
    let t = if length > 0.0 { max(0.0, min(1.0, ((x - x0) * dx + (y - y0) * dy) / length)) } else { 0.0 };
    hypot(x - x0 - t * dx, y - y0 - t * dy) < IN_LINE
}

/// How often the routes cross, other than where they fan out from or into a node they share.
pub fn route_crossings(nodes: &[CNode], edges: &[CEdge], style: Style) -> usize {
    let mut segments = Segments { list: Vec::new(), from: [f64::NAN; 2], to: [f64::NAN; 2] };
    // Edges merging into a shared endpoint run do not count as crossings.
    let mut runs = vec![[[[0.0; 2]; 2]; 2]; edges.len()];
    for (ei, e) in edges.iter().enumerate() {
        if e.route.len() < 2 {
            continue;
        }
        let route = Route { points: &e.route, style };
        runs[ei] = [route.run(false), route.run(true)];
        if e.src != e.dst {
            route.cut(ei, &mut segments);
        }
    }
    let list = segments.list;
    let top = list.iter().map(Segment::low).fold(f64::INFINITY, f64::min);
    let bottom = list.iter().map(Segment::high).fold(f64::NEG_INFINITY, f64::max);
    // Count each pair only in the first band shared by both segments.
    let (bands, scale) = if bottom > top {
        let bands = (list.len() as f64).sqrt().round();
        (bands as usize, bands / (bottom - top))
    } else {
        (1, 0.0)
    };
    let band_of = |y: f64| (((y - top) * scale) as usize).min(bands - 1);
    let first: Vec<usize> = list.iter().map(|s| band_of(s.low())).collect();
    let mut in_band = vec![Vec::new(); bands];
    for (p, s) in list.iter().enumerate() {
        for band in &mut in_band[first[p]..=band_of(s.high())] {
            band.push(p);
        }
    }
    let mut total = 0;
    for (band, mut members) in in_band.into_iter().enumerate() {
        members.sort_by(|&p, &q| list[p].a[0].total_cmp(&list[q].a[0]).then(p.cmp(&q)));
        for (i, &p) in members.iter().enumerate() {
            let sp = &list[p];
            for &q in &members[i + 1..] {
                let sq = &list[q];
                if sq.a[0] > sp.b[0] {
                    break;
                }
                let apart = sq.high() < sp.low() || sq.low() > sp.high();
                if apart || sp.owner == sq.owner || (first[p] != band && first[q] != band) {
                    continue;
                }
                let Some(at) = crossing(sp, sq) else { continue };
                // Exclude fan-in and fan-out at shared nodes.
                let (ep, eq) = (&edges[sp.owner], &edges[sq.owner]);
                let fan = |v: usize, p_last: bool, q_last: bool| {
                    let node = &nodes[v];
                    (sp.at_end(p_last) && sq.at_end(q_last))
                        || ((at[0] - node.x).abs() < node.w / 2.0 + FAN && (at[1] - node.y).abs() < node.h / 2.0 + FAN)
                        || (on_run(runs[sp.owner][usize::from(p_last)], at) && on_run(runs[sq.owner][usize::from(q_last)], at))
                };
                let shared = (ep.src == eq.src && fan(ep.src, false, false))
                    || (ep.src == eq.dst && fan(ep.src, false, true))
                    || (ep.dst == eq.src && fan(ep.dst, true, false))
                    || (ep.dst == eq.dst && fan(ep.dst, true, true));
                total += usize::from(!shared);
            }
        }
    }
    total
}

// Where two segments cross.
fn crossing(p: &Segment, q: &Segment) -> Option<Point> {
    // Treat points on the line as one side to count segment-boundary crossings once.
    let sides = |s: &Segment, t: &Segment| {
        let (dx, dy) = (s.b[0] - s.a[0], s.b[1] - s.a[1]);
        let side = |[x, y]: Point| dx * (y - s.a[1]) - dy * (x - s.a[0]);
        let (a, b) = (side(t.a), side(t.b));
        ((a > 0.0) != (b > 0.0)).then_some((a, b))
    };
    sides(p, q)?;
    let (a, b) = sides(q, p)?;
    let at = a / (a - b);
    Some([p.a[0] + at * (p.b[0] - p.a[0]), p.a[1] + at * (p.b[1] - p.a[1])])
}
