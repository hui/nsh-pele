use super::arrows::{Axis, OVERHANG, arrow_axis, arrow_mask, arrow_size, draw_arrow};
use super::layout::{Cell, layout};
use super::{BlockDiagram, Edge};
use crate::core::Model;
use crate::diagrams::common::fit_width::{tighten, title_room};
use crate::error::Result;
use crate::js;
use crate::svg::builder::{esc_text, label_svg, num};
use crate::svg::edges::{ARROW, EdgePath, Fill, Over, casings_svg, edge_casing, edge_label_svg, marker, marker_trim, over_fills};
use crate::svg::ink::{ink_fill, paints};
use crate::svg::root::{Accessible, svg_document};
use crate::svg::shapes::{draw_shape, shape_filled, shape_inset, shape_size};
use crate::svg::theme::{ResolvedStyle, class_names, resolve_style, rounded, sets_fill};
use crate::svg::title::{TITLE_ATTRS, title_label};
use crate::text::label::{Label, layout_label};
use crate::text::measurer::style;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;
use crate::util::hash::{HashMap, HashSet};
use std::f64::consts::{FRAC_1_SQRT_2, PI};

const GAP: f64 = 12.0;
const WRAP: f64 = 200.0;
const CORNER: f64 = 8.0;
const SHAPE_ATTRS: &str = r#" fill="var(--_s)" stroke="var(--_b)""#;
const LINE_ATTRS: &str = r#" stroke="var(--_b)""#;
// Checking every edge against every block is quadratic, so large diagrams route without it.
const OBSTACLE_BUDGET: usize = 2_000_000;
const LABEL_GAP: f64 = 4.0;

fn shape_of(kind: &str) -> &'static str {
    match kind {
        "square" => "rect",
        "round" => "rounded",
        "circle" => "circle",
        "doublecircle" => "dbl-circ",
        "diamond" => "diam",
        "hexagon" => "hex",
        "stadium" => "stadium",
        "subroutine" => "fr-rect",
        "cylinder" => "cyl",
        "rect_left_inv_arrow" => "odd",
        "lean_right" => "lean-r",
        "lean_left" => "lean-l",
        "trapezoid" => "trap-b",
        "inv_trapezoid" => "trap-t",
        _ => "rect",
    }
}

// Shapes that keep their own size in a larger cell, where the others stretch to fill it.
fn fixed(shape: &str) -> bool {
    matches!(shape, "circle" | "dbl-circ" | "diam")
}

// Shapes that only widen, because their slants and curves are set by their height.
fn wide(shape: &str) -> bool {
    matches!(shape, "stadium" | "hex" | "odd" | "lean-r" | "lean-l" | "trap-b" | "trap-t")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Leaf,
    Arrow,
    Composite,
    Space,
}

struct View {
    block: usize,
    kind: Kind,
    shape: &'static str,
    label: Label,
    style: ResolvedStyle,
    mask: u8,
    dx: f64,
    dy: f64,
    // Size as drawn, which for a fixed shape is smaller than its cell.
    bw: f64,
    bh: f64,
}

/// A view's outline where it is placed.
#[derive(Clone, Copy)]
struct Outline {
    index: usize,
    x: f64,
    y: f64,
    bw: f64,
    bh: f64,
    kind: Kind,
    shape: &'static str,
    mask: u8,
}

impl Outline {
    fn is_round(&self) -> bool {
        self.kind == Kind::Leaf && (self.shape == "circle" || self.shape == "dbl-circ")
    }

    fn is_diamond(&self) -> bool {
        self.kind == Kind::Leaf && self.shape == "diam"
    }
}

/// Something a label should not cover: a block, or a container's title.
#[derive(Clone, Copy)]
struct Obstacle {
    view: Option<usize>,
    x: f64,
    y: f64,
    bw: f64,
    bh: f64,
}

struct Route {
    // Two points for a straight line, three for a bend, none for a self-loop.
    points: Vec<f64>,
    loop_k: usize,
    lx: f64,
    ly: f64,
}

// Where a vertical line at x meets the outline, below the center (sign 1) or above it (sign -1).
fn edge_y(v: &Outline, x: f64, sign: f64) -> f64 {
    let hw = v.bw / 2.0;
    let hh = v.bh / 2.0;
    let dx = (x - v.x).abs();
    let reach = if v.is_round() {
        js::max(hw * hw - dx * dx, 0.0).sqrt()
    } else if v.is_diamond() {
        hh * js::max(1.0 - dx / hw, 0.0)
    } else if v.kind == Kind::Leaf {
        hh - shape_inset(v.shape, v.bw, v.bh, if sign > 0.0 { 2 } else { 0 }, 0.0)
    } else if v.kind == Kind::Arrow && arrow_axis(v.mask) == Axis::X {
        hh - OVERHANG
    } else {
        hh
    };
    v.y + sign * reach
}

// Where a horizontal line at y meets the outline, right of the center (sign 1) or left of it (sign -1).
fn edge_x(v: &Outline, y: f64, sign: f64) -> f64 {
    let hw = v.bw / 2.0;
    let hh = v.bh / 2.0;
    let dy = (y - v.y).abs();
    let reach = if v.is_round() {
        js::max(hh * hh - dy * dy, 0.0).sqrt()
    } else if v.is_diamond() {
        hw * js::max(1.0 - dy / hh, 0.0)
    } else if v.kind == Kind::Leaf {
        hw - shape_inset(v.shape, v.bw, v.bh, if sign > 0.0 { 1 } else { 3 }, 0.0)
    } else if v.kind == Kind::Arrow && arrow_axis(v.mask) == Axis::Y {
        hw - OVERHANG
    } else {
        hw
    };
    v.x + sign * reach
}

fn or_one(n: f64) -> f64 {
    if n == 0.0 || n.is_nan() { 1.0 } else { n }
}

// Where the line from the center toward (tx, ty) leaves the outline.
fn border(v: &Outline, tx: f64, ty: f64, out: &mut Vec<f64>) {
    let dx = tx - v.x;
    let dy = ty - v.y;
    let hw = v.bw / 2.0;
    let hh = v.bh / 2.0;
    let mut k = if v.is_round() {
        hw / or_one(js::hypot(dx, dy))
    } else if v.is_diamond() {
        1.0 / or_one(dx.abs() / hw + dy.abs() / hh)
    } else {
        js::min(if dx == 0.0 { f64::INFINITY } else { hw / dx.abs() }, if dy == 0.0 { f64::INFINITY } else { hh / dy.abs() })
    };
    if k == f64::INFINITY {
        k = 0.0;
    }
    out.extend([v.x + dx * k, v.y + dy * k]);
}

fn sign(n: f64) -> f64 {
    if n > 0.0 {
        1.0
    } else if n < 0.0 {
        -1.0
    } else {
        n
    }
}

fn crosses_box(x1: f64, y1: f64, x2: f64, y2: f64, v: &Outline) -> bool {
    let l = v.x - v.bw / 2.0 + 1.0;
    let r = v.x + v.bw / 2.0 - 1.0;
    let t = v.y - v.bh / 2.0 + 1.0;
    let b = v.y + v.bh / 2.0 - 1.0;
    if (x1 < l && x2 < l) || (x1 > r && x2 > r) || (y1 < t && y2 < t) || (y1 > b && y2 > b) {
        return false;
    }
    if x1 == x2 || y1 == y2 {
        return true;
    }
    // The segment is diagonal and its bounding box overlaps: the box is hit unless all four corners are on one side.
    let dx = x2 - x1;
    let dy = y2 - y1;
    let side = |x: f64, y: f64| sign(dx * (y - y1) - dy * (x - x1));
    let first = side(l, t);
    first == 0.0 || side(r, t) != first || side(r, b) != first || side(l, b) != first
}

fn hits(points: &[f64], s: &Outline, t: &Outline, obstacles: &[Outline]) -> usize {
    let mut count = 0;
    for v in obstacles {
        if v.index == s.index || v.index == t.index {
            continue;
        }
        let mut i = 0;
        while i + 3 < points.len() {
            if crosses_box(points[i], points[i + 1], points[i + 2], points[i + 3], v) {
                count += 1;
                break;
            }
            i += 2;
        }
    }
    count
}

// A straight line where the two blocks share a row or a column, otherwise one bend between facing sides.
fn route_edge(s: &Outline, t: &Outline, shift: f64, obstacles: Option<&[Outline]>) -> Vec<f64> {
    let (sl, sr, st, sb) = (s.x - s.bw / 2.0, s.x + s.bw / 2.0, s.y - s.bh / 2.0, s.y + s.bh / 2.0);
    let (tl, tr, tt, tb) = (t.x - t.bw / 2.0, t.x + t.bw / 2.0, t.y - t.bh / 2.0, t.y + t.bh / 2.0);
    let x1 = js::max(sl, tl);
    let x2 = js::min(sr, tr);
    let y1 = js::max(st, tt);
    let y2 = js::min(sb, tb);
    let over_x = x2 - x1 > 6.0;
    let over_y = y2 - y1 > 6.0;

    if over_x && over_y {
        // One block is inside the other: join the inner one to the nearest side of the outer one.
        let inner_is_s = s.bw * s.bh <= t.bw * t.bh;
        let (inner, outer) = if inner_is_s { (s, t) } else { (t, s) };
        let up = inner.y - inner.bh / 2.0 - (outer.y - outer.bh / 2.0);
        let down = outer.y + outer.bh / 2.0 - (inner.y + inner.bh / 2.0);
        let left = inner.x - inner.bw / 2.0 - (outer.x - outer.bw / 2.0);
        let right = outer.x + outer.bw / 2.0 - (inner.x + inner.bw / 2.0);
        let least = js::min(js::min(up, down), js::min(left, right));
        let points = if least == down {
            [inner.x, edge_y(inner, inner.x, 1.0), inner.x, outer.y + outer.bh / 2.0]
        } else if least == up {
            [inner.x, edge_y(inner, inner.x, -1.0), inner.x, outer.y - outer.bh / 2.0]
        } else if least == right {
            [edge_x(inner, inner.y, 1.0), inner.y, outer.x + outer.bw / 2.0, inner.y]
        } else {
            [edge_x(inner, inner.y, -1.0), inner.y, outer.x - outer.bw / 2.0, inner.y]
        };
        return if inner_is_s { points.to_vec() } else { vec![points[2], points[3], points[0], points[1]] };
    }
    if over_x {
        let margin = js::min(6.0, (x2 - x1) / 2.0);
        let x = js::min(js::max((x1 + x2) / 2.0 + shift, x1 + margin), x2 - margin);
        let down = if t.y > s.y { 1.0 } else { -1.0 };
        return vec![x, edge_y(s, x, down), x, edge_y(t, x, -down)];
    }
    if over_y {
        let margin = js::min(6.0, (y2 - y1) / 2.0);
        let y = js::min(js::max((y1 + y2) / 2.0 + shift, y1 + margin), y2 - margin);
        let right = if t.x > s.x { 1.0 } else { -1.0 };
        return vec![edge_x(s, y, right), y, edge_x(t, y, -right), y];
    }

    let right = if t.x > s.x { 1.0 } else { -1.0 };
    let down = if t.y > s.y { 1.0 } else { -1.0 };
    let across = vec![edge_x(s, s.y, right), s.y, t.x, s.y, t.x, edge_y(t, t.x, -down)];
    let along = vec![s.x, edge_y(s, s.x, down), s.x, t.y, edge_x(t, t.y, -right), t.y];
    let is_wide = (t.x - s.x).abs() >= (t.y - s.y).abs();
    let (mut best, other) = if is_wide { (across, along) } else { (along, across) };
    let Some(obstacles) = obstacles else { return best };
    let mut least = hits(&best, s, t, obstacles);
    if least == 0 {
        return best;
    }
    let count = hits(&other, s, t, obstacles);
    if count < least {
        best = other;
        least = count;
    }
    if least == 0 {
        return best;
    }
    let mut direct = Vec::new();
    border(s, t.x, t.y, &mut direct);
    border(t, s.x, s.y, &mut direct);
    if hits(&direct, s, t, obstacles) < least { direct } else { best }
}

// Builds the path through two or three points, rounding the bend and leaving room for markers.
fn trace(p: &[f64], mut start_trim: f64, mut end_trim: f64) -> EdgePath {
    let n = p.len();
    let (sx, sy, ex, ey) = (p[0], p[1], p[n - 2], p[n - 1]);
    let mut ax = p[2] - sx;
    let mut ay = p[3] - sy;
    let first = js::hypot(ax, ay);
    ax /= or_one(first);
    ay /= or_one(first);
    let mut bx = ex - p[n - 4];
    let mut by = ey - p[n - 3];
    let last = js::hypot(bx, by);
    bx /= or_one(last);
    by /= or_one(last);
    if n == 4 && start_trim + end_trim > first {
        let scale = first / (start_trim + end_trim);
        start_trim *= scale;
        end_trim *= scale;
    }
    start_trim = js::min(start_trim, first);
    end_trim = js::min(end_trim, last);
    let mut d = text!("M{},{}", num(sx + ax * start_trim), num(sy + ay * start_trim));
    if n == 6 {
        let r = js::max(0.0, js::min(CORNER, js::min(first - start_trim, last - end_trim)));
        put!(
            d,
            "L{},{}Q{},{} {},{}",
            num(p[2] - ax * r),
            num(p[3] - ay * r),
            num(p[2]),
            num(p[3]),
            num(p[2] + bx * r),
            num(p[3] + by * r)
        );
    }
    put!(d, "L{},{}", num(ex - bx * end_trim), num(ey - by * end_trim));
    EdgePath { d, sx, sy, sdx: -ax, sdy: -ay, ex, ey, edx: bx, edy: by }
}

// A self-loop is an arc around the top right corner of the block, or around the matching point on a
// round or diamond outline. Gives the arc's center and radius and the angles where it leaves and returns.
fn loop_arc(v: &Outline, k: usize) -> [f64; 5] {
    let hw = v.bw / 2.0;
    let hh = v.bh / 2.0;
    let r = js::max(1.0, js::min(js::min(10.0 + 5.0 * (k as f64 - 1.0), hw), hh));
    if v.is_round() {
        let px = v.x + hw * FRAC_1_SQRT_2;
        let py = v.y - hw * FRAC_1_SQRT_2;
        let half = 2.0 * js::min(1.0, r / (2.0 * hw)).asin();
        let angle = |at: f64| (v.y - hw * at.sin() - py).atan2(v.x + hw * at.cos() - px);
        return [px, py, r, angle(PI / 4.0 + half), angle(PI / 4.0 - half)];
    }
    if v.is_diamond() {
        let slope = hh.atan2(hw);
        return [v.x + hw / 2.0, v.y - hh / 2.0, r, slope + PI, slope];
    }
    [v.x + hw, v.y - hh, r, PI, PI / 2.0]
}

fn loop_path(v: &Outline, k: usize, start_trim: f64, end_trim: f64) -> EdgePath {
    let [px, py, r, a1, a2] = loop_arc(v, k);
    let from = a1 + start_trim / r;
    let to = a2 - end_trim / r;
    let mut sweep = (to - from) % (2.0 * PI);
    if sweep <= 0.0 {
        sweep += 2.0 * PI;
    }
    let x1 = px + r * from.cos();
    let y1 = py + r * from.sin();
    let x2 = px + r * to.cos();
    let y2 = py + r * to.sin();
    let sx = px + r * a1.cos();
    let sy = py + r * a1.sin();
    let ex = px + r * a2.cos();
    let ey = py + r * a2.sin();
    // Each marker lies along the chord it covers, so it follows the curve instead of the tangent at its tip.
    let sl = js::hypot(sx - x1, sy - y1);
    let el = js::hypot(ex - x2, ey - y2);
    EdgePath {
        d: text!("M{},{}A{},{} 0 {} 1 {},{}", num(x1), num(y1), num(r), num(r), u8::from(sweep > PI), num(x2), num(y2)),
        sx,
        sy,
        sdx: if sl > 0.0 { (sx - x1) / sl } else { a1.sin() },
        sdy: if sl > 0.0 { (sy - y1) / sl } else { -a1.cos() },
        ex,
        ey,
        edx: if el > 0.0 { (ex - x2) / el } else { -a2.sin() },
        edy: if el > 0.0 { (ey - y2) / el } else { a2.cos() },
    }
}

const SPOTS: [f64; 5] = [0.5, 0.3, 0.7, 0.15, 0.85];

fn covers(x: f64, y: f64, w: f64, h: f64, s: usize, t: usize, obstacles: Option<&[Obstacle]>) -> bool {
    obstacles.unwrap_or_default().iter().any(|v| {
        v.view != Some(s) && v.view != Some(t) && (x - v.x).abs() < (w + v.bw) / 2.0 && (y - v.y).abs() < (h + v.bh) / 2.0
    })
}

// Picks the point on a leg where a label of the given size covers no block other than the two it joins.
fn label_spot(p: &[f64], at: usize, w: f64, h: f64, s: usize, t: usize, obstacles: Option<&[Obstacle]>) -> f64 {
    if obstacles.is_none() {
        return 0.5;
    }
    for spot in SPOTS {
        let x = p[at] + (p[at + 2] - p[at]) * spot;
        let y = p[at + 1] + (p[at + 3] - p[at + 1]) * spot;
        if !covers(x, y, w, h, s, t, obstacles) {
            return spot;
        }
    }
    0.5
}

// Stacks overlapping labels along their shared line, if they fit between its markers and cover no other block or title.
// Returns the extra length needed to fit the labels.
fn stack_labels(
    stack: &[usize],
    routes: &mut [Route],
    labels: &[Label],
    legs: &[[f64; 4]],
    (s, t): (usize, usize),
    obstacles: Option<&[Obstacle]>,
) -> f64 {
    let vertical = legs[stack[0]][0] == legs[stack[0]][2];
    let mut lo = f64::NEG_INFINITY;
    let mut hi = f64::INFINITY;
    let mut need = -LABEL_GAP;
    let mut crowded = false;
    for (a, &i) in stack.iter().enumerate() {
        let leg = legs[i];
        if if vertical { leg[0] != leg[2] } else { leg[1] != leg[3] } {
            return 0.0;
        }
        lo = js::max(lo, if vertical { js::min(leg[1], leg[3]) } else { js::min(leg[0], leg[2]) });
        hi = js::min(hi, if vertical { js::max(leg[1], leg[3]) } else { js::max(leg[0], leg[2]) });
        let (p, pl) = (&routes[i], &labels[i]);
        need += (if vertical { pl.height } else { pl.width + 8.0 }) + LABEL_GAP;
        for &j in &stack[..a] {
            let (q, ql) = (&routes[j], &labels[j]);
            if (p.lx - q.lx).abs() < (pl.width + ql.width) / 2.0 + 8.0 && (p.ly - q.ly).abs() < (pl.height + ql.height) / 2.0 {
                crowded = true;
            }
        }
    }
    if !crowded {
        return 0.0;
    }
    if need > hi - lo - 2.0 * ARROW {
        return need - (hi - lo - 2.0 * ARROW);
    }
    let mut along = Vec::with_capacity(stack.len());
    let mut next = (lo + hi - need) / 2.0;
    for &i in stack {
        let (label, lx, ly) = (&labels[i], routes[i].lx, routes[i].ly);
        let size = if vertical { label.height } else { label.width + 8.0 };
        let at = next + size / 2.0;
        let (x, y) = if vertical { (lx, at) } else { (at, ly) };
        if covers(x, y, label.width + 8.0, label.height, s, t, obstacles) {
            return 0.0;
        }
        along.push(at);
        next += size + LABEL_GAP;
    }
    for (&i, at) in stack.iter().zip(along) {
        if vertical {
            routes[i].ly = at;
        } else {
            routes[i].lx = at;
        }
    }
    0.0
}

// Widens the gap in the blocks' nearest shared container.
// `base` keeps the gaps as they were when the labels were measured.
fn widen(
    parents: &[Option<usize>],
    cells: &mut [Cell],
    (s, t): (usize, usize),
    vertical: bool,
    short: f64,
    base: &mut HashMap<(usize, bool), Vec<f64>>,
) -> bool {
    let mut chain = HashSet::default();
    let mut v = Some(s);
    while let Some(at) = v {
        chain.insert(at);
        v = parents[at];
    }
    let mut tb = None;
    let mut found = Some(t);
    while let Some(at) = found.filter(|at| !chain.contains(at)) {
        tb = Some(at);
        found = parents[at];
    }
    let (Some(container), Some(tb)) = (found, tb) else { return false };
    if container == s {
        return false;
    }
    let mut sb = s;
    while let Some(p) = parents[sb].filter(|&p| p != container) {
        sb = p;
    }
    let at = if vertical {
        if cells[sb].row == cells[tb].row {
            return false;
        }
        cells[sb].row.max(cells[tb].row) - 1
    } else {
        let (l, r) = if cells[sb].col < cells[tb].col { (sb, tb) } else { (tb, sb) };
        if (cells[r].col as f64) < cells[l].col as f64 + cells[l].span {
            return false;
        }
        cells[r].col - 1
    };
    let cell = &mut cells[container];
    let gaps = if vertical { &mut cell.row_gaps } else { &mut cell.col_gaps };
    let before = base.entry((container, vertical)).or_insert_with(|| gaps.clone());
    let wanted = before.get(at).copied().unwrap_or(0.0) + short;
    if gaps.len() <= at {
        gaps.resize(at + 1, 0.0);
    }
    gaps[at] = js::max(gaps[at], wanted);
    true
}

impl Model for BlockDiagram {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        tighten(options, |tight| self.draw(config, options, tight))
    }
}

struct Drawing {
    views: Vec<View>,
    cells: Vec<Cell>,
    widths: Vec<f64>,
    gap: f64,
    obstacles: Vec<usize>,
    titles: Vec<Obstacle>,
}

impl Drawing {
    fn outline(&self, i: usize) -> Outline {
        let (v, c) = (&self.views[i], &self.cells[i]);
        Outline { index: i, x: c.x, y: c.y, bw: v.bw, bh: v.bh, kind: v.kind, shape: v.shape, mask: v.mask }
    }

    fn boxes(&self) -> Vec<Obstacle> {
        self.obstacles
            .iter()
            .map(|&i| {
                let o = self.outline(i);
                Obstacle { view: Some(i), x: o.x, y: o.y, bw: o.bw, bh: o.bh }
            })
            .collect()
    }

    // Layout keeps the widest a container has been, so each run starts from the widths it needs.
    fn place(&mut self) -> Result<(f64, f64)> {
        for (cell, &width) in self.cells.iter_mut().zip(&self.widths) {
            cell.nw = width;
        }
        let content = layout(&mut self.cells, self.gap)?;
        self.obstacles.clear();
        self.titles.clear();
        for (i, (v, c)) in self.views.iter_mut().zip(&self.cells).enumerate() {
            if v.kind == Kind::Leaf && fixed(v.shape) {
                v.bw = c.nw;
                v.bh = c.nh;
            } else if v.kind == Kind::Arrow {
                v.bw = if c.span > 1.0 { c.w } else { c.nw };
                v.bh = c.nh;
            } else {
                v.bw = c.w;
                v.bh = if v.kind == Kind::Leaf && wide(v.shape) { c.nh } else { c.h };
            }
            if v.kind == Kind::Leaf && v.shape == "cyl" {
                v.dy = js::min(12.0, js::max(6.0, v.bw / 14.0)) / 2.0;
            }
            if v.kind == Kind::Leaf || v.kind == Kind::Arrow {
                self.obstacles.push(i);
            } else if c.head > 0.0 {
                let y = c.y - c.h / 2.0 + (c.head + self.gap) / 2.0 + 2.0;
                self.titles.push(Obstacle { view: None, x: c.x, y, bw: v.label.width, bh: v.label.height });
            }
        }
        Ok(content)
    }
}

impl BlockDiagram {
    fn style_of(&self, index: usize) -> ResolvedStyle {
        let block = &self.blocks[index];
        let mut declarations: Vec<&str> = Vec::new();
        // A style list is split on commas only, so one entry can still hold several declarations.
        fn add<'a>(declarations: &mut Vec<&'a str>, styles: &'a [String]) {
            for style in styles {
                declarations.extend(style.split(';'));
            }
        }
        let own = block.classes.map(|list| self.class_lists[list].as_slice()).filter(|list| !list.is_empty());
        for name in own.map_or(vec!["default"], |list| list.iter().map(String::as_str).collect()) {
            if let Some(styles) = self.classes.get(name) {
                add(&mut declarations, styles);
            }
        }
        if let Some(styles) = &block.styles {
            add(&mut declarations, styles);
        }
        resolve_style(&declarations)
    }

    fn draw(&self, config: &Config, options: &RenderOptions, tight: bool) -> Result<Rendered> {
        let size = options.font_size.unwrap_or(16.0);
        let edge_size = js::round(size * 0.875);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);
        let icons = options.icons.as_ref();
        let configured = config.object("block").and_then(|c| c.number("padding"));
        let gap = js::min(configured.filter(|&p| p >= 0.0).map_or(GAP, |p| js::min(p, 200.0)), if tight { 6.0 } else { f64::INFINITY });
        let wrap = if tight { 80.0 } else { WRAP };

        let view = |index: usize| -> (View, Cell) {
            let block = &self.blocks[index];
            let kind_str = block.kind.as_str();
            let style = if kind_str == "space" { resolve_style::<&str>(&[]) } else { self.style_of(index) };
            let text_style = (if style.bold { style::BOLD } else { 0 }) | (if style.italic { style::ITALIC } else { 0 });
            let font_size = style.font_size.unwrap_or(size);
            let (mut kind, mut shape, mut nw, mut nh, mut head, mut mask, mut dx, mut dy) = (Kind::Leaf, "", 0.0, 0.0, 0.0, 0, 0.0, 0.0);
            let label;
            match kind_str {
                "space" => {
                    kind = Kind::Space;
                    label = Label::default();
                }
                "composite" => {
                    kind = Kind::Composite;
                    let room = if tight { title_room(options) } else { 4000.0 };
                    label = layout_label(&block.label, false, measurer, font_size, room, text_style);
                    head = if label.height > 0.0 { label.height + 4.0 } else { 0.0 };
                    nw = label.width + 2.0 * gap;
                    nh = head + 2.0 * gap;
                }
                "block_arrow" => {
                    kind = Kind::Arrow;
                    label = layout_label(&block.label, false, measurer, font_size, wrap, text_style);
                    let blank = label.lines.iter().flatten().all(|part| part.icon.is_none() && js::trim(&part.text).is_empty());
                    mask = arrow_mask(block.directions.as_deref());
                    let s = if blank { arrow_size(mask, 0.0, 0.0) } else { arrow_size(mask, label.width, label.height) };
                    (nw, nh, dx, dy) = (s.w, s.h, s.dx, s.dy);
                }
                other => {
                    shape = shape_of(other);
                    label = layout_label(&block.label, false, measurer, font_size, wrap, text_style);
                    let s = shape_size(shape, label.width, label.height);
                    nw = s.w;
                    // A cylinder's caps deepen as it widens, so it is sized for the deepest ones.
                    nh = if shape == "cyl" { js::max(s.h, label.height + 40.0) } else { s.h };
                    dy = s.dy;
                }
            }
            let cell = Cell {
                columns: if kind == Kind::Composite { block.columns } else { -1.0 },
                span: if kind == Kind::Space { 1.0 } else { block.width_in_columns.unwrap_or(1.0) },
                space: kind == Kind::Space,
                head,
                nw,
                nh,
                ..Cell::default()
            };
            (View { block: index, kind, shape, label, style, mask, dx, dy, bw: 0.0, bh: 0.0 }, cell)
        };

        let (root_view, mut root_cell) = view(0);
        root_cell.nw = 0.0;
        root_cell.nh = 0.0;
        let mut views = vec![root_view];
        let mut cells = vec![root_cell];
        let mut parents: Vec<Option<usize>> = vec![None];
        let mut by_id: HashMap<&str, usize> = HashMap::default();
        let mut i = 0;
        while i < views.len() {
            if views[i].kind == Kind::Composite {
                for &child in &self.blocks[views[i].block].children {
                    let (v, c) = view(child);
                    let index = views.len();
                    if v.kind != Kind::Space {
                        by_id.insert(&self.blocks[child].id, index);
                    }
                    cells[i].children.push(index);
                    parents.push(Some(i));
                    views.push(v);
                    cells.push(c);
                }
            }
            i += 1;
        }
        let widths = cells.iter().map(|c| c.nw).collect();
        let mut d = Drawing { views, cells, widths, gap, obstacles: Vec::new(), titles: Vec::new() };
        let mut content = d.place()?;
        let count = d.views.len();

        // Edges between the same two blocks are spread apart instead of drawn on top of each other.
        let mut pairs: HashMap<usize, usize> = HashMap::default();
        let mut labelled = HashSet::default();
        let mut ends: Vec<(usize, usize)> = Vec::new();
        let mut drawn: Vec<&Edge> = Vec::new();
        for edge in &self.edges {
            let (Some(&s), Some(&t)) = (by_id.get(edge.start.as_str()), by_id.get(edge.end.as_str())) else { continue };
            let key = s.min(t) * count + s.max(t);
            *pairs.entry(key).or_insert(0) += 1;
            if !edge.label.is_empty() {
                labelled.insert(key);
            }
            ends.push((s, t));
            drawn.push(edge);
        }
        let checking = drawn.len() * d.obstacles.len() <= OBSTACLE_BUDGET;
        let labels: Vec<Label> = drawn.iter().map(|edge| layout_label(&edge.label, false, measurer, edge_size, WRAP, 0)).collect();
        let mut legs = vec![[0.0; 4]; drawn.len()];

        let route = |d: &Drawing, legs: &mut [[f64; 4]]| -> (Vec<Route>, Vec<(usize, Vec<usize>)>) {
            let outlines: Vec<Outline> = d.obstacles.iter().map(|&i| d.outline(i)).collect();
            let boxes = d.boxes();
            let check = checking.then_some(outlines.as_slice());
            let blocked = checking.then_some(boxes.as_slice());
            let mut seen: HashMap<usize, usize> = HashMap::default();
            let mut routes = Vec::with_capacity(drawn.len());
            let mut stacks: Vec<(usize, Vec<usize>)> = Vec::new();
            for (i, &(s, t)) in ends.iter().enumerate() {
                let key = s.min(t) * count + s.max(t);
                let total = pairs.get(&key).copied().unwrap_or(1);
                let k = *seen.get(&key).unwrap_or(&0);
                seen.insert(key, k + 1);
                let label = &labels[i];
                let (so, to) = (d.outline(s), d.outline(t));
                if s == t {
                    let [px, py, r, ..] = loop_arc(&so, k + 1);
                    routes.push(Route { points: Vec::new(), loop_k: k + 1, lx: px + r + 6.0 + label.width / 2.0, ly: py - r / 2.0 });
                    continue;
                }
                let step = if labelled.contains(&key) { js::round(edge_size * 1.5) + 2.0 } else { 14.0 };
                let points = route_edge(&so, &to, (k as f64 - (total as f64 - 1.0) / 2.0) * step, check);
                let n = points.len();
                // The label goes on the longer leg.
                let first_leg = (points[2] - points[0]).abs() + (points[3] - points[1]).abs();
                let last_leg = (points[n - 2] - points[n - 4]).abs() + (points[n - 1] - points[n - 3]).abs();
                let at = if n == 6 && last_leg > first_leg { 2 } else { 0 };
                let spot = if label.width > 0.0 { label_spot(&points, at, label.width + 8.0, label.height, s, t, blocked) } else { 0.5 };
                let lx = points[at] + (points[at + 2] - points[at]) * spot;
                let ly = points[at + 1] + (points[at + 3] - points[at + 1]) * spot;
                if label.width > 0.0 && total > 1 {
                    legs[i] = [points[at], points[at + 1], points[at + 2], points[at + 3]];
                    match stacks.iter_mut().find(|(other, _)| *other == key) {
                        Some((_, stack)) => stack.push(i),
                        None => stacks.push((key, vec![i])),
                    }
                }
                routes.push(Route { points, loop_k: 0, lx, ly });
            }
            (routes, stacks)
        };

        let settle = |d: &mut Drawing, legs: &mut [[f64; 4]], grow: bool| -> (Vec<Route>, bool) {
            let (mut routes, stacks) = route(d, legs);
            let mut blocked = d.boxes();
            blocked.extend(d.titles.iter().copied());
            let blocked = checking.then_some(blocked.as_slice());
            let mut base = HashMap::default();
            let mut grown = false;
            for (_, stack) in &stacks {
                if stack.len() < 2 {
                    continue;
                }
                let pair = ends[stack[0]];
                let short = stack_labels(stack, &mut routes, &labels, legs, pair, blocked);
                let vertical = legs[stack[0]][0] == legs[stack[0]][2];
                // Keep columns narrow to fit the host in tight layouts.
                if grow && short > 0.0 && (vertical || !tight) && widen(&parents, &mut d.cells, pair, vertical, short.ceil(), &mut base) {
                    grown = true;
                }
            }
            (routes, grown)
        };
        let overlap = |routes: &[Route]| {
            let mut area = 0.0;
            for i in 0..routes.len() {
                let (p, pl) = (&routes[i], &labels[i]);
                for j in i + 1..routes.len() {
                    let (q, ql) = (&routes[j], &labels[j]);
                    let pw = (pl.width + 8.0) / 2.0;
                    let qw = (ql.width + 8.0) / 2.0;
                    let w = js::min(p.lx + pw, q.lx + qw) - js::max(p.lx - pw, q.lx - qw);
                    let h = js::min(p.ly + pl.height / 2.0, q.ly + ql.height / 2.0) - js::max(p.ly - pl.height / 2.0, q.ly - ql.height / 2.0);
                    if pl.width > 0.0 && ql.width > 0.0 && w > 0.0 && h > 0.0 {
                        area += w * h;
                    }
                }
            }
            area
        };
        // Finds the drawing's extent: min x, min y, max x, max y.
        let bound = |d: &Drawing, routes: &[Route], content: (f64, f64)| {
            let mut ext = [0.0, 0.0, content.0, content.1];
            let mut grow = |x: f64, y: f64, w: f64, h: f64| {
                if x - w / 2.0 < ext[0] {
                    ext[0] = x - w / 2.0;
                }
                if x + w / 2.0 > ext[2] {
                    ext[2] = x + w / 2.0;
                }
                if y - h / 2.0 < ext[1] {
                    ext[1] = y - h / 2.0;
                }
                if y + h / 2.0 > ext[3] {
                    ext[3] = y + h / 2.0;
                }
            };
            for (i, route) in routes.iter().enumerate() {
                if route.loop_k > 0 {
                    let [px, py, r, ..] = loop_arc(&d.outline(ends[i].0), route.loop_k);
                    grow(px, py, 2.0 * r + 2.0, 2.0 * r + 2.0);
                }
                if labels[i].width > 0.0 {
                    grow(route.lx, route.ly, labels[i].width + 8.0, labels[i].height);
                }
            }
            ext
        };

        let (mut routes, grown) = settle(&mut d, &mut legs, drawn.len() * drawn.len() <= OBSTACLE_BUDGET);
        if grown {
            let before = overlap(&routes);
            let narrow = bound(&d, &routes, content);
            let narrow = narrow[2] - narrow[0];
            // A container stretched by its row gives some of a new gap back, so the gap may take a few rounds.
            let mut grown = true;
            let mut round = 0;
            while round < 3 && grown {
                content = d.place()?;
                (routes, grown) = settle(&mut d, &mut legs, round < 2);
                round += 1;
            }
            // The drawing only grows if that leaves less of the labels covering each other, and within maxWidth.
            let wide = bound(&d, &routes, content);
            let wide = wide[2] - wide[0];
            let room = options.max_width.filter(|&w| w > 0.0).unwrap_or(f64::INFINITY);
            if overlap(&routes) > before - 1.0 || (wide > narrow && (wide + 2.0 * pad).ceil() > room) {
                for cell in &mut d.cells {
                    cell.row_gaps.clear();
                    cell.col_gaps.clear();
                }
                content = d.place()?;
                (routes, _) = settle(&mut d, &mut legs, false);
            }
        }

        let [min_x, min_y, max_x, max_y] = bound(&d, &routes, content);

        let room = if tight { title_room(options) } else { 4000.0 };
        let title = title_label(self.title.as_deref(), measurer, size, room);
        let title_height = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };
        let inner = js::max(max_x - min_x, title.width);
        let ox = pad - min_x + (inner - (max_x - min_x)) / 2.0;
        let oy = pad + title_height - min_y;
        for cell in &mut d.cells {
            cell.x += ox;
            cell.y += oy;
        }
        let width = (inner + 2.0 * pad).ceil();
        let height = (max_y - min_y + title_height + 2.0 * pad).ceil();

        let mut clusters = String::new();
        let mut nodes = String::new();
        let mut fills = Vec::new();
        for i in 1..d.views.len() {
            let (v, c) = (&d.views[i], &d.cells[i]);
            if v.kind == Kind::Space {
                continue;
            }
            let block = &self.blocks[v.block];
            let classes = class_names(&block.classes.map(|list| self.class_lists[list].join(" ")).unwrap_or_default());
            let id = esc_text(&block.id);
            if v.kind == Kind::Composite {
                let top = c.y - c.h / 2.0;
                if paints(&v.style.shape) {
                    fills.push(Fill { area: [c.x - c.w / 2.0, top, c.x + c.w / 2.0, top + c.h], shape: v.style.shape.clone() });
                }
                let attrs = text!(r#" class="pele-cluster-label"{}{}"#, ink_fill(&v.style.shape, &v.style.text, Some("var(--_m)")), v.style.text);
                put!(
                    clusters,
                    r#"<g class="pele-cluster{classes}" data-id="{id}"><rect x="{}" y="{}" width="{}" height="{}" fill="var(--_a)"{} stroke="var(--_b)"{}/>{}</g>"#,
                    num(c.x - c.w / 2.0),
                    num(top),
                    num(c.w),
                    num(c.h),
                    if sets_fill(&v.style.shape) { "" } else { r#" fill-opacity="0.5""# },
                    rounded(&v.style.shape),
                    label_svg(&v.label, c.x, top + (c.head + gap) / 2.0 + 2.0, &attrs, icons)
                );
                continue;
            }
            let arrow = v.kind == Kind::Arrow;
            let mut label = None;
            // Reuse a wider cell without changing the node size or the routes computed from it.
            if c.span > 1.0 && v.label.width > 0.0 && v.label.lines.len() > 1 && v.bw > c.nw && (arrow || !fixed(v.shape)) {
                let text_style = (if v.style.bold { style::BOLD } else { 0 }) | (if v.style.italic { style::ITALIC } else { 0 });
                let room = v.label.width + (v.bw - c.nw);
                label = Some(layout_label(&block.label, false, measurer, v.label.size, room, text_style));
            }
            let label = label.as_ref().unwrap_or(&v.label);
            let outline = if arrow {
                draw_arrow(v.mask, v.bw, v.bh, &text!("{SHAPE_ATTRS}{}", v.style.shape))
            } else {
                draw_shape(v.shape, v.bw, v.bh, &text!("{SHAPE_ATTRS}{}", v.style.shape), &text!("{LINE_ATTRS}{}", v.style.line))
            };
            let ink = if arrow || shape_filled(v.shape) { ink_fill(&v.style.shape, &v.style.text, None) } else { String::new() };
            let attrs = text!(r#" class="pele-label"{ink}{}"#, v.style.text);
            put!(
                nodes,
                r#"<g class="pele-node pele-shape-{}{classes}" data-id="{id}" transform="translate({},{})">{outline}{}</g>"#,
                if arrow { "block-arrow" } else { v.shape },
                num(c.x),
                num(c.y),
                label_svg(label, v.dx, v.dy, &attrs, icons)
            );
        }

        let mut casings = String::new();
        let mut edges = String::new();
        let mut edge_labels = String::new();
        for (i, route) in routes.iter_mut().enumerate() {
            let edge = drawn[i];
            let (start, end) = (edge.arrow_start, edge.arrow_end);
            let path = if route.loop_k > 0 {
                loop_path(&d.outline(ends[i].0), route.loop_k, marker_trim(start), marker_trim(end))
            } else {
                for point in route.points.as_chunks_mut::<2>().0 {
                    point[0] += ox;
                    point[1] += oy;
                }
                trace(&route.points, marker_trim(start), marker_trim(end))
            };
            let thick = edge.thick;
            let over = over_fills(&path.d, &[[path.sx, path.sy], [path.ex, path.ey]], &fills, "");
            if over == Over::Casing {
                casings += &edge_casing(&path, start, end, "", thick);
            }
            let (color, stroke) = match over {
                Over::Ink(ink) => (ink, text!(r#" stroke="{ink}""#)),
                _ => ("var(--_l)", String::new()),
            };
            put!(
                edges,
                r#"<g class="pele-edge" data-id="{}"{stroke}><path d="{}"{}{}/>{}{}</g>"#,
                esc_text(&edge.id),
                path.d,
                if thick { r#" stroke-width="2.5""# } else { "" },
                if edge.dotted { r#" stroke-dasharray="3 4""# } else { "" },
                marker(start, (path.sx, path.sy), (path.sdx, path.sdy), color, "none"),
                marker(end, (path.ex, path.ey), (path.edx, path.edy), color, "none")
            );
            if labels[i].width > 0.0 {
                edge_labels += &edge_label_svg(&edge.id, &labels[i], route.lx + ox, route.ly + oy, "", icons);
            }
        }

        let mut content = label_svg(&title, width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
        if !clusters.is_empty() {
            put!(content, r#"<g class="pele-clusters">{clusters}</g>"#);
        }
        content += &casings_svg(&casings);
        if !edges.is_empty() {
            put!(content, r#"<g class="pele-edges" fill="none" stroke="var(--_l)" stroke-linecap="round">{edges}</g>"#);
        }
        put!(content, r#"<g class="pele-nodes">{nodes}</g>"#);
        if !edge_labels.is_empty() {
            put!(content, r#"<g class="pele-edge-labels" font-size="{}">{edge_labels}</g>"#, js::string(edge_size));
        }
        let svg = svg_document("block", width, height, size, options, &Accessible::default(), &content);
        Ok(Rendered { svg, width, height, links: Vec::new() })
    }
}
