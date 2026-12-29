use super::Cardinality;
use crate::js;
use crate::svg::builder::num;

// How far a marker reaches back along its line from the box it touches.
pub const MARKER_LENGTH: f64 = 18.0;

const BAR: f64 = 5.0;
const FOOT: f64 = 6.0;
const FOOT_LENGTH: f64 = 10.0;
const RING: f64 = 3.5;

// Draws a crow's foot cardinality marker over the end of a line that meets a box at (x, y)
// while travelling along the unit vector (dx, dy).
pub fn er_marker(kind: Cardinality, x: f64, y: f64, dx: f64, dy: f64) -> String {
    let at = |back: f64, side: f64| text!("{},{}", num(x - dx * back - dy * side), num(y - dy * back + dx * side));
    let bar = |back: f64| text!("M{}L{}", at(back, -BAR), at(back, BAR));
    let foot = || text!("M{}L{}L{}", at(0.0, -FOOT), at(FOOT_LENGTH, 0.0), at(0.0, FOOT));
    let ring = |back: f64| {
        text!(
            r#"<circle class="pele-marker" cx="{}" cy="{}" r="{}" fill="var(--_bg)"/>"#,
            num(x - dx * back),
            num(y - dy * back),
            js::string(RING)
        )
    };
    let path = |d: String| text!(r#"<path class="pele-marker" d="{d}"/>"#);
    match kind {
        Cardinality::OnlyOne => path(bar(6.0) + &bar(10.0)),
        Cardinality::ZeroOrOne => path(bar(6.0)) + &ring(13.5),
        Cardinality::OneOrMore => path(foot() + &bar(FOOT_LENGTH + 3.5)),
        Cardinality::ZeroOrMore => path(foot()) + &ring(FOOT_LENGTH + RING + 0.5),
        Cardinality::MdParent => text!(
            r#"<path class="pele-marker" d="M{}L{}L{}L{}Z" fill="var(--_bg)"/>"#,
            at(0.0, 0.0),
            at(6.0, 4.0),
            at(12.0, 0.0),
            at(6.0, -4.0)
        ),
    }
}
