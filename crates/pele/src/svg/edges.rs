use super::builder::{esc_text, label_svg, num};
use super::ink::ink;
use crate::js;
use crate::layout::layered::ease;
use crate::regex;
use crate::text::label::Label;
use crate::types::IconResolver;
use crate::util::hash::HashMap;
use std::f64::consts::PI;

pub const ARROW: f64 = 8.0;

/// A path, where it starts and ends, and the directions it points out of at each end.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EdgePath {
    pub d: String,
    pub sx: f64,
    pub sy: f64,
    pub sdx: f64,
    pub sdy: f64,
    pub ex: f64,
    pub ey: f64,
    pub edx: f64,
    pub edy: f64,
}

// Marker types are Mermaid's: arrow_point, arrow_circle, arrow_cross; anything else draws nothing.

// The most a corner is rounded by in a stepped route.
const CORNER: f64 = 12.0;
// How far the handles of a wide turn reach along its two legs. A little more than a circle's,
// which makes the turn fuller.
const HANDLE: f64 = 0.62;
/// How far an edge runs straight before a marker at its end, where it has the room.
pub const LEAD: f64 = 6.0;

/// How far from each side of each node the edges that meet it start to turn: as far as the
/// largest marker there needs, for every edge on the side, so that none turns sooner than its
/// neighbour and crosses it.
#[derive(Default)]
pub struct SideReach(HashMap<(usize, usize), f64>);

impl SideReach {
    /// Adds an end with a marker to a side of a node.
    pub fn add(&mut self, node: usize, side: Option<usize>, kind: &str) {
        let trim = marker_trim(kind);
        if let Some(side) = side.filter(|_| trim > 0.0) {
            let reach = self.0.entry((node, side)).or_insert(0.0);
            *reach = reach.max(trim + LEAD);
        }
    }

    pub fn of(&self, node: usize, side: Option<usize>) -> f64 {
        side.and_then(|side| self.0.get(&(node, side))).copied().unwrap_or(0.0)
    }
}

/// Far enough for an edge to clear its own marker before it turns.
pub fn own_reach(trim: f64) -> f64 {
    if trim > 0.0 { trim + LEAD } else { 0.0 }
}

fn near(ax: f64, ay: f64, bx: f64, by: f64) -> bool {
    (ax - bx).abs() < 0.01 && (ay - by).abs() < 0.01
}

fn sign(n: f64) -> f64 {
    if n < 0.0 { -1.0 } else { 1.0 }
}

struct Points {
    // x, y, axis; a point that is not there is NaN.
    p: Vec<[f64; 3]>,
    linear: bool,
}

impl Points {
    fn at(&self, i: usize) -> [f64; 3] {
        self.p.get(i).copied().unwrap_or([f64::NAN; 3])
    }

    fn delta(&self, i: usize) -> (f64, f64) {
        let (a, b) = (self.at(i.wrapping_sub(1)), self.at(i));
        (b[0] - a[0], b[1] - a[1])
    }

    fn aligned(&self, i: usize) -> bool {
        let (dx, dy) = self.delta(i);
        dx.abs() < 0.01 || dy.abs() < 0.01
    }

    fn straight(&self, i: usize) -> bool {
        self.linear || self.aligned(i)
    }

    // The way the route heads to point i from the one before: along the flow where an S joins them.
    fn heading(&self, i: usize) -> (f64, f64) {
        let (dx, dy) = self.delta(i);
        if !self.straight(i) {
            return if self.at(i)[2] == 0.0 { (0.0, sign(dy)) } else { (sign(dx), 0.0) };
        }
        let len = js::hypot(dx, dy);
        let len = if len == 0.0 || len.is_nan() { 1.0 } else { len };
        (dx / len, dy / len)
    }

    fn length(&self, i: usize) -> f64 {
        let (dx, dy) = self.delta(i);
        dx.abs() + dy.abs()
    }

    // Whether the route turns a corner at point i, from running one way to running the other.
    fn turns(&self, i: usize) -> bool {
        !self.linear
            && i > 0
            && i + 1 < self.p.len()
            && self.aligned(i)
            && self.aligned(i + 1)
            && self.length(i) >= 0.01
            && self.length(i + 1) >= 0.01
            && (self.delta(i).0.abs() < 0.01) != (self.delta(i + 1).0.abs() < 0.01)
    }
}

/// Builds the path for a route of x, y, axis points, trimming both ends to leave room for markers.
/// Between two points that are not in line, a route is one S that leaves and arrives along the
/// flow, or a step in a stepped route. Where the route itself turns a corner, a stepped route
/// rounds it a little, and any other but a linear one turns as widely as it can: the turn takes
/// the whole of a leg that ends at a node and half of a leg it shares with the next turn.
/// `reach` says how far from its nodes the edge starts and ends to turn, where the other edges on
/// the same side of a node need it to; it is otherwise `own_reach` of each trim.
pub fn route_path(route: &[[f64; 3]], curve: Option<&str>, trim: (f64, f64), reach: (f64, f64)) -> EdgePath {
    let stepped = matches!(curve, Some("step" | "stepBefore" | "stepAfter"));
    let mut points = Points { p: Vec::with_capacity(route.len() + 2), linear: curve == Some("linear") };
    for &[x, y, axis] in route {
        // A stepped route turns at right angles where a smooth one would curve.
        if let Some(&[px, py, _]) = points.p.last().filter(|p| stepped && (x - p[0]).abs() >= 0.01 && (y - p[1]).abs() >= 0.01) {
            let between = |from: f64, to: f64| match curve {
                Some("stepBefore") => from,
                Some("stepAfter") => to,
                _ => (from + to) / 2.0,
            };
            let turns = if axis == 0.0 {
                let my = between(py, y);
                [(px, my), (x, my)]
            } else {
                let mx = between(px, x);
                [(mx, py), (mx, y)]
            };
            for (tx, ty) in turns {
                if !near(tx, ty, px, py) && !near(tx, ty, x, y) {
                    points.p.push([tx, ty, axis]);
                }
            }
        }
        points.p.push([x, y, axis]);
    }
    if points.p.is_empty() {
        points.p.push([f64::NAN; 3]);
    }
    let mut last = points.p.len() - 1;
    let (sdx, sdy) = points.heading(1);
    let (edx, edy) = points.heading(last);
    let [sx, sy, _] = points.p[0];
    let [ex, ey, _] = points.p[last];
    points.p[0][0] += sdx * trim.0;
    points.p[0][1] += sdy * trim.0;
    points.p[last][0] -= edx * trim.1;
    points.p[last][1] -= edy * trim.1;
    // An edge that curves into a marker runs straight for a little way first, where it has the
    // room, so that the marker does not sit on the bend.
    let along = |points: &Points, i: usize, (ux, uy): (f64, f64)| {
        let (dx, dy) = points.delta(i);
        dx.abs() * ux.abs() + dy.abs() * uy.abs()
    };
    // Of the way from the end of a run to where it turns, the part that makes up for a larger
    // marker beside this one is kept where it can be, and the rest is at most a quarter of what
    // is left, so that ends on one side of a node turn equally far from it.
    let lead = |reach: f64, trim: f64, run: f64| {
        let room = js::min(js::max(0.0, reach - LEAD - trim), run / 4.0);
        room + js::min(reach - trim - room, (run - room) / 4.0)
    };
    let arrives = if reach.1 > trim.1 && (!points.straight(last) || points.turns(last.wrapping_sub(1))) {
        lead(reach.1, trim.1, along(&points, last, (edx, edy)))
    } else {
        0.0
    };
    let leaves = if reach.0 > trim.0 && (!points.straight(1) || points.turns(1)) {
        lead(reach.0, trim.0, along(&points, 1, (sdx, sdy)))
    } else {
        0.0
    };
    if arrives >= 1.0 {
        let [x, y, axis] = points.p[last];
        points.p.insert(last, [x - edx * arrives, y - edy * arrives, axis]);
        last += 1;
    }
    if leaves >= 1.0 {
        let [x, y, _] = points.p[0];
        let axis = points.at(1)[2];
        points.p.insert(1, [x + sdx * leaves, y + sdy * leaves, axis]);
        last += 1;
    }

    let [mut at_x, mut at_y, _] = points.p[0];
    let mut d = text!("M{},{}", num(at_x), num(at_y));
    let line_to = |d: &mut String, at_x: &mut f64, at_y: &mut f64, x: f64, y: f64| {
        if !near(x, y, *at_x, *at_y) {
            put!(d, "L{},{}", num(x), num(y));
            (*at_x, *at_y) = (x, y);
        }
    };
    for i in 1..=last {
        let [x, y, axis] = points.p[i];
        if !points.straight(i) {
            let down = axis == 0.0;
            let along = if down { y - at_y } else { x - at_x };
            let k = along.abs() * ease(if down { x - at_x } else { y - at_y }, along);
            let toward = if along == 0.0 { 0.0 } else { sign(along) * k };
            let (ux, uy) = if down { (0.0, toward) } else { (toward, 0.0) };
            let (x1, y1, x2, y2) = (num(at_x + ux), num(at_y + uy), num(x - ux), num(y - uy));
            put!(d, "C{x1},{y1} {x2},{y2} {},{}", num(x), num(y));
            (at_x, at_y) = (x, y);
            continue;
        }
        if !points.turns(i) {
            // A point part of the way along one straight run adds nothing to the path.
            let ((ax, ay), (bx, by)) = (points.delta(i), points.delta(i + 1));
            if i < last && points.aligned(i) && points.aligned(i + 1) && ax * bx + ay * by > 0.0 {
                continue;
            }
            line_to(&mut d, &mut at_x, &mut at_y, x, y);
            continue;
        }
        // How much of the leg before the turn and of the leg after it the turn takes: all of one
        // that ends at a node, short of the straight run into a marker, and half of one it shares.
        let mut before = if points.turns(i - 1) { points.length(i) / 2.0 } else { points.length(i) };
        let mut after = if points.turns(i + 1) { points.length(i + 1) / 2.0 } else { points.length(i + 1) };
        if stepped {
            before = CORNER.min(before).min(after);
            after = before;
        }
        let (ux, uy) = points.heading(i);
        let (vx, vy) = points.heading(i + 1);
        line_to(&mut d, &mut at_x, &mut at_y, x - ux * before, y - uy * before);
        (at_x, at_y) = (x + vx * after, y + vy * after);
        let (tx, ty) = (num(at_x), num(at_y));
        if stepped {
            put!(d, "Q{},{} {tx},{ty}", num(x), num(y));
        } else {
            let (x1, y1) = (num(x - ux * before * (1.0 - HANDLE)), num(y - uy * before * (1.0 - HANDLE)));
            let (x2, y2) = (num(x + vx * after * (1.0 - HANDLE)), num(y + vy * after * (1.0 - HANDLE)));
            put!(d, "C{x1},{y1} {x2},{y2} {tx},{ty}");
        }
    }
    EdgePath { d, sx, sy, sdx: -sdx, sdy: -sdy, ex, ey, edx, edy }
}

pub fn marker_trim(kind: &str) -> f64 {
    match kind {
        "arrow_point" => ARROW - 1.0,
        "arrow_circle" => ARROW,
        "arrow_cross" => 4.0,
        _ => 0.0,
    }
}

/// Draws a marker whose tip is at (x, y), pointing along (dx, dy). Its stroke is usually `none`.
pub fn marker(kind: &str, (x, y): (f64, f64), (dx, dy): (f64, f64), color: &str, stroke: &str) -> String {
    let (nx, ny) = (-dy, dx);
    match kind {
        "arrow_point" => {
            let bx = x - dx * ARROW;
            let by = y - dy * ARROW;
            let half = ARROW * 0.42;
            text!(
                r#"<path class="pele-marker" d="M{},{}L{},{}L{},{}Z" fill="{color}" stroke="{stroke}"/>"#,
                num(x),
                num(y),
                num(bx + nx * half),
                num(by + ny * half),
                num(bx - nx * half),
                num(by - ny * half)
            )
        }
        "arrow_circle" => text!(
            r#"<circle class="pele-marker" cx="{}" cy="{}" r="3.5" fill="{color}" stroke="{stroke}"/>"#,
            num(x - dx * 4.0),
            num(y - dy * 4.0)
        ),
        "arrow_cross" => {
            let cx = x - dx * 4.0;
            let cy = y - dy * 4.0;
            let a = 3.5;
            let (ux, uy) = ((dx + nx) * a, (dy + ny) * a);
            let (vx, vy) = ((dx - nx) * a, (dy - ny) * a);
            text!(
                r#"<path class="pele-marker" d="M{},{}L{},{}M{},{}L{},{}"/>"#,
                num(cx - ux),
                num(cy - uy),
                num(cx + ux),
                num(cy + uy),
                num(cx - vx),
                num(cy - vy),
                num(cx + vx),
                num(cy + vy)
            )
        }
        _ => String::new(),
    }
}

/// Samples the curves and arcs of a path in absolute commands; NaN separates subpaths.
fn path_points(d: &str) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    let mut at = [0.0, 0.0];
    let mut rest = d;
    while let Some(start) = rest.find(|c: char| c.is_ascii_uppercase() && c != 'E') {
        let command = rest.as_bytes()[start];
        rest = &rest[start + 1..];
        let mut args = Vec::new();
        while let Some(c) = rest.chars().next().filter(|c| !c.is_ascii_uppercase() || *c == 'E') {
            let length = if matches!(c, '-' | '.' | '0'..='9') { js::decimal_prefix(rest) } else { 0 };
            if length > 0 {
                args.push(rest[..length].parse().unwrap_or(f64::NAN));
            }
            rest = &rest[length.max(c.len_utf8())..];
        }
        sample(command, &args, &mut at, &mut out);
    }
    out
}

fn sample(command: u8, args: &[f64], at: &mut [f64; 2], out: &mut Vec<[f64; 2]>) {
    match command {
        b'H' | b'V' => {
            for &value in args {
                at[usize::from(command == b'V')] = value;
                out.push(*at);
            }
        }
        b'C' | b'Q' => {
            let cubic = command == b'C';
            for a in args.chunks_exact(if cubic { 6 } else { 4 }) {
                let [x, y] = *at;
                let (x1, y1, x2, y2) = (a[0], a[1], a[2], a[3]);
                let (x3, y3) = if cubic { (a[4], a[5]) } else { (x2, y2) };
                for step in 1..=8 {
                    let t = f64::from(step) * 0.125;
                    // Preserve the original De Casteljau operation order to keep rounding unchanged.
                    let mut ax = x + (x1 - x) * t;
                    let mut ay = y + (y1 - y) * t;
                    let mut bx = x1 + (x2 - x1) * t;
                    let mut by = y1 + (y2 - y1) * t;
                    if cubic {
                        let cx = x2 + (x3 - x2) * t;
                        let cy = y2 + (y3 - y2) * t;
                        ax += (bx - ax) * t;
                        ay += (by - ay) * t;
                        bx += (cx - bx) * t;
                        by += (cy - by) * t;
                    }
                    out.push([ax + (bx - ax) * t, ay + (by - ay) * t]);
                }
                *at = [x3, y3];
            }
        }
        b'A' => {
            for a in args.as_chunks::<7>().0 {
                let to = [a[5], a[6]];
                arc(out, *at, (a[0], a[1]), a[3], a[4], to);
                *at = to;
            }
        }
        _ => {
            for (k, a) in args.as_chunks::<2>().0.iter().enumerate() {
                if command == b'M' && k == 0 && !out.is_empty() {
                    out.push([f64::NAN; 2]);
                }
                *at = [a[0], a[1]];
                out.push(*at);
            }
        }
    }
}

// Samples an unrotated arc from (x1, y1), after SVG's conversion from end points to a center.
fn arc(out: &mut Vec<[f64; 2]>, [x1, y1]: [f64; 2], (mut rx, mut ry): (f64, f64), large: f64, sweep: f64, [x2, y2]: [f64; 2]) {
    let hx = (x1 - x2) / 2.0;
    let hy = (y1 - y2) / 2.0;
    if rx == 0.0 || ry == 0.0 || (hx == 0.0 && hy == 0.0) {
        out.push([x2, y2]);
        return;
    }
    let scale = js::max(1.0, ((hx * hx) / (rx * rx) + (hy * hy) / (ry * ry)).sqrt());
    rx *= scale;
    ry *= scale;
    let k = if large == sweep { -1.0 } else { 1.0 }
        * js::max(
            0.0,
            (rx * rx * ry * ry - rx * rx * hy * hy - ry * ry * hx * hx) / (rx * rx * hy * hy + ry * ry * hx * hx),
        )
        .sqrt();
    let cx = (k * rx * hy) / ry + (x1 + x2) / 2.0;
    let cy = (-k * ry * hx) / rx + (y1 + y2) / 2.0;
    let from = ((y1 - cy) / ry).atan2((x1 - cx) / rx);
    let mut turn = ((y2 - cy) / ry).atan2((x2 - cx) / rx) - from;
    if sweep != 0.0 && turn < 0.0 {
        turn += 2.0 * PI;
    } else if sweep == 0.0 && turn > 0.0 {
        turn -= 2.0 * PI;
    }
    for i in 1..=8 {
        let angle = from + turn * f64::from(i) / 8.0;
        out.push([cx + rx * angle.cos(), cy + ry * angle.sin()]);
    }
}

// Test segment overlap with the box using Liang-Barsky clipping.
fn clips([x, y]: [f64; 2], dx: f64, dy: f64, [l, t, r, b]: [f64; 4]) -> bool {
    let mut lo = 0.0;
    let mut hi = 1.0;
    for (p, q) in [(-dx, x - l), (dx, r - x), (-dy, y - t), (dy, b - y)] {
        if p == 0.0 {
            if q < 0.0 {
                hi = -1.0;
            }
        } else if p < 0.0 {
            lo = js::max(lo, q / p);
        } else {
            hi = js::min(hi, q / p);
        }
    }
    lo < hi
}

fn enters(points: &[[f64; 2]], area: [f64; 4]) -> bool {
    let [l, t, r, b] = area;
    points.windows(2).any(|pair| {
        let ([x, y], [x2, y2]) = (pair[0], pair[1]);
        let apart = (x < l && x2 < l) || (x > r && x2 > r) || (y < t && y2 < t) || (y > b && y2 > b);
        !apart && clips([x, y], x2 - x, y2 - y, area)
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct Fill {
    /// Left, top, right, bottom.
    pub area: [f64; 4],
    /// The style of the shape that is filled.
    pub shape: String,
}

/// What an edge is drawn over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Under<'a> {
    /// No fill.
    Page,
    /// The border of a fill.
    Border,
    /// The innermost fill that holds the whole edge and its marker tips.
    Fill(&'a Fill),
}

pub fn fill_under<'a>(d: &str, tips: &[[f64; 2]], fills: &'a [Fill]) -> Under<'a> {
    if fills.is_empty() {
        return Under::Page;
    }
    let points = path_points(d);
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    // `min` and `max` leave out the NaN between subpaths.
    for [x, y] in points.iter().chain(tips) {
        min_x = min_x.min(*x);
        min_y = min_y.min(*y);
        max_x = max_x.max(*x);
        max_y = max_y.max(*y);
    }
    let mut holder = Under::Page;
    let mut least = f64::INFINITY;
    for fill in fills {
        let [l, t, r, b] = fill.area;
        let inner = [l + 0.5, t + 0.5, r - 0.5, b - 0.5];
        if max_x < inner[0] || min_x > inner[2] || max_y < inner[1] || min_y > inner[3] {
            continue;
        }
        let inside = |&[x, y]: &[f64; 2]| x > inner[0] && x < inner[2] && y > inner[1] && y < inner[3];
        if !enters(&points, inner) && !tips.iter().any(inside) {
            continue;
        }
        if min_x < l || max_x > r || min_y < t || max_y > b {
            return Under::Border;
        }
        let area = (r - l) * (b - t);
        if area < least {
            least = area;
            holder = Under::Fill(fill);
        }
    }
    holder
}

/// The fill's ink for an edge on it, or `None` for a casing when unknown or when the line style sets a stroke.
pub fn edge_ink(fill: &Fill, line: &str) -> Option<&'static str> {
    if line.contains("\"stroke:") || line.contains(";stroke:") { None } else { ink(&fill.shape, "") }
}

/// Markers with the page color inside them, with the fill's color there instead.
pub fn hollow_on(markers: &str, fill: &Fill) -> String {
    let color = declared(&fill.shape, "fill").unwrap_or_default().to_string();
    if color.is_empty() { markers.into() } else { markers.replace(r#" fill="var(--_bg)""#, &text!(r#" fill="{color}""#)) }
}

/// How an edge is told apart from what it is drawn over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    /// It needs nothing.
    Page,
    /// It is drawn in this color.
    Ink(&'static str),
    /// It gets a casing.
    Casing,
}

pub fn over_fills(d: &str, tips: &[[f64; 2]], fills: &[Fill], line: &str) -> Over {
    match fill_under(d, tips, fills) {
        Under::Page => Over::Page,
        Under::Border => Over::Casing,
        Under::Fill(fill) => edge_ink(fill, line).map_or(Over::Casing, Over::Ink),
    }
}

const CASE: f64 = 4.0;

// The value of a declaration in a style attribute that `resolve_style` wrote.
fn declared<'a>(line: &'a str, prop: &str) -> Option<&'a str> {
    line.match_indices(prop).find_map(|(at, _)| {
        let value = line[at + prop.len()..].strip_prefix(':').filter(|_| line[..at].ends_with(['"', ';']))?;
        let end = value.find([';', '"']).filter(|&end| end > 0 && value[end..].starts_with(';'))?;
        Some(js::trim(&value[..end]))
    })
}

/// A wider page-colored stroke under an edge, as faint as it; markers drop their class so marker styles skip it.
pub fn casing(d: &str, markers: &str, line: &str, thick: bool) -> String {
    if matches!(declared(line, "stroke"), Some("none" | "transparent")) {
        return String::new();
    }
    let mut attrs = String::new();
    let mut style = String::new();
    if let Some(width) = if thick { Some("2.5") } else { declared(line, "stroke-width") } {
        if regex!(r"^[0-9.]+(?:px)?$").is_match(width) {
            let width = js::parse_float(width);
            if width != 1.0 {
                attrs = text!(r#" stroke-width="{}""#, num(width + CASE));
            }
        } else {
            put!(style, "stroke-width:calc({width} + {CASE}px);");
        }
    }
    for prop in ["opacity", "stroke-opacity"] {
        if let Some(value) = declared(line, prop) {
            put!(style, "{prop}:{value};");
        }
    }
    let body = text!(r#"<path d="{d}"/>{}"#, markers.replace(r#" class="pele-marker""#, ""));
    if attrs.is_empty() && style.is_empty() {
        return body;
    }
    let style = if style.is_empty() { style } else { text!(r#" style="{style}""#) };
    text!("<g{attrs}{style}>{body}</g>")
}

/// The casing of an edge and its markers.
pub fn edge_casing(path: &EdgePath, start: &str, end: &str, line: &str, thick: bool) -> String {
    let bg = "var(--_bg)";
    let markers = marker(start, (path.sx, path.sy), (path.sdx, path.sdy), bg, bg)
        + &marker(end, (path.ex, path.ey), (path.edx, path.edy), bg, bg);
    casing(&path.d, &markers, line, thick)
}

pub fn casings_svg(casings: &str) -> String {
    if casings.is_empty() {
        return String::new();
    }
    let width = 1.0 + CASE;
    text!(
        r#"<g class="pele-casings" fill="none" stroke="var(--_bg)" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round" pointer-events="none">{casings}</g>"#
    )
}

/// An edge label on a patch of the background, so the line does not run through the text.
pub fn edge_label_svg(id: &str, label: &Label, x: f64, y: f64, attrs: &str, icons: Option<&IconResolver>) -> String {
    let w = label.width + 8.0;
    let h = label.height;
    text!(
        r#"<g class="pele-edge-label" data-id="{}"><rect x="{}" y="{}" width="{}" height="{}" rx="3" fill="var(--_bg)"/>{}</g>"#,
        esc_text(id),
        num(x - w / 2.0),
        num(y - h / 2.0),
        num(w),
        num(h),
        label_svg(label, x, y, attrs, icons)
    )
}

/// A self-loop beside a node of drawn size w by h: out of the side that lies across the flow and
/// back in.
pub struct Loop {
    /// The middle of the node.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// The loops already on the node, so that each one reaches a little further.
    pub k: usize,
    pub sideways: bool,
    pub base: f64,
    pub trim: f64,
}

impl Loop {
    /// The path, and the middle of a label of the given size beyond the loop.
    pub fn path(&self, label_w: f64, label_h: f64) -> (EdgePath, (f64, f64)) {
        let &Loop { x, y, w, h, sideways, base, trim, .. } = self;
        let k = self.k as f64;
        let half = if sideways { w } else { h } / 2.0;
        let spread = (half - 4.0).min(8.0 + k * 6.0);
        let reach = base + k * 8.0;
        let len = js::hypot(reach, spread);
        let len = if len == 0.0 { 1.0 } else { len };
        // Local frame: `out` points away from the node, `along` runs along its side.
        let at = |out: f64, along: f64| {
            let (px, py) = if sideways { (x + along, y + h / 2.0 + out) } else { (x + w / 2.0 + out, y + along) };
            text!("{},{}", num(px), num(py))
        };
        let tx = (reach / len) * trim;
        let ty = (spread / len) * trim;
        let d = text!(
            "M{}C{} {} {}",
            at(0.0, -spread),
            at(reach, -spread * 2.0),
            at(reach, spread * 2.0),
            at(tx, spread + ty)
        );
        if sideways {
            let side = y + h / 2.0;
            let path =
                EdgePath { d, sx: x - spread, sy: side, sdx: 0.0, sdy: -1.0, ex: x + spread, ey: side, edx: -spread / len, edy: -reach / len };
            (path, (x, side + reach + 4.0 + label_h / 2.0))
        } else {
            let side = x + w / 2.0;
            let path =
                EdgePath { d, sx: side, sy: y - spread, sdx: -1.0, sdy: 0.0, ex: side, ey: y + spread, edx: -reach / len, edy: -spread / len };
            (path, (side + reach + 4.0 + label_w / 2.0, y))
        }
    }
}
