use super::{Node, Railroad};
use crate::core::Model;
use crate::diagrams::common::fit_width::{tighten, title_room};
use crate::error::Result;
use crate::js;
use crate::svg::builder::{esc, esc_text, label_svg, num};
use crate::svg::root::svg_document;
use crate::svg::theme::{FONT_MONO, ROUNDED};
use crate::svg::title::TITLE_ATTRS;
use crate::text::entities::decode_entities;
use crate::text::label::layout_label;
use crate::text::measurer::{TextMeasurer, style};
use crate::types::{RenderOptions, Rendered};
use crate::value::{Config, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Terminal,
    NonTerminal,
    Special,
    Sequence,
    Choice,
    Bypass,
    Loop,
    Folded,
}

// A laid-out element. The track enters at the left edge and leaves at the right edge on one
// baseline, with `up` above it and `down` below it.
struct Layout {
    kind: Kind,
    width: f64,
    up: f64,
    down: f64,
    kids: Vec<Layout>,
    // A leaf's text, or a loop's count.
    text: String,
    // The name a non-terminal refers to.
    id: String,
    // How far a bypass rises above the baseline, or a loop drops below it.
    reach: f64,
}

impl Layout {
    fn new(kind: Kind, width: f64, up: f64, down: f64, kids: Vec<Layout>) -> Self {
        Layout { kind, width, up, down, kids, text: String::new(), id: String::new(), reach: 0.0 }
    }
}

// As deep as the rule it lays out, so it is taken apart without recursion.
impl Drop for Layout {
    fn drop(&mut self) {
        let mut pending = std::mem::take(&mut self.kids);
        while let Some(mut layout) = pending.pop() {
            pending.append(&mut layout.kids);
        }
    }
}

struct Metrics<'a> {
    measurer: &'a dyn TextMeasurer,
    size: f64,
    padding: f64,
    height: f64,
    // Space between elements in a sequence, and between stacked branches.
    gap: f64,
    sep: f64,
    arc: f64,
}

const LEAD: f64 = 12.0;
const HEAD_GAP: f64 = 6.0;
const RULE_GAP: f64 = 18.0;
const COUNT_SIZE: f64 = 12.0;
const ARROW: f64 = 7.0;

fn option(config: Option<&Config>, key: &str, fallback: f64, max: f64) -> f64 {
    config.and_then(|c| c.number(key)).filter(|&value| value >= 0.0).map_or(fallback, |value| js::min(value, max))
}

// Text is literal here: a terminal such as "<br>" or "*" is itself, not markup. Mermaid's `#35;`
// codes still stand for characters, and escapes that would be invisible are written out.
fn shown(text: &str) -> String {
    let decoded = if text.contains("¶ß") { decode_entities(&text.replace('&', "&amp;")).into_owned() } else { text.into() };
    let mut out = String::with_capacity(decoded.len());
    for c in decoded.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

fn even(value: f64) -> f64 {
    (value / 2.0).ceil() * 2.0
}

fn leaf(kind: Kind, text: String, id: String, style: u32, m: &Metrics) -> Layout {
    let half = m.height / 2.0;
    let width = js::max(even(m.measurer.width(&text, m.size, style) + 2.0 * m.padding), m.height);
    let mut layout = Layout::new(kind, width, half, half, Vec::new());
    (layout.text, layout.id) = (text, id);
    layout
}

fn count(min: f64, max: f64) -> String {
    if max == f64::INFINITY && min <= 1.0 {
        return String::new();
    }
    let text = |value: f64| if value.is_finite() { js::string(value) } else { "∞".into() };
    if min == max {
        return text(min) + "×";
    }
    if max == f64::INFINITY {
        return text!("≥{}×", text(min));
    }
    if min == 0.0 { text!("≤{}×", text(max)) } else { text!("{}–{}×", text(min), text(max)) }
}

// Where the next branch of a choice sits below the baseline, given the one above it.
fn below(offset: f64, above: &Layout, branch: &Layout, m: &Metrics) -> f64 {
    js::max(offset + above.down + m.sep + branch.up, 2.0 * m.arc)
}

fn bypass(kid: Layout, m: &Metrics) -> Layout {
    let reach = js::max(kid.up + m.sep, 2.0 * m.arc);
    let (width, down) = (kid.width + 4.0 * m.arc, kid.down);
    let mut layout = Layout::new(Kind::Bypass, width, reach, down, vec![kid]);
    layout.reach = reach;
    layout
}

fn rows_of(kids: &[Layout]) -> (f64, f64) {
    kids.iter().fold((0.0, 0.0), |(up, down), kid| (js::max(up, kid.up), js::max(down, kid.down)))
}

fn build(node: &Node, mut kids: Vec<Layout>, room: f64, m: &Metrics) -> Layout {
    match node {
        Node::Terminal(value) => {
            let text = shown(value);
            let text = if !text.is_empty() && text.bytes().all(|b| b == b' ') { "␣".repeat(text.len()) } else { text };
            leaf(Kind::Terminal, text, String::new(), style::MONO, m)
        }
        Node::Nonterminal(name) => leaf(Kind::NonTerminal, shown(name), name.clone(), 0, m),
        Node::Special(text) => leaf(Kind::Special, text!("? {} ?", shown(text)), String::new(), style::ITALIC, m),
        Node::Sequence(_) => {
            let mut width = js::max(0.0, kids.len() as f64 - 1.0) * m.gap;
            let mut up = 0.0;
            let mut down = 0.0;
            for kid in &kids {
                width += kid.width;
                up = js::max(up, kid.up);
                down = js::max(down, kid.down);
            }
            if width <= room || kids.len() < 2 {
                return Layout::new(Kind::Sequence, width, up, down, kids);
            }
            let mut rows: Vec<Layout> = Vec::new();
            let mut row: Vec<Layout> = Vec::new();
            let mut row_width = 0.0;
            let flush = |row: &mut Vec<Layout>, row_width: &mut f64, rows: &mut Vec<Layout>| {
                let (up, down) = rows_of(row);
                rows.push(Layout::new(Kind::Sequence, *row_width, up, down, std::mem::take(row)));
                *row_width = 0.0;
            };
            for kid in kids.drain(..) {
                if !row.is_empty() && row_width + m.gap + kid.width > js::max(40.0, room - 6.0 * m.arc) {
                    flush(&mut row, &mut row_width, &mut rows);
                }
                row_width += (if row.is_empty() { 0.0 } else { m.gap }) + kid.width;
                row.push(kid);
            }
            flush(&mut row, &mut row_width, &mut rows);
            if rows.len() < 2 {
                let kids = rows.pop().map(|mut row| std::mem::take(&mut row.kids)).unwrap_or_default();
                return Layout::new(Kind::Sequence, width, up, down, kids);
            }
            let mut folded_width = 0.0;
            let mut offset = 0.0;
            for i in 0..rows.len() {
                folded_width = js::max(folded_width, rows[i].width);
                if i > 0 {
                    offset += rows[i - 1].down + js::max(m.sep, 2.0 * m.arc) + rows[i].up;
                }
            }
            let (first_up, last_down) = (rows[0].up, rows[rows.len() - 1].down);
            Layout::new(Kind::Folded, folded_width + 6.0 * m.arc, first_up, offset + last_down, rows)
        }
        Node::Choice(_) => {
            let mut inner = 0.0;
            let mut offset = 0.0;
            for i in 0..kids.len() {
                inner = js::max(inner, kids[i].width);
                if i > 0 {
                    offset = below(offset, &kids[i - 1], &kids[i], m);
                }
            }
            let up = kids.first().map_or(0.0, |kid| kid.up);
            let down = kids.last().map_or(0.0, |kid| offset + kid.down);
            Layout::new(Kind::Choice, inner + 4.0 * m.arc, up, down, kids)
        }
        Node::Optional(_) => match kids.pop() {
            Some(kid) => bypass(kid, m),
            None => Layout::new(Kind::Sequence, 0.0, 0.0, 0.0, Vec::new()),
        },
        &Node::Repetition { min, max, .. } => {
            let Some(kid) = kids.pop() else { return Layout::new(Kind::Sequence, 0.0, 0.0, 0.0, Vec::new()) };
            if min == 1.0 && max == 1.0 {
                return kid;
            }
            let text = count(min, max);
            let reach = js::max(kid.down + m.sep, 2.0 * m.arc);
            let label = if text.is_empty() { 0.0 } else { even(m.measurer.width(&text, COUNT_SIZE, 0)) };
            let width = js::max(kid.width, label) + 2.0 * m.arc;
            let down = reach + if text.is_empty() { ARROW / 2.0 + 1.0 } else { COUNT_SIZE + 6.0 };
            let up = kid.up;
            let mut looped = Layout::new(Kind::Loop, width, up, down, vec![kid]);
            (looped.text, looped.reach) = (text, reach);
            if min == 0.0 { bypass(looped, m) } else { looped }
        }
    }
}

fn around(node: &Node, arc: f64) -> f64 {
    match node {
        Node::Choice(_) | Node::Optional(_) => 4.0 * arc,
        &Node::Repetition { min, .. } => (if min == 0.0 { 6.0 } else { 2.0 }) * arc,
        Node::Sequence(_) => 6.0 * arc,
        _ => 0.0,
    }
}

// Lays the tree out bottom-up without recursion, so that nesting depth is bounded by memory, not
// by the stack. A sequence that folds puts its rows inside rails, so its parts are sized for those rows.
fn measure(root: &Node, m: &Metrics, room: f64) -> Layout {
    struct Frame<'a> {
        node: &'a Node,
        room: f64,
        done: Vec<Layout>,
    }
    let mut frames = vec![Frame { node: root, room, done: Vec::new() }];
    loop {
        let Some(top) = frames.last_mut() else { return Layout::new(Kind::Sequence, 0.0, 0.0, 0.0, Vec::new()) };
        let parts = top.node.parts();
        if top.done.len() < parts.len() {
            let child = &parts[top.done.len()];
            let room = js::max(40.0, top.room - around(top.node, m.arc));
            frames.push(Frame { node: child, room, done: Vec::new() });
            continue;
        }
        let Some(frame) = frames.pop() else { continue };
        let value = build(frame.node, frame.done, frame.room, m);
        match frames.last_mut() {
            Some(parent) => parent.done.push(value),
            None => return value,
        }
    }
}

impl Model for Railroad {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        tighten(options, |tight| Ok(self.draw(config, options, tight)))
    }
}

struct Pen<'a> {
    m: &'a Metrics<'a>,
    track: String,
    arrows: String,
    nodes: String,
    box_top: f64,
    text_shift: f64,
    stroke: &'a str,
}

impl Pen<'_> {
    fn line(&mut self, x1: f64, y: f64, x2: f64) {
        if x2 > x1 {
            put!(self.track, "M{},{}H{}", num(x1), num(y), num(x2));
        }
    }

    fn place(&mut self, root: &Layout, left: f64, baseline: f64) {
        let m = self.m;
        let arc = m.arc;
        let a = num(arc);
        let turn = |sweep: u8, dx: &str, dy: &str| text!("a{a},{a} 0 0 {sweep} {dx}{a},{dy}{a}");
        let east_to_south = turn(1, "", "");
        let south_to_east = turn(0, "", "");
        let east_to_north = turn(0, "", "-");
        let north_to_east = turn(1, "", "-");
        let loop_down = turn(0, "-", "");
        let loop_up = turn(0, "-", "-");

        let mut boxes: Vec<(&Layout, f64, f64)> = vec![(root, left, baseline)];
        while let Some((layout, x, y)) = boxes.pop() {
            let kids = &layout.kids;
            let right = x + layout.width;
            match layout.kind {
                Kind::Sequence => {
                    let mut kx = right;
                    for i in (0..kids.len()).rev() {
                        kx -= kids[i].width;
                        boxes.push((&kids[i], kx, y));
                        if i > 0 {
                            self.line(kx - m.gap, y, kx);
                        }
                        kx -= m.gap;
                    }
                }
                Kind::Folded => {
                    let start = x + 2.0 * arc;
                    let from = boxes.len();
                    let mut offset = 0.0;
                    self.line(x, y, start);
                    for (i, kid) in kids.iter().enumerate() {
                        let ky = y + offset;
                        boxes.push((kid, start, ky));
                        if let Some(next) = kids.get(i + 1) {
                            let next_offset = offset + kid.down + js::max(m.sep, 2.0 * arc) + next.up;
                            let mid = y + offset + kid.down + js::max(m.sep, 2.0 * arc) / 2.0;
                            put!(
                                self.track,
                                "M{},{}H{}V{}H{}V{}H{}",
                                num(start + kid.width),
                                num(ky),
                                num(right - 2.0 * arc),
                                num(mid),
                                num(x + arc),
                                num(y + next_offset),
                                num(start)
                            );
                            put!(self.arrows, "M{},{}l7,3.5l-7,3.5z", num(start - ARROW), num(y + next_offset - ARROW / 2.0));
                            offset = next_offset;
                        } else {
                            put!(
                                self.track,
                                "M{},{}H{}V{}H{}",
                                num(start + kid.width),
                                num(ky),
                                num(right - arc),
                                num(y),
                                num(right)
                            );
                        }
                    }
                    boxes[from..].reverse();
                }
                Kind::Choice => {
                    let inner = layout.width - 4.0 * arc;
                    let rail_in = x + arc;
                    let rail_out = right - arc;
                    let from = boxes.len();
                    let mut offset = 0.0;
                    for (i, kid) in kids.iter().enumerate() {
                        if i > 0 {
                            offset = below(offset, &kids[i - 1], kid, m);
                        }
                        let ky = y + offset;
                        let kx = x + 2.0 * arc + (inner - kid.width) / 2.0;
                        let last = i == kids.len() - 1;
                        if i == 0 {
                            self.line(x, y, kx);
                            self.line(kx + kid.width, y, right);
                        } else {
                            let track = &mut self.track;
                            if last {
                                put!(track, "M{},{}{east_to_south}V{}", num(x), num(y), num(ky - arc));
                            } else {
                                put!(track, "M{},{}", num(rail_in), num(ky - arc));
                            }
                            track.push_str(&south_to_east);
                            let straight = kx > rail_in + arc;
                            if straight {
                                put!(track, "H{}", num(kx));
                            }
                            put!(track, "M{},{}", num(kx + kid.width), num(ky));
                            if straight {
                                put!(track, "H{}", num(rail_out - arc));
                            }
                            track.push_str(&east_to_north);
                            if last {
                                put!(track, "V{}{north_to_east}", num(y + arc));
                            }
                        }
                        boxes.push((kid, kx, ky));
                    }
                    // Reversed, so that the branches come off the stack top to bottom.
                    boxes[from..].reverse();
                }
                Kind::Bypass => {
                    let Some(kid) = kids.first() else { continue };
                    let kx = x + 2.0 * arc;
                    self.line(x, y, kx);
                    self.line(kx + kid.width, y, right);
                    put!(
                        self.track,
                        "M{},{}{east_to_north}V{}{north_to_east}H{}{east_to_south}V{}{south_to_east}",
                        num(x),
                        num(y),
                        num(y - layout.reach + arc),
                        num(right - 2.0 * arc),
                        num(y - arc)
                    );
                    boxes.push((kid, kx, y));
                }
                Kind::Loop => {
                    let Some(kid) = kids.first() else { continue };
                    let kx = x + (layout.width - kid.width) / 2.0;
                    let loop_y = y + layout.reach;
                    let middle = x + layout.width / 2.0;
                    self.line(x, y, kx);
                    self.line(kx + kid.width, y, right);
                    put!(
                        self.track,
                        "M{},{}{loop_down}V{}{south_to_east}H{}{east_to_north}V{}{loop_up}",
                        num(x + arc),
                        num(y),
                        num(loop_y - arc),
                        num(right - arc),
                        num(y + arc)
                    );
                    put!(self.arrows, "M{},{}l7,-3.5v7z", num(middle - ARROW / 2.0), num(loop_y));
                    if !layout.text.is_empty() {
                        put!(
                            self.nodes,
                            r#"<text class="pele-edge-label pele-count" x="{}" y="{}" font-size="12" fill="var(--_m)">{}</text>"#,
                            num(middle),
                            num(loop_y + COUNT_SIZE + 3.0),
                            esc(&layout.text)
                        );
                    }
                    boxes.push((kid, kx, y));
                }
                Kind::Terminal | Kind::NonTerminal | Kind::Special => {
                    let text = &layout.text;
                    let space =
                        if text.starts_with(' ') || text.ends_with(' ') || text.contains("  ") { r#" xml:space="preserve""# } else { "" };
                    let shape = text!(
                        r#"<rect x="{}" y="{}" width="{}" height="{}""#,
                        num(x),
                        num(y - self.box_top),
                        num(layout.width),
                        num(m.height)
                    );
                    let label = text!(r#"<text x="{}" y="{}"{space}"#, num(x + layout.width / 2.0), num(y + self.text_shift));
                    let stroke = self.stroke;
                    match layout.kind {
                        Kind::Terminal => {
                            put!(
                                self.nodes,
                                r#"<g class="pele-node pele-terminal">{shape} rx="{}" fill="var(--_s)" stroke="var(--_b)"{stroke}/>{label} font-family="{FONT_MONO}">{}</text></g>"#,
                                num(self.box_top),
                                esc(text)
                            )
                        }
                        Kind::NonTerminal => {
                            put!(
                                self.nodes,
                                r#"<g class="pele-node pele-nonterminal" data-id="{}">{shape} fill="var(--_bg)" stroke="var(--_b)"{stroke}{ROUNDED}/>{label}>{}</text></g>"#,
                                esc_text(&layout.id),
                                esc(text)
                            )
                        }
                        _ => {
                            put!(
                                self.nodes,
                                r#"<g class="pele-node pele-special">{shape} fill="var(--_bg)" stroke="var(--_b)" stroke-dasharray="4 3"{stroke}{ROUNDED}/>{label} font-style="italic"><tspan fill="var(--_m)">? </tspan>{}<tspan fill="var(--_m)"> ?</tspan></text></g>"#,
                                esc(text.get(2..text.len().saturating_sub(2)).unwrap_or_default())
                            )
                        }
                    }
                }
            }
        }
    }
}

impl Railroad {
    fn draw(&self, config: &Config, options: &RenderOptions, tight: bool) -> Rendered {
        let conf = config.object("railroad");
        let base = options.font_size.unwrap_or(16.0);
        let font_size = option(conf, "fontSize", 0.0, 200.0);
        let size = if font_size != 0.0 { font_size } else { js::round(base * 0.875) };
        let head_size = if font_size != 0.0 { font_size } else { base };
        let padding = option(conf, "padding", -1.0, 200.0);
        let line_height = js::round(size * 1.5);
        let measurer = options.measurer();
        let m = Metrics {
            measurer: &*measurer,
            size,
            padding: if padding < 0.0 { 12.0 } else { padding },
            height: even(line_height + if padding < 0.0 { 9.0 } else { 2.0 * padding }),
            gap: js::min(option(conf, "horizontalSeparation", 16.0, 500.0), if tight { 12.0 } else { f64::INFINITY }),
            sep: option(conf, "verticalSeparation", 10.0, 500.0),
            arc: js::min(option(conf, "arcRadius", 10.0, 200.0), if tight { 6.0 } else { f64::INFINITY }),
        };
        let hidden = conf.and_then(|c| c.get("showMarkers")) == Some(&Value::Bool(false));
        let radius = if hidden { 0.0 } else { option(conf, "markerRadius", 4.0, 50.0) };
        let stroke_width = option(conf, "strokeWidth", 0.0, 20.0);
        let stroke = if stroke_width > 0.0 { text!(r#" stroke-width="{}""#, num(stroke_width)) } else { String::new() };
        let pad = options.padding.unwrap_or(8.0);

        let title_width = if tight { title_room(options) } else { 4000.0 };
        let title = layout_label(self.title.as_deref().unwrap_or_default(), false, m.measurer, base, title_width, style::BOLD);
        let title_height = if title.height > 0.0 { title.height + 16.0 } else { 0.0 };
        let head_height = js::round(head_size * 1.5);
        let mut pen = Pen {
            m: &m,
            track: String::new(),
            arrows: String::new(),
            nodes: String::new(),
            box_top: m.height / 2.0,
            text_shift: size * 0.35,
            stroke: &stroke,
        };

        let mut rules = String::new();
        let mut width = title.width;
        let mut top = pad + title_height;
        let mut bottom = pad + title.height;
        let room = if tight {
            js::max(80.0, options.max_width.unwrap_or(320.0) - 2.0 * pad - 4.0 * radius - 2.0 * LEAD - 1.0)
        } else {
            f64::INFINITY
        };
        for rule in &self.rules {
            let layout = measure(&rule.definition, &m, room);
            let name = shown(&rule.name);
            let baseline = top + head_height + HEAD_GAP + layout.up;
            let start = pad + 2.0 * radius;
            let left = start + LEAD;
            let end = left + layout.width + LEAD;
            pen.track.clear();
            pen.arrows.clear();
            pen.nodes.clear();
            pen.line(start, baseline, left);
            pen.line(left + layout.width, baseline, end);
            pen.place(&layout, left, baseline);
            let markers = if radius > 0.0 {
                let (cy, r) = (num(baseline), num(radius));
                text!(
                    r#"<circle class="pele-marker pele-start" cx="{}" cy="{cy}" r="{r}" fill="var(--_l)"/><circle class="pele-marker pele-end" cx="{}" cy="{cy}" r="{r}" fill="var(--_l)"/>"#,
                    num(pad + radius),
                    num(end + radius)
                )
            } else {
                String::new()
            };
            put!(
                rules,
                r#"<g class="pele-rule" data-id="{}"><text class="pele-rule-name" x="{}" y="{}" font-size="{}" font-weight="var(--_hw)" text-anchor="start">{}</text><path class="pele-edge pele-track" d="{}" fill="none" stroke="var(--_l)"{stroke}/>"#,
                esc_text(&rule.name),
                num(pad),
                num(top + head_height / 2.0 + head_size * 0.35),
                num(head_size),
                esc(&name),
                pen.track
            );
            if !pen.arrows.is_empty() {
                put!(rules, r#"<path class="pele-marker" d="{}" fill="var(--_l)"/>"#, pen.arrows);
            }
            rules += &markers;
            rules += &pen.nodes;
            rules += "</g>";
            width = js::max(js::max(width, end + 2.0 * radius - pad), m.measurer.width(&name, head_size, style::BOLD));
            bottom = baseline + layout.down;
            top = bottom + m.sep + RULE_GAP;
        }

        let total_width = (width + 2.0 * pad).ceil();
        let total_height = (bottom + pad).ceil();
        let mut content = label_svg(&title, total_width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
        if !rules.is_empty() {
            put!(
                content,
                r#"<g class="pele-rules" transform="translate(0.5,0.5)" font-size="{}" text-anchor="middle">{rules}</g>"#,
                num(size)
            );
        }
        let svg = svg_document("railroad", total_width, total_height, base, options, &self.acc, &content);
        Rendered { svg, width: total_width, height: total_height, links: Vec::new() }
    }
}
