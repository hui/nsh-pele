use super::End;
use crate::svg::builder::num;
use crate::svg::edges::{marker, marker_trim};

const TRIANGLE: f64 = 12.0;
const DIAMOND: f64 = 16.0;
const HALF: f64 = 6.0;
const RING: f64 = 5.0;

// How far the line stops short of the node so that it meets the back of the marker.
pub fn class_marker_trim(kind: Option<End>) -> f64 {
    match kind {
        Some(End::Extension) => TRIANGLE,
        Some(End::Composition | End::Aggregation) => DIAMOND,
        Some(End::Lollipop) => 2.0 * RING,
        Some(End::Dependency) => marker_trim("arrow_point"),
        None => 0.0,
    }
}

// Draws an end marker whose tip is at (x, y), pointing along (dx, dy).
pub fn class_marker(kind: Option<End>, x: f64, y: f64, dx: f64, dy: f64, color: &str) -> String {
    let (nx, ny) = (-dy, dx);
    match kind {
        Some(End::Extension) => {
            let bx = x - dx * TRIANGLE;
            let by = y - dy * TRIANGLE;
            text!(
                r#"<path class="pele-marker" d="M{},{}L{},{}L{},{}Z" stroke-linejoin="round"/>"#,
                num(x),
                num(y),
                num(bx + nx * HALF),
                num(by + ny * HALF),
                num(bx - nx * HALF),
                num(by - ny * HALF)
            )
        }
        Some(kind @ (End::Composition | End::Aggregation)) => {
            let mx = x - (dx * DIAMOND) / 2.0;
            let my = y - (dy * DIAMOND) / 2.0;
            let half = HALF - 1.0;
            text!(
                r#"<path class="pele-marker" d="M{},{}L{},{}L{},{}L{},{}Z" stroke-linejoin="round"{}/>"#,
                num(x),
                num(y),
                num(mx + nx * half),
                num(my + ny * half),
                num(x - dx * DIAMOND),
                num(y - dy * DIAMOND),
                num(mx - nx * half),
                num(my - ny * half),
                if kind == End::Composition { text!(r#" fill="{color}""#) } else { String::new() }
            )
        }
        Some(End::Lollipop) => {
            text!(r#"<circle class="pele-marker" cx="{}" cy="{}" r="{}"/>"#, num(x - dx * RING), num(y - dy * RING), RING)
        }
        Some(End::Dependency) => marker("arrow_point", (x, y), (dx, dy), color, "none"),
        None => String::new(),
    }
}
