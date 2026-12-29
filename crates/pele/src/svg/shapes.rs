use super::builder::num;
use super::theme::rounded;
use crate::js;
use crate::layout::compound::CNode;
use std::f64::consts::{FRAC_1_SQRT_2, PI};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeSize {
    pub w: f64,
    pub h: f64,
    /// Vertical shift of the label from the shape's center.
    pub dy: f64,
}

pub const PAD_X: f64 = 18.0;
pub const PAD_Y: f64 = 12.0;

// Kept clear at each end of a straight side, for the corner.
const CORNER: f64 = 12.0;

// Formats coordinates, each to two decimals.
macro_rules! coords {
    ($format:literal, $($n:expr),* $(,)?) => { text!($format, $(num($n)),*) };
}

// How far an ellipse's outline has fallen away from its bounding box, `t` from the middle of a side `half` long.
fn bulge(t: f64, half: f64, depth: f64) -> f64 {
    let k = js::min(1.0, t.abs() / half);
    depth * (1.0 - (1.0 - k * k).sqrt())
}

// Half the height of the ellipse at the top of a cylinder.
fn cap(w: f64) -> f64 {
    12f64.min(js::max(6.0, w / 14.0))
}

fn triangle(tw: f64, th: f64) -> ShapeSize {
    let w = js::max(1.6 * tw + 40.0, 80.0);
    let h = (th + 10.0) / (1.0 - (tw + 8.0) / w);
    ShapeSize { w, h, dy: h / 2.0 - 10.0 - th / 2.0 }
}

/// The size of a shape around a label of `tw` by `th`.
pub fn shape_size(shape: &str, tw: f64, th: f64) -> ShapeSize {
    let h = th + 2.0 * PAD_Y;
    let w = tw + 2.0 * PAD_X;
    let (w, h, dy) = match shape {
        "stadium" => (tw + h * 0.5 + 2.0 * PAD_X - 8.0, h, 0.0),
        "fr-rect" => (w + 16.0, h, 0.0),
        "cyl" | "lin-cyl" => {
            let w = js::max(w, 56.0);
            let ry = cap(w);
            if shape == "cyl" { (w, h + 2.0 * ry, ry / 2.0) } else { (w, h + 2.0 * ry + 8.0, ry / 2.0 + 4.0) }
        }
        "circle" => {
            let d = js::max((tw * tw + th * th).sqrt() + 16.0, 44.0);
            (d, d, 0.0)
        }
        "dbl-circ" => {
            let d = js::max((tw * tw + th * th).sqrt() + 26.0, 54.0);
            (d, d, 0.0)
        }
        "ellipse" => (tw * 1.3 + 2.0 * PAD_X, th * 1.2 + 2.0 * PAD_Y, 0.0),
        "diam" => {
            let a = tw + 16.0;
            let b = th + 8.0;
            (a + 1.6 * b, a / 1.6 + b, 0.0)
        }
        "hex" | "lean-r" | "lean-l" | "trap-b" | "trap-t" => (w + h / 2.0, h, 0.0),
        "odd" | "delay" => (w + h / 4.0, h, 0.0),
        "text" => (tw + 8.0, th + 8.0, 0.0),
        "sm-circ" | "f-circ" => (14.0, 14.0, 0.0),
        "fr-circ" => (18.0, 18.0, 0.0),
        "fork" => (72.0, 8.0, 0.0),
        "lin-rect" => (w + 8.0, h, 0.0),
        "div-rect" => (w, h + 8.0, 4.0),
        "win-pane" | "st-rect" => (w + 8.0, h + 8.0, 4.0),
        "tri" => return triangle(tw, th),
        "flip-tri" => {
            let size = triangle(tw, th);
            return ShapeSize { dy: -size.dy, ..size };
        }
        "sl-rect" => (w, h + 10.0, 5.0),
        "notch-pent" => (w, h, 0.0),
        "hourglass" => (32.0, 40.0, 0.0),
        "h-cyl" => (w + 2.0 * 12f64.min(h / 4.0), h, 0.0),
        "cross-circ" => (44.0, 44.0, 0.0),
        "doc" | "tag-doc" => (w, h + 10.0, -5.0),
        "lin-doc" => (w + 8.0, h + 10.0, -5.0),
        "flag" => (w, h + 16.0, 0.0),
        "folder" => (js::max(w, 64.0), h + 8.0, 4.0),
        "bucket" => (w + 20.0, h + 10.0, 3.0),
        "console" | "browser" => (js::max(w, 72.0), h + 12.0, 6.0),
        "person" => (js::max(w, 56.0), h + 26.0, 13.0),
        "bang" => (w + 28.0, h + 24.0, 0.0),
        "cloud" => (w + 32.0, h + 24.0, 0.0),
        "brace" | "brace-r" => (w + 12.0, h, 0.0),
        "braces" => (w + 24.0, h, 0.0),
        "bolt" => (36.0, 56.0, 0.0),
        "curv-trap" => (w + h * 0.6, h, 0.0),
        "docs" => (w + 8.0, h + 18.0, -1.0),
        "bow-rect" => (w + h * 0.4, h, 0.0),
        "collapsedGroup" => (w + 8.0, h + 8.0, -2.0),
        _ => (js::max(w, 2.0 * PAD_X + 12.0), h, 0.0),
    };
    ShapeSize { w, h, dy }
}

fn path(d: &str, attrs: &str) -> String {
    text!(r#"<path d="{d}"{attrs}/>"#)
}

// A line that is part of a shape's outline.
fn stroke(d: &str, line: &str) -> String {
    text!(r#"<path d="{d}" fill="none"{line}/>"#)
}

fn poly(points: &[(f64, f64)], attrs: &str) -> String {
    let points: Vec<String> = points.iter().map(|&(x, y)| coords!("{},{}", x, y)).collect();
    text!(r#"<polygon points="{}"{attrs}/>"#, points.join(" "))
}

fn rect_at(x: f64, y: f64, w: f64, h: f64, attrs: &str) -> String {
    coords!(r#"<rect x="{}" y="{}" width="{}" height="{}""#, x, y, w, h) + attrs + "/>"
}

fn rect(w: f64, h: f64, attrs: &str) -> String {
    rect_at(-w / 2.0, -h / 2.0, w, h, attrs)
}

// A rectangle that only holds the shape's place.
fn hidden(w: f64, h: f64) -> String {
    rect(w, h, r#" fill="none" stroke="none""#)
}

fn circle(r: f64, attrs: &str) -> String {
    text!(r#"<circle r="{}"{attrs}/>"#, num(r))
}

fn brace(x: f64, h: f64, dir: f64, line: &str) -> String {
    let y = h / 2.0;
    let k = 6.0 * dir;
    stroke(&coords!("M{},{}q{},0 {},6V-6q0,6 {},6q{},0 {},6V{}q0,6 {},6", x, -y, k, k, k, -k, -k, y - 6.0, -k), line)
}

fn wave(w: f64, h: f64, attrs: &str) -> String {
    let x = w / 2.0;
    let q = w / 4.0;
    let d = coords!("M{},{}H{}V{}q{},-12 {},0t{},0Z", -x, -h / 2.0, x, h / 2.0 - 10.0, -q, -2.0 * q, -2.0 * q);
    path(&d, attrs)
}

/// Draws a shape around (0, 0). `attrs` are those of a filled shape, `line` those of a line in it.
pub fn draw_shape(shape: &str, w: f64, h: f64, attrs: &str, line: &str) -> String {
    let a = attrs;
    let (x, y) = (w / 2.0, h / 2.0);
    let solid = text!(r#" fill="var(--_l)"{line}"#);
    match shape {
        "rounded" => rect(w, h, &(coords!(r#" rx="{}""#, js::min(12.0, y)) + a)),
        "stadium" => rect(w, h, &(coords!(r#" rx="{}""#, y) + a)),
        "fr-rect" => {
            let i = x - 8.0;
            rect(w, h, &rounded(a)) + &stroke(&coords!("M{},{}V{}M{},{}V{}", -i, -y, y, i, -y, y), line)
        }
        "cyl" | "lin-cyl" => {
            let ry = cap(w);
            let top = -y + ry;
            let bottom = y - ry;
            let body = coords!("M{},{}A{},{} 0 0 1 {},{}V{}A{},{} 0 0 1 {},{}Z", -x, top, x, ry, x, top, bottom, x, ry, -x, bottom);
            let arc = |y: f64| coords!("M{},{}A{},{} 0 0 0 {},{}", -x, y, x, ry, x, y);
            let lines = if shape == "cyl" { arc(top) } else { arc(top) + &arc(top + 8.0) };
            path(&body, a) + &stroke(&lines, line)
        }
        "circle" | "sm-circ" => circle(x, a),
        "dbl-circ" => circle(x, a) + &circle(x - 5.0, &text!(r#" fill="none"{line}"#)),
        "f-circ" => circle(x, &solid),
        "fr-circ" => circle(x, a) + &circle(x - 4.0, &solid),
        "ellipse" => coords!(r#"<ellipse rx="{}" ry="{}""#, x, y) + a + "/>",
        "diam" => poly(&[(0.0, -y), (x, 0.0), (0.0, y), (-x, 0.0)], a),
        "hex" => {
            let m = h / 4.0;
            poly(&[(-x + m, -y), (x - m, -y), (x, 0.0), (x - m, y), (-x + m, y), (-x, 0.0)], a)
        }
        "odd" => poly(&[(-x, -y), (x, -y), (x, y), (-x, y), (-x + h / 4.0, 0.0)], a),
        "lean-r" => poly(&[(-x + h / 4.0, -y), (x, -y), (x - h / 4.0, y), (-x, y)], a),
        "lean-l" => poly(&[(-x, -y), (x - h / 4.0, -y), (x, y), (-x + h / 4.0, y)], a),
        "trap-b" => poly(&[(-x + h / 4.0, -y), (x - h / 4.0, -y), (x, y), (-x, y)], a),
        "trap-t" => poly(&[(-x, -y), (x, -y), (x - h / 4.0, y), (-x + h / 4.0, y)], a),
        "text" => hidden(w, h),
        "fork" => rect(w, h, &text!(r#" rx="2"{solid}"#)),
        "notch-rect" => poly(&[(-x + 10.0, -y), (x, -y), (x, y), (-x, y), (-x, -y + 10.0)], a),
        "lin-rect" => rect(w, h, &rounded(a)) + &stroke(&coords!("M{},{}V{}", -x + 8.0, -y, y), line),
        "div-rect" => rect(w, h, &rounded(a)) + &stroke(&coords!("M{},{}H{}", -x, -y + 8.0, x), line),
        "win-pane" => rect(w, h, &rounded(a)) + &stroke(&coords!("M{},{}V{}M{},{}H{}", -x + 8.0, -y, y, -x, -y + 8.0, x), line),
        "tri" => poly(&[(0.0, -y), (x, y), (-x, y)], a),
        "flip-tri" => poly(&[(-x, -y), (x, -y), (0.0, y)], a),
        "sl-rect" => poly(&[(-x, -y + 10.0), (x, -y), (x, y), (-x, y)], a),
        "notch-pent" => {
            let c = 10.0;
            poly(&[(-x + c, -y), (x - c, -y), (x, -y + c), (x, y), (-x, y), (-x, -y + c)], a)
        }
        "hourglass" => poly(&[(-x, -y), (x, -y), (-x, y), (x, y)], a),
        "delay" => path(&coords!("M{},{}H{}A{},{} 0 0 1 {},{}H{}Z", -x, -y, x - y, y, y, x - y, y, -x), a),
        "h-cyl" => {
            let rx = js::min(12.0, h / 4.0);
            let l = -x + rx;
            let r = x - rx;
            let body = coords!("M{},{}H{}A{},{} 0 0 1 {},{}H{}A{},{} 0 0 1 {},{}Z", l, -y, r, rx, y, r, y, l, rx, y, l, -y);
            path(&body, a) + &stroke(&coords!("M{},{}A{},{} 0 0 0 {},{}", r, -y, rx, y, r, y), line)
        }
        "cross-circ" => {
            let k = x * FRAC_1_SQRT_2;
            circle(x, a) + &stroke(&coords!("M{},{}L{},{}M{},{}L{},{}", -k, -k, k, k, k, -k, -k, k), line)
        }
        "st-rect" => [0.0, 1.0, 2.0]
            .map(|i| rect_at(-x + (2.0 - i) * 4.0, -y + i * 4.0, w - 8.0, h - 8.0, &rounded(a)))
            .concat(),
        "doc" => wave(w, h, a),
        "flag" => {
            let y = y - 8.0;
            let q = w / 4.0;
            let d = coords!("M{},{}q{},-10 {},0t{},0V{}q{},10 {},0t{},0Z", -x, -y, q, 2.0 * q, 2.0 * q, y, -q, -2.0 * q, -2.0 * q);
            path(&d, a)
        }
        "datastore" => {
            let open = a.replacen(r#"stroke="var(--_b)""#, r#"stroke="none""#, 1);
            rect(w, h, &open) + &stroke(&coords!("M{},{}H{}M{},{}H{}", -x, -y, x, -x, y, x), line)
        }
        "folder" => {
            let tab = js::min(w * 0.4, 48.0);
            path(&coords!("M{},{}H{}L{},{}H{}V{}H{}Z", -x, -y, -x + tab, -x + tab + 8.0, -y + 8.0, x, y, -x), a)
        }
        "bucket" => {
            let ry = 5.0;
            let taper = h / 6.0;
            let top = -y + ry;
            let base = x - taper;
            let body = coords!(
                "M{},{}A{},{} 0 0 1 {},{}L{},{}A{},{} 0 0 1 {},{}Z",
                -x, top, x, ry, x, top, base, y - ry, base, ry, -x + taper, y - ry
            );
            path(&body, a) + &stroke(&coords!("M{},{}A{},{} 0 0 0 {},{}", -x, top, x, ry, x, top), line)
        }
        "console" => {
            let d = coords!(
                "M{},{}H{}M{},{}l3,2.5l-3,2.5M{},{}h4",
                -x, -y + 12.0, x, -x + 7.0, -y + 4.0, -x + 13.0, -y + 9.0
            );
            rect(w, h, &rounded(a)) + &stroke(&d, line)
        }
        "browser" => {
            let dot = |i: f64| coords!(r#"<circle cx="{}" cy="{}" r="1.5" fill="none""#, -x + 8.0 + i * 7.0, -y + 6.0) + line + "/>";
            rect(w, h, &rounded(a)) + &stroke(&coords!("M{},{}H{}", -x, -y + 12.0, x), line) + &[0.0, 1.0, 2.0].map(dot).concat()
        }
        "person" => {
            let body = rect_at(-x, -y + 26.0, w, h - 26.0, &text!(r#" rx="12"{a}"#));
            body + &coords!(r#"<circle cy="{}" r="13""#, -y + 14.0) + a + "/>"
        }
        "bang" => {
            let spikes = 14.0;
            let point = |i: i32| {
                let angle = (PI * f64::from(i)) / spikes - PI / 2.0;
                let k = if i % 2 == 0 { 1.0 } else { 0.82 };
                (angle.cos() * x * k, angle.sin() * y * k)
            };
            poly(&(0..28).map(point).collect::<Vec<_>>(), a)
        }
        "cloud" => {
            let r = y * 0.55;
            let d = coords!(
                "M{},{}A{},{} 0 0 1 {},{}A{},{} 0 0 1 {},{}A{},{} 0 0 1 {},{}A{},{} 0 0 1 {},{}Z",
                -x + r, y, r, r, -x + r * 0.6, -y * 0.1, x * 0.42, y * 0.7, -x * 0.1, -y * 0.72, x * 0.4, y * 0.62, x * 0.62,
                -y * 0.42, r * 1.05, r * 1.05, x - r, y
            );
            path(&d, a)
        }
        "brace" => hidden(w, h) + &brace(-x + 12.0, h, -1.0, line),
        "brace-r" => hidden(w, h) + &brace(x - 12.0, h, 1.0, line),
        "braces" => hidden(w, h) + &brace(-x + 12.0, h, -1.0, line) + &brace(x - 12.0, h, 1.0, line),
        "bolt" => poly(
            &[(w * 0.15, -y), (-x, h * 0.08), (-w * 0.05, h * 0.08), (-w * 0.15, y), (x, -h * 0.08), (w * 0.05, -h * 0.08)],
            a,
        ),
        "curv-trap" => {
            let k = h * 0.3;
            path(&coords!("M{},{}H{}A{},{} 0 0 1 {},{}H{}L{},0Z", -x + k, -y, x - k, k, y, x - k, y, -x + k, -x), a)
        }
        "docs" => {
            let page = wave(w - 8.0, h - 8.0, a);
            ["4,-4", "0,0", "-4,4"].map(|at| text!(r#"<g transform="translate({at})">{page}</g>"#)).concat()
        }
        "bow-rect" => {
            let k = h * 0.2;
            let d = coords!("M{},{}H{}A{},{} 0 0 0 {},{}H{}A{},{} 0 0 1 {},{}Z", -x + k, -y, x, k, y, x, y, -x + k, k, y, -x + k, -y);
            path(&d, a)
        }
        "tag-rect" => rect(w, h, &rounded(a)) + &stroke(&coords!("M{},{}L{},{}", x - 12.0, y, x, y - 12.0), line),
        "tag-doc" => wave(w, h, a) + &stroke(&coords!("M{},{}L{},{}", x - 12.0, y - 14.0, x, y - 26.0), line),
        "lin-doc" => wave(w, h, a) + &stroke(&coords!("M{},{}V{}", -x + 8.0, -y, y - 6.0), line),
        "collapsedGroup" => {
            rect_at(-x + 6.0, -y + 8.0, w - 12.0, h - 8.0, &rounded(a)) + &rect_at(-x, -y, w, h - 4.0, &rounded(a))
        }
        _ => rect(w, h, &rounded(a)),
    }
}

/// Distance from the bounding box to the outline on a side: 0 top, 1 right, 2 bottom, 3 left.
/// `t` is how far along the side from its middle, to the right or down.
pub fn shape_inset(shape: &str, w: f64, h: f64, side: usize, t: f64) -> f64 {
    let sideways = side % 2 == 1;
    let at_sides = |inset: f64| if sideways { inset } else { 0.0 };
    match shape {
        "circle" | "dbl-circ" | "ellipse" | "sm-circ" | "f-circ" | "fr-circ" | "cross-circ" => {
            if sideways { bulge(t, h / 2.0, w / 2.0) } else { bulge(t, w / 2.0, h / 2.0) }
        }
        "stadium" => at_sides(bulge(t, h / 2.0, h / 2.0)),
        "cyl" | "lin-cyl" => if sideways { 0.0 } else { bulge(t, w / 2.0, cap(w)) },
        "diam" => if sideways { t.abs() * w / h } else { t.abs() * h / w },
        "hex" => at_sides(t.abs() / 2.0),
        "odd" if side == 3 => h / 4.0,
        "lean-r" | "lean-l" | "trap-b" | "trap-t" => at_sides(h / 8.0),
        "tri" | "flip-tri" | "bolt" => at_sides(w / 4.0),
        "sl-rect" if side == 0 => 5.0,
        "hourglass" => at_sides(w / 2.0),
        "doc" | "docs" | "tag-doc" | "lin-doc" if side == 2 => 10.0,
        "flag" => if sideways { 0.0 } else { 8.0 },
        "bucket" => at_sides(h / 12.0),
        "bang" => 3.0,
        "cloud" => if sideways { 2.0 } else { 1.0 },
        "bow-rect" if side == 1 => h * 0.2,
        _ => 0.0,
    }
}

/// How much of a side of the shape edges may spread along, centered on its middle, when the flow
/// runs down or, if `sideways`, across. A shape without one keeps its edges at the middle.
pub fn shape_span(shape: &str, w: f64, h: f64, sideways: bool) -> f64 {
    let side = if sideways { h } else { w };
    // Straight along the top and bottom except for a cut at each end, and not straight at the sides.
    let across = |cut: f64| if sideways { 0.0 } else { w - 2.0 * cut - 2.0 * CORNER };
    let span = match shape {
        "rect" | "rounded" | "fr-rect" | "text" | "notch-rect" | "lin-rect" | "div-rect" | "win-pane" | "notch-pent" | "datastore"
        | "console" | "browser" | "tag-rect" => side - 2.0 * CORNER,
        "circle" | "dbl-circ" | "ellipse" | "diam" | "sm-circ" | "f-circ" | "fr-circ" | "cross-circ" => side * 0.6,
        "stadium" => if sideways { h * 0.6 } else { w - h },
        "cyl" => if sideways { h - 2.0 * CORNER - 12.0 } else { w * 0.6 },
        "lin-cyl" => if sideways { h - 2.0 * CORNER - 20.0 } else { w * 0.6 },
        "hex" => if sideways { h * 0.5 } else { w - h / 2.0 - CORNER },
        "odd" => across(0.0),
        "lean-r" | "lean-l" | "trap-b" | "trap-t" => across(h / 4.0),
        "fork" => side - 8.0,
        "st-rect" => side - 2.0 * CORNER - 8.0,
        _ => 0.0,
    };
    js::max(0.0, span)
}

pub fn shape_has_label(shape: &str) -> bool {
    !matches!(shape, "sm-circ" | "f-circ" | "fr-circ" | "fork" | "hourglass" | "cross-circ" | "bolt")
}

/// Whether style fills apply to the shape.
pub fn shape_filled(shape: &str) -> bool {
    !matches!(shape, "text" | "brace" | "brace-r" | "braces")
}

/// The side of a node's layout box that a route end lies on: 0 top, 1 right, 2 bottom, 3 left.
pub fn end_side(point: [f64; 3], c: &CNode) -> Option<usize> {
    let dx = point[0] - c.x;
    let dy = point[1] - c.y;
    if (dy.abs() - c.h / 2.0).abs() < 0.5 {
        return Some(if dy < 0.0 { 0 } else { 2 });
    }
    if (dx.abs() - c.w / 2.0).abs() < 0.5 {
        return Some(if dx < 0.0 { 3 } else { 1 });
    }
    None
}

/// Moves a route end from a node's layout box onto the outline of the shape of size w by h drawn in it.
pub fn inset_route(point: &mut [f64; 3], shape: &str, w: f64, h: f64, c: &CNode) {
    if c.is_group {
        return;
    }
    let Some(side) = end_side(*point, c) else { return };
    // Along the axis the side faces, and along the side itself.
    let (axis, t, slack) =
        if side % 2 == 0 { (1, point[0] - c.x, (c.h - h) / 2.0) } else { (0, point[1] - c.y, (c.w - w) / 2.0) };
    let amount = shape_inset(shape, w, h, side, t) + slack;
    point[axis] += if side == 0 || side == 3 { amount } else { -amount };
}
