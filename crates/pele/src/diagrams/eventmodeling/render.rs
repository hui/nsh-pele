use super::model::{EventModel, Kind};
use crate::diagrams::common::fit_width::turn_to_fit;
use crate::diagrams::common::literal_label::{break_label, left_label_svg, literal_label};
use crate::error::Result;
use crate::js;
use crate::svg::builder::{esc, esc_text, label_svg, num};
use crate::svg::edges::{marker, marker_trim};
use crate::svg::root::svg_document;
use crate::svg::theme::{FONT_MONO, ROUNDED, series_color};
use crate::svg::title::TITLE_ATTRS;
use crate::text::entities::decode_entities;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::{TextMeasurer, style};
use crate::types::{RenderOptions, Rendered};

// Series slot for each kind of entity. A UI has none and is drawn plain.
fn series(kind: Kind) -> Option<usize> {
    match kind {
        Kind::Command => Some(0),
        Kind::Event => Some(1),
        Kind::ReadModel => Some(2),
        Kind::Processor => Some(6),
        Kind::Ui => None,
    }
}

const BOX_PAD_X: f64 = 12.0;
const BOX_PAD_Y: f64 = 10.0;
const BOX_MIN_WIDTH: f64 = 96.0;
const BOX_GAP: f64 = 16.0;
const STAGGER: f64 = 80.0;
const LANE_PAD: f64 = 12.0;
const LANE_GAP: f64 = 8.0;
const DATA_COLUMNS: usize = 48;
const NOTE_COLUMNS: usize = 80;
const CARD_GAP: f64 = 8.0;

struct Placed {
    name: Label,
    data: Vec<String>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

struct Band {
    label: Label,
    right: f64,
    y: f64,
    h: f64,
}

// Splits text into lines of at most `columns` characters, keeping its own line breaks.
fn hard_wrap(text: &str, columns: usize) -> Vec<String> {
    let mut out = Vec::new();
    for line in decode_entities(text).split('\n') {
        let chars: Vec<char> = line.chars().collect();
        if js::len16(line) <= columns || chars.len() <= columns {
            out.push(line.to_string());
            continue;
        }
        out.extend(chars.chunks(columns).map(|chunk| chunk.iter().collect::<String>()));
    }
    out
}

fn lines<S: AsRef<str>>(rows: &[S], x: f64, y: f64, step: f64, attrs: &str) -> String {
    let mut body = String::new();
    for (i, row) in rows.iter().enumerate() {
        let row = row.as_ref();
        if !row.is_empty() {
            put!(body, r#"<tspan x="{}" y="{}">{}</tspan>"#, num(x), num(y + i as f64 * step), esc(row));
        }
    }
    if body.is_empty() { body } else { text!(r#"<text{attrs} xml:space="preserve">{body}</text>"#) }
}

fn widest<S: AsRef<str>>(measurer: &dyn TextMeasurer, rows: &[S], size: f64, style: u32) -> f64 {
    rows.iter().fold(0.0, |width, row| js::max(width, measurer.width(row.as_ref(), size, style)))
}

fn edge(model: &EventModel, source: usize, target: usize, d: &str, head: &str) -> String {
    text!(
        r#"<g class="pele-edge" data-id="{}-{}"><path d="{d}" fill="none" stroke="var(--_l)"/>{head}</g>"#,
        esc_text(&model.boxes[source].id),
        esc_text(&model.boxes[target].id)
    )
}

fn gwt_rows(given: &[String], when: &[String], then: &[String]) -> Vec<String> {
    let mut rows = vec![text!("Given  {}", given.join(", "))];
    if !when.is_empty() {
        rows.push(text!("When  {}", when.join(", ")));
    }
    rows.push(text!("Then  {}", then.join(", ")));
    rows
}

pub fn render_event_model(model: &EventModel, options: &RenderOptions) -> Result<Rendered> {
    turn_to_fit(options, |down| Ok(if down { vertical_event_model(model, options) } else { draw(model, options) }))
}

fn draw(model: &EventModel, options: &RenderOptions) -> Rendered {
    let size = options.font_size.unwrap_or(16.0);
    let name_size = js::round(size * 0.875);
    let small = js::round(size * 0.8125);
    let mono = js::round(size * 0.75);
    let mono_step = js::round(mono * 1.4);
    let small_step = js::round(small * 1.5);
    let measurer = options.measurer();
    let measurer = &*measurer;
    let pad = options.padding.unwrap_or(8.0);

    let mut label_column: f64 = 0.0;
    let mut bands: Vec<Band> = Vec::new();
    for lane in &model.lanes {
        let label = layout_label(&lane.label, false, measurer, small, 4000.0, style::BOLD);
        label_column = js::max(label_column, label.width);
        bands.push(Band { label, right: f64::NEG_INFINITY, y: 0.0, h: 0.0 });
    }
    label_column += 2.0 * LANE_PAD;

    // Time runs left to right. A frame in a new lane starts under the end of the one before it,
    // so the arrow between them can drop straight down; a frame in the same lane follows on.
    let mut placed: Vec<Placed> = Vec::new();
    for (index, b) in model.boxes.iter().enumerate() {
        let name = layout_label(&b.name, false, measurer, name_size, 4000.0, style::BOLD);
        let data = if b.data.is_empty() { Vec::new() } else { hard_wrap(&b.data, DATA_COLUMNS) };
        let w = js::max(BOX_MIN_WIDTH, js::max(name.width, widest(measurer, &data, mono, style::MONO)) + 2.0 * BOX_PAD_X);
        let h = 2.0 * BOX_PAD_Y + name.height + if data.is_empty() { 0.0 } else { 6.0 + data.len() as f64 * mono_step };
        let band = &bands[b.lane];
        let x = match placed.last() {
            Some(previous) => {
                let stagger = previous.x + js::max(previous.w / 2.0, previous.w - STAGGER);
                if model.boxes[index - 1].lane == b.lane { band.right + BOX_GAP } else { js::max(stagger, band.right + BOX_GAP) }
            }
            None => 0.0,
        };
        let band = &mut bands[b.lane];
        band.right = x + w;
        band.h = js::max(band.h, h);
        placed.push(Placed { name, data, x, y: 0.0, w, h });
    }

    let content_right = placed.iter().fold(0.0, |right, item| js::max(right, item.x + item.w));
    let lane_width = label_column + content_right + LANE_PAD;

    let title = layout_label(model.title.as_deref().unwrap_or_default(), false, measurer, size, 4000.0, style::BOLD);
    let title_height = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };
    let left = pad;
    let top = pad + title_height;

    let mut y = top;
    let mut lanes = String::new();
    for (band, lane) in bands.iter_mut().zip(&model.lanes) {
        band.y = y;
        band.h += 2.0 * LANE_PAD;
        put!(
            lanes,
            r#"<g class="pele-cluster pele-em-lane" data-id="{}"><rect x="{}" y="{}" width="{}" height="{}" fill="var(--_s)"{ROUNDED}/>{}</g>"#,
            esc_text(&lane.label),
            num(left),
            num(y),
            num(lane_width),
            num(band.h),
            label_svg(
                &band.label,
                left + LANE_PAD + band.label.width / 2.0,
                y + band.h / 2.0,
                &text!(r#" class="pele-cluster-label" font-size="{}" font-weight="var(--_hw)" fill="var(--_m)""#, js::string(small)),
                None
            )
        );
        y += band.h + LANE_GAP;
    }
    let mut bottom = if bands.is_empty() { top } else { y - LANE_GAP };

    let mut nodes = String::new();
    for (item, b) in placed.iter_mut().zip(&model.boxes) {
        let band = &bands[b.lane];
        item.x += left + label_column;
        item.y = band.y + (band.h - item.h) / 2.0;
        let frame = text!(r#"x="{}" y="{}" width="{}" height="{}""#, num(item.x), num(item.y), num(item.w), num(item.h));
        let shape = match series(b.kind) {
            None => text!(r#"<rect {frame} fill="var(--_bg)" stroke="var(--_b)"{ROUNDED}/>"#),
            Some(series) => {
                let color = series_color(series);
                text!(
                    r#"<rect {frame} fill="var(--_bg)"{ROUNDED}/><rect {frame} fill="{color}" fill-opacity="0.22" stroke="{color}"{ROUNDED}/>"#
                )
            }
        };
        let name_y = item.y + BOX_PAD_Y + item.name.height / 2.0;
        let text = label_svg(
            &item.name,
            item.x + item.w / 2.0,
            name_y,
            &text!(r#" class="pele-label" font-size="{}" font-weight="var(--_hw)""#, js::string(name_size)),
            None,
        ) + &lines(
            &item.data,
            item.x + BOX_PAD_X,
            item.y + BOX_PAD_Y + item.name.height + 6.0 + mono_step / 2.0 + mono * 0.35,
            mono_step,
            &text!(r#" class="pele-em-data" font-family="{FONT_MONO}" font-size="{}""#, js::string(mono)),
        );
        put!(
            nodes,
            r#"<g class="pele-node pele-em-{}{}" data-id="{}">{shape}{text}</g>"#,
            b.kind.class(),
            if b.reset { " pele-em-reset" } else { "" },
            esc_text(&b.id)
        );
    }

    let mut edges = String::new();
    let trim = marker_trim("arrow_point");
    for &(source, target) in &model.relations {
        if source == target {
            continue;
        }
        let (s, t) = (&placed[source], &placed[target]);
        let (d, head);
        if model.boxes[source].lane == model.boxes[target].lane {
            // Along the lane, from the side of one box to the side of the other.
            let forward = t.x >= s.x;
            let sx = if forward { s.x + s.w } else { s.x };
            let tx = if forward { t.x } else { t.x + t.w };
            let sy = s.y + s.h / 2.0;
            let ty = t.y + t.h / 2.0;
            let dir = if tx >= sx { 1.0 } else { -1.0 };
            d = text!("M{},{}L{},{}", num(sx), num(sy), num(tx - dir * trim), num(ty));
            head = marker("arrow_point", (tx, ty), (dir, 0.0), "var(--_l)", "none");
        } else {
            // Between lanes, straight down or up where the boxes overlap, else in an S.
            let down = t.y > s.y;
            let from = js::max(s.x, t.x);
            let to = js::min(s.x + s.w, t.x + t.w);
            let inset = |w: f64| js::min(24.0, w / 4.0);
            let overlap = to - from >= 16.0;
            let sx = if overlap {
                (from + to) / 2.0
            } else if t.x > s.x {
                s.x + s.w - inset(s.w)
            } else {
                s.x + inset(s.w)
            };
            let tx = if overlap {
                sx
            } else if t.x > s.x {
                t.x + inset(t.w)
            } else {
                t.x + t.w - inset(t.w)
            };
            let sy = if down { s.y + s.h } else { s.y };
            let ty = if down { t.y } else { t.y + t.h };
            let dir = if down { 1.0 } else { -1.0 };
            let end = ty - dir * trim;
            let mid = (sy + end) / 2.0;
            d = if sx == tx {
                text!("M{},{}V{}", num(sx), num(sy), num(end))
            } else {
                text!("M{},{}C{},{} {},{} {},{}", num(sx), num(sy), num(sx), num(mid), num(tx), num(mid), num(tx), num(end))
            };
            head = marker("arrow_point", (tx, ty), (0.0, dir), "var(--_l)", "none");
        }
        edges += &edge(model, source, target, &d, &head);
    }

    // Notes and given/when/then specifications, listed under the lanes with the frame they belong to.
    let name_of = |frame: &str| model.boxes.iter().rev().find(|b| b.id == frame).map(|b| &b.name);
    let mut cards = String::new();
    let mut cards_right: f64 = 0.0;
    let small_text = js::string(small);
    let mut card = |kind: &str, heading: &str, frame: &str, rows: &[String]| {
        let named = name_of(frame).map_or(String::new(), |name| text!(" {name}"));
        let head = layout_label(&text!("{heading} · {frame}{named}"), false, measurer, small, 4000.0, style::BOLD);
        let w = js::max(head.width, widest(measurer, rows, small, 0)) + 2.0 * BOX_PAD_X;
        let h = 2.0 * BOX_PAD_Y + head.height + rows.len() as f64 * small_step;
        let cy = bottom + if cards.is_empty() && bands.is_empty() { 0.0 } else { CARD_GAP };
        put!(
            cards,
            r#"<g class="pele-em-{kind}" data-id="{}"><rect x="{}" y="{}" width="{}" height="{}" fill="var(--_bg)" stroke="var(--_b)"{ROUNDED}/>{}{}</g>"#,
            esc_text(frame),
            num(left),
            num(cy),
            num(w),
            num(h),
            label_svg(
                &head,
                left + BOX_PAD_X + head.width / 2.0,
                cy + BOX_PAD_Y + head.height / 2.0,
                &text!(r#" font-size="{small_text}" font-weight="var(--_hw)""#),
                None
            ),
            lines(
                rows,
                left + BOX_PAD_X,
                cy + BOX_PAD_Y + head.height + small_step / 2.0 + small * 0.35,
                small_step,
                &text!(r#" font-size="{small_text}""#)
            )
        );
        bottom = cy + h;
        cards_right = js::max(cards_right, w);
    };
    for (frame, text) in &model.notes {
        card("note", "Note", frame, &hard_wrap(text, NOTE_COLUMNS));
    }
    for spec in &model.specifications {
        let rows: Vec<String> = gwt_rows(&spec.given, &spec.when, &spec.then).iter().flat_map(|row| hard_wrap(row, NOTE_COLUMNS)).collect();
        card("specification", "Given / When / Then", &spec.frame, &rows);
    }

    let width = js::max(js::max(if bands.is_empty() { 0.0 } else { lane_width }, cards_right), title.width);
    let total_width = (width + 2.0 * pad).ceil();
    let total_height = (bottom + pad).ceil();
    let content = label_svg(&title, total_width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None) + &lanes + &edges + &nodes + &cards;
    let svg = svg_document("eventmodeling", total_width, total_height, size, options, &model.acc, &content);
    Rendered { svg, width: total_width, height: total_height, links: Vec::new() }
}

const RAIL_GAP: f64 = 8.0;
const CARD_MIN: f64 = 120.0;
const ARROW_ROOM: f64 = 20.0;

struct Card {
    y: f64,
    h: f64,
    w: f64,
    lane: f64,
}

fn vertical_event_model(model: &EventModel, options: &RenderOptions) -> Rendered {
    let size = options.font_size.unwrap_or(16.0);
    let small = js::round(size * 0.875);
    let mono = js::round(size * 0.75);
    let pad = options.padding.unwrap_or(8.0);
    let measurer = options.measurer();
    let measurer = &*measurer;
    let room = js::max(160.0, options.max_width.unwrap_or(320.0) - 2.0 * pad);
    let boxes = &model.boxes;
    // A relation that skips a card runs down a rail beside the cards. Relations into one card
    // share a rail; others whose runs overlap take the next rail out, so that no two follow the
    // same line.
    let mut runs: Vec<(usize, [usize; 2])> = Vec::new();
    // A relation between neighbouring cards passes the lower card's lane heading.
    let mut passed = vec![false; boxes.len()];
    for &(s, t) in &model.relations {
        if s == t {
            continue;
        }
        if s.abs_diff(t) < 2 {
            passed[s.max(t)] = true;
            continue;
        }
        match runs.iter_mut().find(|(target, _)| *target == t) {
            Some((_, run)) => {
                run[0] = run[0].min(s);
                run[1] = run[1].max(s);
            }
            None => runs.push((t, [s.min(t), s.max(t)])),
        }
    }
    runs.sort_by_key(|(_, run)| run[0]);
    let mut rail_of: Vec<Option<usize>> = vec![None; boxes.len()];
    let mut rail_ends: Vec<usize> = Vec::new();
    for &(target, [from, to]) in &runs {
        let rail = rail_ends.iter().position(|&end| end < from).unwrap_or(rail_ends.len());
        if rail == rail_ends.len() {
            rail_ends.push(to);
        } else {
            rail_ends[rail] = to;
        }
        rail_of[target] = Some(rail);
    }
    let gutter = 24.0 + RAIL_GAP * rail_ends.len().saturating_sub(1) as f64;
    // Rails are never shared to save room: past what the width allows, the drawing is wider.
    let card_width = js::max(CARD_MIN, room - gutter);
    let text_room = card_width - 2.0 * BOX_PAD_X;
    let title = layout_label(model.title.as_deref().unwrap_or_default(), false, measurer, size, room, style::BOLD);
    let mut y = pad + if title.height != 0.0 && !title.height.is_nan() { title.height + 12.0 } else { 0.0 };
    let mut bottom = pad + title.height;
    let mut width = js::max(title.width, card_width + gutter);
    let mut nodes = String::new();
    let mut edges = String::new();
    let mut cards = String::new();
    let mut placed: Vec<Card> = Vec::new();
    let text = |raw: &str, size: f64, style: u32| literal_label(&decode_entities(raw), measurer, size, text_room, style);
    let plain = |label: &Label| -> Vec<String> { label.lines.iter().map(|line| line.iter().map(|span| span.text.as_str()).collect()).collect() };
    let small_text = js::string(small);
    let mono_text = js::string(mono);
    for (index, b) in boxes.iter().enumerate() {
        let lane_room = if passed[index] { text_room - ARROW_ROOM } else { text_room };
        let lane_label = &model.lanes[b.lane].label;
        let lane = break_label(layout_label(lane_label, false, measurer, small, lane_room, style::BOLD), measurer, lane_room);
        let name = layout_label(&b.name, false, measurer, small, text_room - 36.0, style::BOLD);
        let data = if b.data.is_empty() { None } else { Some(text(&b.data, mono, style::MONO)) };
        let w = js::max(
            js::max(js::max(card_width, lane.width + 2.0 * BOX_PAD_X), name.width + 2.0 * BOX_PAD_X + 36.0),
            data.as_ref().map_or(0.0, |data| data.width) + 2.0 * BOX_PAD_X,
        );
        let head_h = lane.height + 12.0;
        let h = 2.0 * BOX_PAD_Y + name.height + data.as_ref().map_or(0.0, |data| data.height + 6.0);
        let cy = y + head_h;
        let frame = text!(r#"x="{}" y="{}" width="{}" height="{}""#, num(pad), num(cy), num(w), num(h));
        put!(
            nodes,
            r#"<g class="pele-cluster pele-em-lane" data-id="{}">{}<g class="pele-node pele-em-{}{}" data-id="{}"><rect {frame} fill="var(--_bg)" stroke="var(--_b)"{ROUNDED}/>"#,
            esc_text(lane_label),
            left_label_svg(
                &lane,
                pad + BOX_PAD_X,
                y,
                &text!(r#" class="pele-cluster-label" font-size="{small_text}" font-weight="var(--_hw)" fill="var(--_m)""#)
            ),
            b.kind.class(),
            if b.reset { " pele-em-reset" } else { "" },
            esc_text(&b.id)
        );
        if let Some(series) = series(b.kind) {
            let color = series_color(series);
            put!(nodes, r#"<rect {frame} fill="{color}" fill-opacity="0.22" stroke="{color}"{ROUNDED}/>"#);
        }
        nodes += &label_svg(
            &name,
            pad + BOX_PAD_X + name.width / 2.0,
            cy + BOX_PAD_Y + name.height / 2.0,
            &text!(r#" class="pele-label" font-size="{small_text}" font-weight="var(--_hw)""#),
            None,
        );
        put!(
            nodes,
            r#"<text class="pele-em-frame" x="{}" y="{}" text-anchor="end" font-size="{mono_text}" fill="var(--_m)">{}</text>"#,
            num(pad + w - BOX_PAD_X),
            num(cy + BOX_PAD_Y + small),
            esc(&b.id)
        );
        if let Some(data) = &data {
            nodes += &lines(
                &plain(data),
                pad + BOX_PAD_X,
                cy + BOX_PAD_Y + name.height + 6.0 + data.line_height / 2.0 + mono * 0.35,
                data.line_height,
                &text!(r#" class="pele-em-data" font-family="{FONT_MONO}" font-size="{mono_text}""#),
            );
        }
        nodes += "</g></g>";
        placed.push(Card { y: cy, h, w, lane: lane.width });
        width = js::max(width, w + gutter);
        bottom = cy + h;
        y = bottom + 28.0;
    }
    let trim = marker_trim("arrow_point");
    for &(source, target) in &model.relations {
        if source == target {
            continue;
        }
        let (s, t) = (&placed[source], &placed[target]);
        let down = t.y > s.y;
        let dir = if down { 1.0 } else { -1.0 };
        let sy = if down { s.y + s.h } else { s.y };
        let ty = if down { t.y } else { t.y + t.h };
        let (d, head);
        if source.abs_diff(target) == 1 {
            // The lower card's lane heading sits in the gap, and wraps to leave the arrow room beside it.
            let cx = pad + js::max(js::min(s.w, t.w) / 2.0, BOX_PAD_X + (if down { t } else { s }).lane + 16.0);
            d = text!("M{},{}V{}", num(cx), num(sy), num(ty - dir * trim));
            head = marker("arrow_point", (cx, ty), (0.0, dir), "var(--_l)", "none");
        } else {
            let rail = pad + width - gutter + 12.0 + RAIL_GAP * rail_of[target].unwrap_or(0) as f64;
            // A card can send one relation and receive another: they leave above and arrive below its middle.
            let from = s.y + s.h / 2.0 - 5.0;
            let to = t.y + t.h / 2.0 + 5.0;
            d = text!("M{},{}H{}V{}H{}", num(pad + s.w), num(from), num(rail), num(to), num(pad + t.w + trim));
            head = marker("arrow_point", (pad + t.w, to), (-1.0, 0.0), "var(--_l)", "none");
        }
        edges += &edge(model, source, target, &d, &head);
    }
    let name_of = |frame: &str| boxes.iter().rev().find(|b| b.id == frame).map(|b| &b.name);
    let mut card = |kind: &str, heading: &str, frame: &str, raw: &str| {
        let named = name_of(frame).map_or(String::new(), |name| text!(" {name}"));
        let head = layout_label(&text!("{heading} · {frame}{named}"), false, measurer, small, text_room, style::BOLD);
        let body = text(raw, small, 0);
        let w = js::max(js::max(card_width, head.width + 2.0 * BOX_PAD_X), body.width + 2.0 * BOX_PAD_X);
        let h = 2.0 * BOX_PAD_Y + head.height + body.height;
        put!(
            cards,
            r#"<g class="pele-em-{kind}" data-id="{}"><rect x="{}" y="{}" width="{}" height="{}" fill="var(--_bg)" stroke="var(--_b)"{ROUNDED}/>{}{}</g>"#,
            esc_text(frame),
            num(pad),
            num(y),
            num(w),
            num(h),
            label_svg(
                &head,
                pad + BOX_PAD_X + head.width / 2.0,
                y + BOX_PAD_Y + head.height / 2.0,
                &text!(r#" font-size="{small_text}" font-weight="var(--_hw)""#),
                None
            ),
            lines(
                &plain(&body),
                pad + BOX_PAD_X,
                y + BOX_PAD_Y + head.height + body.line_height / 2.0 + small * 0.35,
                body.line_height,
                &text!(r#" font-size="{small_text}""#)
            )
        );
        bottom = y + h;
        y = bottom + CARD_GAP;
        width = js::max(width, w);
    };
    for (frame, text) in &model.notes {
        card("note", "Note", frame, text);
    }
    for spec in &model.specifications {
        card("specification", "Given / When / Then", &spec.frame, &gwt_rows(&spec.given, &spec.when, &spec.then).join("\n"));
    }
    let total_width = (width + 2.0 * pad).ceil();
    let height = (bottom + pad).ceil();
    let content = label_svg(&title, total_width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None) + &edges + &nodes + &cards;
    let svg = svg_document("eventmodeling", total_width, height, size, options, &model.acc, &content);
    Rendered { svg, width: total_width, height, links: Vec::new() }
}
