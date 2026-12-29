use super::common::tokens::{
    ACC_DESCR, ACC_TITLE, DIRECTIVE, END, Memo, NEWLINE, Reader, SINGLE_LINE_COMMENT, STRING, TITLE, Titles, TokenType, WHITESPACE,
    YAML, literal, string_value,
};
use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::js;
use crate::svg::builder::{esc_text, label_svg, num};
use crate::svg::edges::{marker, marker_trim};
use crate::svg::root::{Accessible, svg_document};
use crate::svg::theme::{ROUNDED, series_color};
use crate::svg::title::TITLE_ATTRS;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::style;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;

pub static DIAGRAM: Diagram = Diagram { section: "cynefin", keep_comments: false, math: false, parse };

const T_KEYWORD_COLON: usize = 0;
const T_KEYWORD: usize = 1;
const T_ARROW: usize = 2;
const T_COLON: usize = 3;
const T_DOMAIN: usize = 4;
const T_ACC_DESCR: usize = 5;
const T_ACC_TITLE: usize = 6;
const T_TITLE: usize = 7;
const T_STRING: usize = 8;
const T_NEWLINE: usize = 9;

static TOKENS: [TokenType; 14] = [
    TokenType::text("cynefin-beta:"),
    TokenType::keyword("cynefin-beta"),
    TokenType::text("-->"),
    TokenType::text(":"),
    TokenType::scan("DOMAIN_NAME", domain_name),
    ACC_DESCR,
    ACC_TITLE,
    TITLE,
    STRING,
    NEWLINE,
    WHITESPACE,
    YAML,
    DIRECTIVE,
    SINGLE_LINE_COMMENT,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Domain {
    Complex,
    Complicated,
    Clear,
    Chaotic,
    Confusion,
}

const DOMAINS: [Domain; 5] = [Domain::Complex, Domain::Complicated, Domain::Clear, Domain::Chaotic, Domain::Confusion];

impl Domain {
    fn name(self) -> &'static str {
        match self {
            Domain::Complex => "complex",
            Domain::Complicated => "complicated",
            Domain::Clear => "clear",
            Domain::Chaotic => "chaotic",
            Domain::Confusion => "confusion",
        }
    }

    fn named(name: &str) -> Option<Domain> {
        DOMAINS.into_iter().find(|domain| domain.name() == name)
    }

    // [name, decision model, kind of practice]
    fn meta(self) -> [&'static str; 3] {
        match self {
            Domain::Complex => ["Complex", "Probe → Sense → Respond", "Emergent Practices"],
            Domain::Complicated => ["Complicated", "Sense → Analyse → Respond", "Good Practices"],
            Domain::Clear => ["Clear", "Sense → Categorise → Respond", "Best Practices"],
            Domain::Chaotic => ["Chaotic", "Act → Sense → Respond", "Novel Practices"],
            Domain::Confusion => ["Confusion", "", "Disorder"],
        }
    }
}

fn domain_name(src: &str, at: usize, _: &mut Memo) -> Option<usize> {
    DOMAINS.iter().find_map(|domain| literal(src, at, domain.name()))
}

struct Transition {
    from: Domain,
    to: Domain,
    label: Option<String>,
}

struct Cynefin {
    title: Option<String>,
    acc: Accessible,
    // The items of the domains the source declares, by domain. All five are drawn either way.
    items: [Option<Vec<String>>; 5],
    transitions: Vec<Transition>,
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut r = Reader::new(source.text, &TOKENS)?;
    let mut titles = Titles::default();
    let mut items: [Option<Vec<String>>; 5] = Default::default();
    let mut transitions = Vec::new();

    r.skip(T_NEWLINE);
    if r.kind() != T_KEYWORD && r.kind() != T_KEYWORD_COLON {
        return Err(r.fail("'cynefin-beta'"));
    }
    r.i += 1;
    while r.kind() != END {
        match r.kind() {
            T_NEWLINE => r.i += 1,
            T_ACC_DESCR => {
                titles.set_acc_descr(r.take());
                r.end_of_line(T_NEWLINE)?;
            }
            T_ACC_TITLE => {
                titles.set_acc_title(r.take());
                r.end_of_line(T_NEWLINE)?;
            }
            T_TITLE => {
                titles.set_title(r.take());
                r.end_of_line(T_NEWLINE)?;
            }
            T_DOMAIN => {
                let from = Domain::named(r.take());
                if r.accept(T_ARROW) {
                    let to = Domain::named(r.expect(T_DOMAIN)?);
                    let label = if r.accept(T_COLON) { Some(string_value(r.expect(T_STRING)?)) } else { None };
                    r.end_of_line(T_NEWLINE)?;
                    if let (Some(from), Some(to)) = (from, to)
                        && from != to
                    {
                        transitions.push(Transition { from, to, label: label.filter(|label| !label.is_empty()) });
                    }
                    continue;
                }
                let mut block = Vec::new();
                r.skip(T_NEWLINE);
                while r.kind() == T_STRING {
                    block.push(string_value(r.take()));
                    r.skip(T_NEWLINE);
                }
                // A later block for a domain replaces an earlier one.
                if let Some(domain) = from {
                    items[domain as usize] = Some(block);
                }
            }
            _ => return Err(r.fail("a domain, a transition, a title, or a line break")),
        }
    }
    let (title, acc) = titles.finish(source.title);
    Ok(Box::new(Cynefin { title, acc, items, transitions }))
}

// The geometry of Mermaid's Cynefin boundaries: seeded wavy lines between the domains and the
// S-shaped cliff between Clear and Chaotic. Curves are flat lists of numbers: a start point, then
// six numbers (two control points and an end point) per cubic segment.

fn to_int32(x: f64) -> u32 {
    if x.is_finite() { x.trunc().rem_euclid(4294967296.0) as u32 } else { 0 }
}

// mulberry32, one step.
fn seeded_random(seed: f64) -> f64 {
    let mut t = to_int32(seed + f64::from(0x6d2b79f5u32));
    t = (t ^ (t >> 15)).wrapping_mul(t | 1);
    t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
    f64::from(t ^ (t >> 14)) / 4294967296.0
}

fn hash_string(text: &str) -> f64 {
    let hash = text.encode_utf16().fold(0i32, |hash, c| (hash << 5).wrapping_sub(hash).wrapping_add(i32::from(c)));
    f64::from(hash)
}

// A configured seed other than zero wins; otherwise the seed comes from the diagram's id.
fn resolve_seed(configured: f64, id: &str) -> f64 {
    if configured.is_finite() && configured != 0.0 { configured } else { hash_string(id) }
}

struct Wave {
    vertical: bool,
    // Multipliers Mermaid uses to vary the seed per point and per control point.
    point_step: f64,
    control_step: f64,
    control_shift: f64,
    pin_start: bool,
    pin_end: bool,
}

const SEGMENTS: usize = 4;

// A wavy line along one axis from `from` to `to`, centered on `center` in the other axis.
// Points jitter by up to the amplitude; a pinned end stays on the center line.
fn wave(from: f64, to: f64, center: f64, seed: f64, amplitude: f64, o: &Wave) -> Vec<f64> {
    let step = (to - from) / SEGMENTS as f64;
    let mut along = Vec::new();
    let mut across = Vec::new();
    for i in 0..=SEGMENTS {
        let pinned = (i == 0 && o.pin_start) || (i == SEGMENTS && o.pin_end);
        along.push(from + i as f64 * step);
        across.push(if pinned { center } else { center + seeded_random(seed + i as f64 * o.point_step) * amplitude * 2.0 - amplitude });
    }
    let mut out = if o.vertical { vec![across[0], along[0]] } else { vec![along[0], across[0]] };
    for i in 0..SEGMENTS {
        let mid = (along[i] + along[i + 1]) / 2.0;
        let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
        let offset = amplitude * 1.5 * sign * seeded_random(seed + i as f64 * o.control_step + o.control_shift);
        if o.vertical {
            out.extend([across[i] + offset, mid, across[i + 1] - offset, mid, across[i + 1], along[i + 1]]);
        } else {
            out.extend([mid, across[i] + offset, mid, across[i + 1] - offset, along[i + 1], across[i + 1]]);
        }
    }
    out
}

// The cliff: a steep S from (cx, top) down to (cx, bottom).
fn cliff(cx: f64, top: f64, bottom: f64, amplitude: f64) -> Vec<f64> {
    let h = bottom - top;
    vec![
        cx,
        top,
        cx + amplitude,
        top + h * 0.2,
        cx - amplitude * 1.5,
        top + h * 0.55,
        cx + amplitude * 0.5,
        top + h * 0.75,
        cx - amplitude,
        top + h * 0.85,
        cx + amplitude * 0.3,
        top + h * 0.95,
        cx,
        bottom,
    ]
}

// Path commands that continue from the curve's start point to its end.
fn forward(curve: &[f64]) -> String {
    let mut d = String::new();
    for [x1, y1, x2, y2, x, y] in curve[2..].as_chunks::<6>().0 {
        put!(d, "C{},{} {},{} {},{}", num(*x1), num(*y1), num(*x2), num(*y2), num(*x), num(*y));
    }
    d
}

// Path commands that continue from the curve's end point back to its start.
fn backward(curve: &[f64]) -> String {
    let mut d = String::new();
    for i in (2..curve.len().saturating_sub(5)).rev().step_by(6) {
        put!(
            d,
            "C{},{} {},{} {},{}",
            num(curve[i + 2]),
            num(curve[i + 3]),
            num(curve[i]),
            num(curve[i + 1]),
            num(curve[i - 2]),
            num(curve[i - 1])
        );
    }
    d
}

fn curve_path(curve: &[f64]) -> String {
    text!("M{},{}{}", num(curve[0]), num(curve[1]), forward(curve))
}

fn ellipse_path(cx: f64, cy: f64, rx: f64, ry: f64) -> String {
    let r = text!("{},{}", num(rx), num(ry));
    let (left, right, cy) = (num(cx - rx), num(cx + rx), num(cy));
    text!("M{left},{cy}A{r} 0 1,1 {right},{cy}A{r} 0 1,1 {left},{cy}Z")
}

// [domain, column, row, series color]
const QUADRANTS: [(Domain, f64, f64, usize); 4] =
    [(Domain::Complex, 0.0, 0.0, 0), (Domain::Complicated, 1.0, 0.0, 1), (Domain::Chaotic, 0.0, 1.0, 3), (Domain::Clear, 1.0, 1.0, 2)];
const CONFUSION_COLOR: usize = 4;

const MAX_CONFUSION_ITEMS: usize = 3;
const ITEM_MAX_WIDTH: f64 = 200.0;
const ITEM_PAD_X: f64 = 10.0;
const ITEM_PAD_Y: f64 = 4.0;
const ITEM_GAP: f64 = 6.0;
const HEAD_GAP: f64 = 10.0;
const MARGIN: f64 = 20.0;
const CLEARANCE: f64 = 10.0;

struct Badge {
    text: String,
    label: Label,
    w: f64,
    h: f64,
    overflow: bool,
}

struct Block {
    name: Domain,
    title: Label,
    subtitles: Vec<Label>,
    badges: Vec<Badge>,
    w: f64,
    h: f64,
    cx: f64,
    cy: f64,
}

fn setting(config: Option<&Config>, key: &str, fallback: f64, min: f64, max: f64) -> f64 {
    config.and_then(|c| c.number(key)).filter(|&value| value >= min && value <= max).unwrap_or(fallback)
}

impl Model for Cynefin {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        let size = options.font_size.unwrap_or(16.0);
        let small = js::round(size * 0.8125);
        let item_size = js::round(size * 0.875);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);
        let icons = options.icons.as_ref();
        let config = config.object("cynefin");
        let show_descriptions = config.and_then(|c| c.bool("showDomainDescriptions")) != Some(false);
        let amplitude = setting(config, "boundaryAmplitude", 8.0, 0.0, 50.0);
        let seed = resolve_seed(setting(config, "seed", 0.0, -1e15, 1e15), options.id_prefix.as_deref().unwrap_or("pele"));
        let item_line = js::round(item_size * 1.5);

        let badge = |text: String, overflow: bool| {
            let label = layout_label(&text, false, measurer, item_size, ITEM_MAX_WIDTH, 0);
            let (w, h) = (label.width + 2.0 * ITEM_PAD_X, js::max(label.height, item_line) + 2.0 * ITEM_PAD_Y);
            Badge { text, label, w, h, overflow }
        };

        let block = |name: Domain| {
            let meta = name.meta();
            let title = layout_label(meta[0], false, measurer, size, 4000.0, style::BOLD);
            let mut subtitles = Vec::new();
            if show_descriptions {
                for text in [meta[1], meta[2]] {
                    if !text.is_empty() {
                        subtitles.push(layout_label(text, false, measurer, small, 4000.0, style::ITALIC));
                    }
                }
            }
            let items = self.items[name as usize].as_deref().unwrap_or_default();
            let shown = if name == Domain::Confusion { items.len().min(MAX_CONFUSION_ITEMS) } else { items.len() };
            let mut badges: Vec<Badge> = items[..shown].iter().map(|item| badge(item.clone(), false)).collect();
            if shown < items.len() {
                badges.push(badge(text!("+{} more", items.len() - shown), true));
            }
            let mut w = title.width;
            let mut h = title.height;
            for s in &subtitles {
                w = js::max(w, s.width);
                h += s.height;
            }
            if !badges.is_empty() {
                h += HEAD_GAP - ITEM_GAP;
            }
            for b in &badges {
                w = js::max(w, b.w);
                h += ITEM_GAP + b.h;
            }
            Block { name, title, subtitles, badges, w, h, cx: 0.0, cy: 0.0 }
        };

        let mut quadrants: Vec<Block> = QUADRANTS.iter().map(|&(name, ..)| block(name)).collect();
        let mut confusion = block(Domain::Confusion);
        let rx = js::max(88.0, confusion.w * 0.71 + 8.0);
        let ry = js::max(64.0, confusion.h * 0.71 + 6.0);

        let mut quad_w = setting(config, "width", 640.0, 100.0, 10000.0) / 2.0;
        let mut quad_h = setting(config, "height", 440.0, 100.0, 10000.0) / 2.0;
        for b in &quadrants {
            quad_w = js::max(quad_w, b.w + 2.0 * MARGIN);
            quad_h = js::max(quad_h, b.h + 2.0 * MARGIN);
        }
        // A block sits in the middle of its quadrant, so its inner corner must stay clear of the ellipse.
        for b in &quadrants {
            let dx = (quad_w - b.w) / 2.0;
            let dy = (quad_h - b.h) / 2.0;
            let (ex, ey) = (dx / (rx + CLEARANCE), dy / (ry + CLEARANCE));
            if ex * ex + ey * ey >= 1.0 {
                continue;
            }
            let wider = b.w + 2.0 * (rx + CLEARANCE);
            let taller = b.h + 2.0 * (ry + CLEARANCE);
            if wider * quad_h <= quad_w * taller {
                quad_w = js::max(quad_w, wider);
            } else {
                quad_h = js::max(quad_h, taller);
            }
        }

        let title = layout_label(self.title.as_deref().unwrap_or_default(), false, measurer, size, 4000.0, style::BOLD);
        let title_height = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };
        let width = 2.0 * quad_w;
        let height = 2.0 * quad_h;
        let x0 = pad;
        let y0 = pad + title_height;
        let cx = x0 + quad_w;
        let cy = y0 + quad_h;
        let right = x0 + width;
        let bottom = y0 + height;

        let fold_wave = Wave { vertical: true, point_step: 17.0, control_step: 31.0, control_shift: 7.0, pin_start: false, pin_end: true };
        let horizon = |pin_start: bool| Wave { vertical: false, point_step: 23.0, control_step: 37.0, control_shift: 11.0, pin_start, pin_end: !pin_start };
        let fold = wave(y0, cy, cx, seed, amplitude, &fold_wave);
        let west = wave(x0, cx, cy, seed + 100.0, amplitude, &horizon(false));
        let east = wave(cx, right, cy, seed + 200.0, amplitude, &horizon(true));
        let drop = cliff(cx, cy, bottom, width * 0.03);
        let at = |curve: &[f64], end: bool| {
            let k = if end { curve.len() - 2 } else { 0 };
            text!("{},{}", num(curve[k]), num(curve[k + 1]))
        };

        let region = |name: Domain| match name {
            Domain::Complex => text!("M{},{}L{}{}{}Z", num(x0), num(y0), at(&fold, false), forward(&fold), backward(&west)),
            Domain::Complicated => {
                text!("M{}L{},{}L{}{}{}Z", at(&fold, false), num(right), num(y0), at(&east, true), backward(&east), backward(&fold))
            }
            Domain::Chaotic => text!("M{}{}{}L{},{}Z", at(&west, false), forward(&west), forward(&drop), num(x0), num(bottom)),
            _ => text!("M{}{}L{},{}L{}{}Z", at(&east, false), forward(&east), num(right), num(bottom), at(&drop, true), backward(&drop)),
        };

        let mut fills = String::new();
        for &(name, _, _, color) in &QUADRANTS {
            put!(
                fills,
                r#"<path class="pele-cynefin-region" data-id="{}" d="{}" fill="{}" fill-opacity="0.14"/>"#,
                name.name(),
                region(name),
                series_color(color)
            );
        }
        let boundaries = text!(
            r#"<g class="pele-cynefin-boundaries" fill="none" stroke="var(--_b)" stroke-dasharray="6 3"><path d="{}"/><path d="{}"/><path d="{}"/><path class="pele-cynefin-cliff" d="{}" stroke="var(--_l)" stroke-width="2" stroke-dasharray="none" stroke-linecap="round"/></g>"#,
            curve_path(&fold),
            curve_path(&west),
            curve_path(&east),
            curve_path(&drop)
        );
        let oval = ellipse_path(cx, cy, rx, ry);
        let ellipse = text!(
            r#"<path d="{oval}" fill="var(--_bg)"/><path class="pele-cynefin-region" data-id="confusion" d="{oval}" fill="{}" fill-opacity="0.18" stroke="var(--_b)" stroke-dasharray="4 2"/>"#,
            series_color(CONFUSION_COLOR)
        );

        let draw_block = |b: &Block| {
            let mut y = b.cy - b.h / 2.0;
            let mut out = label_svg(&b.title, b.cx, y + b.title.height / 2.0, r#" class="pele-label" font-weight="var(--_hw)""#, None);
            y += b.title.height;
            let subtitle = text!(r#" class="pele-cynefin-subtitle" font-size="{}" font-style="italic" fill="var(--_m)""#, js::string(small));
            for s in &b.subtitles {
                out += &label_svg(s, b.cx, y + s.height / 2.0, &subtitle, None);
                y += s.height;
            }
            y += HEAD_GAP - ITEM_GAP;
            for item in &b.badges {
                y += ITEM_GAP;
                let (class, id, dash, fill) = if item.overflow {
                    (" pele-cynefin-overflow", String::new(), r#" stroke-dasharray="3 2""#, r#" fill="var(--_m)""#)
                } else {
                    ("", text!(r#" data-id="{}""#, esc_text(&item.text)), "", "")
                };
                put!(
                    out,
                    r#"<g class="pele-node{class}"{id}><rect x="{}" y="{}" width="{}" height="{}" fill="var(--_bg)" stroke="var(--_b)"{dash}{ROUNDED}/>{}</g>"#,
                    num(b.cx - item.w / 2.0),
                    num(y),
                    num(item.w),
                    num(item.h),
                    label_svg(&item.label, b.cx, y + item.h / 2.0, &text!(r#" class="pele-label" font-size="{}"{fill}"#, js::string(item_size)), icons)
                );
                y += item.h;
            }
            text!(r#"<g class="pele-cynefin-domain" data-id="{}">{out}</g>"#, b.name.name())
        };

        let mut domains = String::new();
        for (b, &(_, col, row, _)) in quadrants.iter_mut().zip(&QUADRANTS) {
            b.cx = x0 + quad_w * (col + 0.5);
            b.cy = y0 + quad_h * (row + 0.5);
            domains += &draw_block(b);
        }
        confusion.cx = cx;
        confusion.cy = cy;
        domains += &draw_block(&confusion);
        let block_of = |name: Domain| if name == Domain::Confusion { &confusion } else { &quadrants[QUADRANTS.iter().position(|q| q.0 == name).unwrap_or(0)] };

        let inside = |b: &Block, (x, y): (f64, f64)| {
            if b.name == Domain::Confusion {
                let (ex, ey) = ((x - cx) / (rx + 4.0), (y - cy) / (ry + 4.0));
                ex * ex + ey * ey <= 1.0
            } else {
                (x - b.cx).abs() <= b.w / 2.0 + 8.0 && (y - b.cy).abs() <= b.h / 2.0 + 8.0
            }
        };

        let mut edges = String::new();
        let mut seen: Vec<((&str, &str), usize)> = Vec::new();
        for transition in &self.transitions {
            let (from, to) = (block_of(transition.from), block_of(transition.to));
            let (a, b) = (transition.from.name(), transition.to.name());
            let key = if a < b { (a, b) } else { (b, a) };
            let repeat = match seen.iter_mut().find(|(k, _)| *k == key) {
                Some((_, count)) => {
                    *count += 1;
                    *count - 1
                }
                None => {
                    seen.push((key, 1));
                    0
                }
            };

            let dx = to.cx - from.cx;
            let dy = to.cy - from.cy;
            let len = js::hypot(dx, dy);
            let len = if len == 0.0 || len.is_nan() { 1.0 } else { len };
            let mx = (from.cx + to.cx) / 2.0;
            let my = (from.cy + to.cy) / 2.0;
            // Curves bow away from the middle of the diagram, which keeps them off the ellipse.
            let outward = if -dy * (mx - cx) + dx * (my - cy) >= 0.0 { 1.0 } else { -1.0 };
            let nx = (-dy / len) * outward;
            let ny = (dx / len) * outward;
            // A diagonal runs through the middle, so it bows far enough to pass the ellipse.
            let diagonal = from.name != Domain::Confusion && to.name != Domain::Confusion && dx.abs() > 1.0 && dy.abs() > 1.0;
            let bow = (if diagonal { 2.0 * (js::hypot(rx * nx, ry * ny) + 16.0) } else { len * 0.15 }) + repeat as f64 * 56.0;
            let px = mx + nx * bow;
            let py = my + ny * bow;
            let point = |t: f64| {
                let u = 1.0 - t;
                (u * u * from.cx + 2.0 * u * t * px + t * t * to.cx, u * u * from.cy + 2.0 * u * t * py + t * t * to.cy)
            };
            let crossing = |b: &Block, mut lo: f64, mut hi: f64, leaving: bool| {
                for _ in 0..16 {
                    let mid = (lo + hi) / 2.0;
                    if inside(b, point(mid)) == leaving {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                (lo + hi) / 2.0
            };
            const STEPS: usize = 48;
            let step = |i: usize| i as f64 / STEPS as f64;
            let mut i = 1;
            while i <= STEPS && inside(from, point(step(i))) {
                i += 1;
            }
            if i > STEPS {
                continue;
            }
            let t0 = crossing(from, step(i - 1), step(i), true);
            while i <= STEPS && !inside(to, point(step(i))) {
                i += 1;
            }
            let t1 = if i > STEPS { 1.0 } else { crossing(to, step(i - 1), step(i), false) };

            let (sx, sy) = point(t0);
            let (mut ex, mut ey) = point(t1);
            let blossom = |a: f64, b: f64, c: f64| (1.0 - t0) * (1.0 - t1) * a + ((1.0 - t0) * t1 + t0 * (1.0 - t1)) * b + t0 * t1 * c;
            let qx = blossom(from.cx, px, to.cx);
            let qy = blossom(from.cy, py, to.cy);
            let el = js::hypot(ex - qx, ey - qy);
            let el = if el == 0.0 || el.is_nan() { 1.0 } else { el };
            let ux = (ex - qx) / el;
            let uy = (ey - qy) / el;
            let head = marker("arrow_point", (ex, ey), (ux, uy), "var(--_l)", "none");
            ex -= ux * marker_trim("arrow_point");
            ey -= uy * marker_trim("arrow_point");

            let mut text = String::new();
            if let Some(label) = &transition.label {
                let label = layout_label(label, false, measurer, small, ITEM_MAX_WIDTH, 0);
                let (lx, ly) = point((t0 + t1) / 2.0);
                let away = (nx.abs() * label.width) / 2.0 + (ny.abs() * label.height) / 2.0 + 6.0;
                let half = label.width / 2.0 + 4.0;
                let tx = js::min(js::max(lx + nx * away, x0 + half), js::max(right - half, x0 + half));
                text = label_svg(&label, tx, ly + ny * away, &text!(r#" class="pele-edge-label" font-size="{}""#, js::string(small)), icons);
            }
            put!(
                edges,
                r#"<g class="pele-edge" data-id="{a}-{b}"><path d="M{},{}Q{},{} {},{}" fill="none" stroke="var(--_l)"/>{head}{text}</g>"#,
                num(sx),
                num(sy),
                num(qx),
                num(qy),
                num(ex),
                num(ey)
            );
        }

        let total_width = (js::max(width, title.width) + 2.0 * pad).ceil();
        let total_height = (height + title_height + 2.0 * pad).ceil();
        let mut content = label_svg(&title, x0 + width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
        put!(content, r#"<g class="pele-cynefin-regions">{fills}</g>{boundaries}{ellipse}{domains}"#);
        if !edges.is_empty() {
            put!(content, r#"<g class="pele-edges">{edges}</g>"#);
        }
        let svg = svg_document("cynefin", total_width, total_height, size, options, &self.acc, &content);
        Ok(Rendered { svg, width: total_width, height: total_height, links: Vec::new() })
    }
}
