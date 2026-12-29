use super::graph::{GraphEdge, GraphNode, NodeShape, build_usecase_graph};
use super::{ActorType, BoundaryType, Usecase};
use crate::diagrams::common::fit_width::{runs_across, turn_to_fit};
use crate::error::Result;
use crate::js;
use crate::layout::compound::{CEdge, CNode, Dir, compound_layout, shift_layout};
use crate::layout::layered::LayeredOptions;
use crate::regex;
use crate::svg::builder::{esc, esc_text, label_svg, num};
use crate::svg::edges::{
    EdgePath, Fill, Under, casing, casings_svg, edge_ink, edge_label_svg, fill_under, hollow_on, marker, marker_trim, own_reach, route_path,
};
use crate::svg::ink::{ink_fill, paints};
use crate::svg::root::svg_document;
use crate::svg::theme::{ResolvedStyle, class_names, resolve_style, rounded, sets_fill};
use crate::svg::title::{TITLE_ATTRS, title_label};
use crate::text::label::{Label, label_line, layout_label, line_middle};
use crate::text::measurer::{TextMeasurer, style as font};
use crate::types::{IconResolver, RenderOptions, Rendered};
use crate::value::Config;
use crate::util::hash::HashMap;

const NODE_SEP: f64 = 32.0;
const EDGE_SEP: f64 = 16.0;
const RANK_SEP: f64 = 72.0;
const GROUP_PAD: f64 = 20.0;
const LOOP: f64 = 26.0;
const FIGURE_W: f64 = 40.0;
const FIGURE_H: f64 = 60.0;
const FIGURE_GAP: f64 = 6.0;
const TAB_PAD: f64 = 6.0;
const CELL_PAD: f64 = 10.0;
const ROW_PAD: f64 = 8.0;
const FOLD: f64 = 9.0;
const EXTENSION: f64 = 12.0;
const PORT_GAP: f64 = 14.0;
const SHAPE_ATTRS: &str = r#" fill="var(--_s)" stroke="var(--_b)""#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Actor,
    Ellipse,
    Box,
    Json,
    Boundary,
}

struct View<'g, 'a> {
    node: &'g GraphNode<'a>,
    kind: Kind,
    style: ResolvedStyle,
    label: Label,
    stereotype: Label,
    // The size of what is drawn; the layout box is larger when the node carries a self-relationship.
    w: f64,
    h: f64,
    rows: Vec<(Label, Label)>,
    key_w: f64,
    head_h: f64,
}

fn number_option(config: &Config, key: &str, fallback: f64) -> f64 {
    config.object("usecase").and_then(|c| c.number(key)).filter(|&v| v > 0.0).map_or(fallback, |v| v.min(2000.0))
}

// A plain label is shown as written: no tags, no markdown, no `\n` breaks. Its markup characters
// are handed to the label parser as character references, which it turns back into characters.
fn literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' | '<' | '>' | '\\' => put!(out, "&#{};", c as u32),
            c => out.push(c),
        }
    }
    out
}

fn text(raw: Option<&str>, markdown: bool, measurer: &dyn TextMeasurer, size: f64, wrap: f64, base: u32) -> Label {
    match raw {
        Some(raw) if !raw.is_empty() && !markdown => layout_label(&literal(raw), markdown, measurer, size, wrap, base),
        _ => layout_label(raw.unwrap_or_default(), markdown, measurer, size, wrap, base),
    }
}

// The point of a node's outline on one of its four sides (0 top, 1 right, 2 bottom, 3 left),
// `along` away from the middle of that side. Lines meet an actor at its figure, not at its label.
fn anchor(view: &View, c: &CNode, side: usize, along: f64) -> (f64, f64) {
    let sign = if side == 1 || side == 2 { 1.0 } else { -1.0 };
    let upright = side == 1 || side == 3;
    let mut reach = (if upright { view.w } else { view.h }) / 2.0;
    let mut middle = 0.0;
    if view.kind == Kind::Actor {
        if upright {
            reach = FIGURE_W / 2.0 + 3.0;
            middle = (FIGURE_H - view.h) / 2.0;
        } else {
            reach += 2.0;
        }
    } else if view.kind == Kind::Ellipse {
        let span = (if upright { view.h } else { view.w }) / 2.0;
        reach *= js::max(1.0 - (along / span).powi(2), 0.0).sqrt();
    }
    if upright { (c.x + sign * reach, c.y + middle + along) } else { (c.x + along, c.y + sign * reach) }
}

// How much of a side edges may spread over.
fn side_length(view: &View, side: usize) -> f64 {
    let upright = side == 1 || side == 3;
    if view.kind == Kind::Actor {
        return if upright { FIGURE_H * 0.5 } else { FIGURE_W * 0.6 };
    }
    let length = if upright { view.h } else { view.w };
    if view.kind == Kind::Ellipse { length * 0.6 } else { length - 16.0 }
}

struct End {
    edge: usize,
    last: bool,
    toward: f64,
}

// The layout brings every edge that ends on one side of a node to the middle of that side. This
// spaces them along the side in the order they fan out, and puts each on the node's outline.
fn attach_ends(cedges: &mut [CEdge], cnodes: &[CNode], views: &[View]) {
    let mut sides: Vec<(usize, Vec<End>)> = Vec::new();
    let mut side_at: HashMap<usize, usize> = HashMap::default();
    let mut add = |index: usize, route: &[[f64; 3]], edge: usize, last: bool| {
        let c = &cnodes[index];
        if c.is_group {
            return;
        }
        let (at, next) = if last { (route.len() - 1, route.len() - 2) } else { (0, 1) };
        let dx = route[at][0] - c.x;
        let dy = route[at][1] - c.y;
        let side = if (dy.abs() - c.h / 2.0).abs() < 0.5 {
            if dy < 0.0 { 0 } else { 2 }
        } else if (dx.abs() - c.w / 2.0).abs() < 0.5 {
            if dx < 0.0 { 3 } else { 1 }
        } else {
            return;
        };
        let key = index * 4 + side;
        let end = End { edge, last, toward: route[next][side & 1] };
        match side_at.get(&key) {
            Some(&k) => sides[k].1.push(end),
            None => {
                side_at.insert(key, sides.len());
                sides.push((key, vec![end]));
            }
        }
    };
    for (i, e) in cedges.iter().enumerate() {
        if e.src == e.dst || e.route.len() < 2 {
            continue;
        }
        add(e.src, &e.route, i, false);
        add(e.dst, &e.route, i, true);
    }
    for (key, ends) in &mut sides {
        let index = *key >> 2;
        let side = *key & 3;
        let view = &views[index];
        let count = ends.len() as f64;
        let step = if ends.len() > 1 { js::min(PORT_GAP, side_length(view, side) / (count - 1.0)) } else { 0.0 };
        ends.sort_by(|a, b| (a.toward - b.toward).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal));
        for (i, end) in ends.iter().enumerate() {
            let (x, y) = anchor(view, &cnodes[index], side, (i as f64 - (count - 1.0) / 2.0) * step);
            let route = &mut cedges[end.edge].route;
            let at = if end.last { route.len() - 1 } else { 0 };
            route[at][0] = x;
            route[at][1] = y;
        }
    }
}

// The hollow triangle of a generalization, with its tip at (x, y).
fn extension(x: f64, y: f64, dx: f64, dy: f64, color: &str) -> String {
    let bx = x - dx * EXTENSION;
    let by = y - dy * EXTENSION;
    let half = EXTENSION * 0.5;
    text!(
        r#"<path class="pele-marker" d="M{},{}L{},{}L{},{}Z" fill="var(--_bg)" stroke="{color}" stroke-linejoin="round"/>"#,
        num(x),
        num(y),
        num(bx - dy * half),
        num(by + dx * half),
        num(bx + dy * half),
        num(by - dx * half)
    )
}

fn trim(kind: &str) -> f64 {
    if kind == "extension" { EXTENSION } else { marker_trim(kind) }
}

fn mark(kind: &str, (x, y): (f64, f64), (dx, dy): (f64, f64), color: &str, stroke: &str) -> String {
    if kind == "extension" { extension(x, y, dx, dy, color) } else { marker(kind, (x, y), (dx, dy), color, stroke) }
}

fn figure(view: &View, icons: Option<&IconResolver>) -> String {
    let node = view.node;
    let shape = &view.style.shape;
    let line = text!(r#" fill="none" stroke="var(--_b)"{}"#, view.style.line);
    let mut head = -21.0;
    let mut radius = 9.0;
    let actor = match node.shape {
        NodeShape::Actor(kind) => kind,
        _ => ActorType::Normal,
    };
    let mut out = match actor {
        ActorType::Hollow => {
            radius = 8.0;
            text!(
                r#"<circle cy="-21" r="8" fill="var(--_bg)" stroke="var(--_b)"{shape}/><path d="M-20,-9H20V0H5.5L20,15.5L12,25.5L0,12L-12,25.5L-20,15.5L-5.5,0H-20Z" fill="var(--_bg)" stroke="var(--_b)" stroke-linejoin="round"{shape}/>"#
            )
        }
        ActorType::Awesome => text!(
            r#"<path d="M0,-30A11,11 0 1 1 0,-8A11,11 0 1 1 0,-30ZM-20,25C-20,9 -12,-3 0,-3C12,-3 20,9 20,25C20,28 18,30 15,30H-15C-18,30 -20,28 -20,25Z" fill="var(--_b)"{shape}/>"#
        ),
        ActorType::Icon => {
            head = -14.0;
            radius = 12.0;
            let icon = node.icon.unwrap_or_default();
            text!(
                r#"<rect x="-22" y="-26" width="44" height="44"{}/><svg class="pele-icon" data-icon="{}" x="-14" y="-18" width="28" height="28" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{}</svg>"#,
                rounded(&text!("{SHAPE_ATTRS}{shape}")),
                esc_text(icon),
                icons.and_then(|icons| icons(icon)).unwrap_or_default()
            )
        }
        ActorType::Normal => {
            text!(r#"<circle cy="-21" r="9"{SHAPE_ATTRS}{shape}/><path d="M0,-12V10M-14,-3H14M0,10L-12,30M0,10L12,30"{line}/>"#)
        }
    };
    if node.business {
        // The slash of a business actor: a chord across the lower right of the head.
        put!(
            out,
            r#"<path class="pele-business" d="M{},{}L{},{}"{line}/>"#,
            num(0.12 * radius),
            num(head + 0.99 * radius),
            num(0.92 * radius),
            num(head - 0.39 * radius)
        );
    }
    out
}

pub fn render_usecase(model: &Usecase, config: &Config, options: &RenderOptions) -> Result<Rendered> {
    if !runs_across(Some(&model.direction)) {
        return Ok(draw(model, config, options, false));
    }
    turn_to_fit(options, |down| Ok(draw(model, config, options, down)))
}

// A boundary's title sits in the middle of its top edge. Where edges enter through that edge it
// moves into the stretch between them that is nearest the middle, or the widest if none has room.
fn title_x(c: &CNode, width: f64, crossings: &HashMap<i64, Vec<f64>>) -> f64 {
    let Some(xs) = crossings.get(&(js::round(c.y - c.h / 2.0) as i64)).filter(|_| width != 0.0) else { return c.x };
    let left = c.x - c.w / 2.0 + 6.0;
    let right = c.x + c.w / 2.0 - 6.0;
    let mut cuts: Vec<f64> = xs.iter().copied().filter(|&x| x > left && x < right).collect();
    cuts.sort_by(|a, b| (a - b).partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal));
    cuts.push(right);
    let need = width / 2.0 + 6.0;
    let mut best = c.x;
    let mut best_off = f64::INFINITY;
    let mut widest = 0.0;
    let mut from = left;
    for cut in cuts {
        if cut - from >= 2.0 * need {
            let x = js::min(js::max(c.x, from + need), cut - need);
            if (x - c.x).abs() < best_off {
                best_off = (x - c.x).abs();
                best = x;
            }
        } else if best_off == f64::INFINITY && cut - from > widest {
            widest = cut - from;
            best = (from + cut) / 2.0;
        }
        from = cut;
    }
    best
}

fn left_label(label: &Label, x: f64, cy: f64, attrs: &str, icons: Option<&IconResolver>) -> String {
    if label.lines.len() < 2 {
        return label_svg(label, x + label.width / 2.0, cy, attrs, icons);
    }
    let mut out = String::new();
    for i in 0..label.lines.len() {
        out += &label_svg(&label_line(label, i), x + label.widths[i] / 2.0, cy - label.height / 2.0 + line_middle(label, i), attrs, icons);
    }
    out
}

fn css_classes(classes: &str, prefix: &str) -> String {
    class_names(classes.strip_prefix(prefix).map_or(classes, |rest| rest.strip_prefix(js::is_space).unwrap_or(rest)))
}

// `turned` draws a diagram that runs across as one that runs down.
fn draw(model: &Usecase, config: &Config, options: &RenderOptions, turned: bool) -> Rendered {
    let graph = build_usecase_graph(model);
    let size = options.font_size.unwrap_or(16.0);
    let small = js::round(size * 0.875);
    let tiny = js::round(size * 0.8125);
    let measurer = options.measurer();
    let measurer = measurer.as_ref();
    let pad = options.padding.unwrap_or(8.0);
    let icons = options.icons.as_ref();
    let root_dir = if turned { Dir::TB } else { Dir::named(&model.direction) };
    let sideways = !root_dir.is_vertical();

    let mut index: HashMap<&str, usize> = HashMap::default();
    for (i, node) in graph.nodes.iter().enumerate() {
        index.insert(node.id, i);
    }
    let mut views: Vec<View> = Vec::new();
    let mut cnodes: Vec<CNode> = Vec::new();
    for node in &graph.nodes {
        let style = if node.css_styles.is_empty() {
            resolve_style(&node.compiled)
        } else {
            resolve_style(&node.compiled.iter().chain(node.css_styles).collect::<Vec<_>>())
        };
        let base = (if style.bold { font::BOLD } else { 0 }) | (if style.italic { font::ITALIC } else { 0 });
        let font_size = style.font_size.unwrap_or(size);
        let markdown = node.label.markdown;
        let shown = node.stereotype.map(|s| text!("«{s}»"));
        let stereotype = text(shown.as_deref(), false, measurer, tiny, 200.0, base);
        let mut view = View {
            node,
            kind: Kind::Box,
            style,
            label: stereotype.clone(),
            stereotype,
            w: 0.0,
            h: 0.0,
            rows: Vec::new(),
            key_w: 0.0,
            head_h: 0.0,
        };
        let raw = Some(node.label.text.as_str());
        let c = if let NodeShape::Boundary(kind) = node.shape {
            view.kind = Kind::Boundary;
            view.label = text(raw, markdown, measurer, font_size, 4000.0, base);
            let title_h = view.label.height;
            let mut c = CNode::new(0.0, 0.0, None);
            c.is_group = true;
            c.pad_x = GROUP_PAD;
            c.pad_bottom = GROUP_PAD;
            c.pad_top = if kind == BoundaryType::Package {
                title_h + 2.0 * TAB_PAD + 16.0
            } else if title_h > 0.0 {
                title_h + 16.0
            } else {
                GROUP_PAD
            };
            c.min_w = view.label.width + 2.0 * GROUP_PAD;
            c
        } else {
            if let Some(rows) = &node.json_rows {
                view.kind = Kind::Json;
                view.label = text(raw, false, measurer, font_size, 4000.0, base | font::BOLD);
                let mut value_w: f64 = 0.0;
                for row in rows {
                    let key = text(Some(&row.key), false, measurer, small, 4000.0, base);
                    let value = text(Some(&row.value), false, measurer, small, 260.0, base);
                    view.key_w = js::max(view.key_w, key.width);
                    value_w = js::max(value_w, value.width);
                    view.h += js::max(js::max(key.height, value.height), js::round(small * 1.5)) + ROW_PAD;
                    view.rows.push((key, value));
                }
                // The root of an empty object has a value and no key, and then there is no key column.
                if view.key_w > 0.0 {
                    view.key_w += 2.0 * CELL_PAD;
                }
                view.head_h = js::max(view.label.height, js::round(font_size * 1.5)) + ROW_PAD;
                let table = if view.rows.is_empty() { 0.0 } else { view.key_w + value_w + 2.0 * CELL_PAD };
                view.w = js::max(js::max(view.label.width + 2.0 * CELL_PAD, table), 72.0);
                view.h += view.head_h;
            } else if let NodeShape::Actor(_) = node.shape {
                view.kind = Kind::Actor;
                view.label = text(raw, markdown, measurer, font_size, 140.0, base);
                view.w = js::max(js::max(FIGURE_W, view.label.width), view.stereotype.width);
                view.h = FIGURE_H + FIGURE_GAP + view.stereotype.height + view.label.height;
            } else {
                let note = node.shape == NodeShape::Note;
                view.label = text(raw, markdown, measurer, if note { small } else { font_size }, 180.0, base);
                let tw = js::max(view.label.width, view.stereotype.width);
                let th = view.label.height + view.stereotype.height;
                if matches!(node.shape, NodeShape::Ellipse | NodeShape::Business) {
                    view.kind = Kind::Ellipse;
                    // An oval needs more room around its text than a box, and a business oval room for its slash.
                    view.w = js::max(tw + 2.0 * node.padding + if node.business { 16.0 } else { 4.0 }, 88.0);
                    view.h = js::max(th + 28.0, 48.0);
                } else if note {
                    view.w = tw + 2.0 * node.padding + 6.0;
                    view.h = th + 18.0;
                } else {
                    view.w = js::max(tw + 2.0 * node.padding + 12.0, 80.0);
                    view.h = js::max(th + 24.0, 44.0);
                }
            }
            CNode::new(view.w, view.h, None)
        };
        let mut c = c;
        c.seq = views.len();
        views.push(view);
        cnodes.push(c);
    }
    for (i, node) in graph.nodes.iter().enumerate() {
        cnodes[i].parent = node.parent_id.and_then(|id| index.get(id).copied());
    }

    let mut cedges: Vec<CEdge> = Vec::new();
    let mut edge_labels: Vec<Label> = Vec::new();
    let mut drawn: Vec<&GraphEdge> = Vec::new();
    for edge in &graph.edges {
        let (Some(&src), Some(&dst)) = (index.get(edge.start), index.get(edge.end)) else { continue };
        let raw = edge.label.as_ref().map(|label| if edge.kind.semantic() { text!("«{}»", label.text) } else { label.text.clone() });
        let markdown = edge.label.as_ref().is_some_and(|label| label.markdown);
        let label = text(raw.as_deref(), markdown, measurer, small, 200.0, 0);
        if src == dst {
            // A self-relationship loops out across the flow, and the node's box grows to hold it.
            if sideways {
                cnodes[src].h += 2.0 * (LOOP + if label.height > 0.0 { label.height + 8.0 } else { 0.0 });
            } else {
                cnodes[src].w += 2.0 * (LOOP + if label.width > 0.0 { label.width + 12.0 } else { 0.0 });
            }
        }
        cedges.push(CEdge {
            src,
            dst,
            minlen: edge.minlen,
            label_w: if label.width > 0.0 { label.width + 12.0 } else { 0.0 },
            label_h: if label.height > 0.0 { label.height + 4.0 } else { 0.0 },
            ..CEdge::default()
        });
        drawn.push(edge);
        edge_labels.push(label);
    }

    let layout = compound_layout(
        &mut cnodes,
        &mut cedges,
        root_dir,
        &LayeredOptions {
            node_sep: number_option(config, "nodeSpacing", NODE_SEP),
            edge_sep: EDGE_SEP,
            rank_sep: number_option(config, "rankSpacing", RANK_SEP),
            port_sep: 20.0,
            ..LayeredOptions::default()
        },
    );

    let title = title_label(model.title.as_deref(), measurer, size, 4000.0);
    let title_height = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };
    let inner = js::max(layout.width, title.width);
    let ox = pad + (inner - layout.width) / 2.0;
    let oy = pad + title_height;
    shift_layout(&mut cnodes, &mut cedges, ox, oy);
    let width = (inner + 2.0 * pad).ceil();
    let height = (layout.height + title_height + 2.0 * pad).ceil();

    // Where edges cross each boundary's top border, so that a title can keep out of their way.
    let mut crossings: HashMap<i64, Vec<f64>> = HashMap::default();
    for e in &cedges {
        for &[x, y, _] in &e.route {
            crossings.entry(js::round(y) as i64).or_default().push(x);
        }
    }
    attach_ends(&mut cedges, &cnodes, &views);

    let mut clusters = String::new();
    let mut fills: Vec<Fill> = Vec::new();
    let mut nodes_out = String::new();
    for (i, view) in views.iter().enumerate() {
        let c = &cnodes[i];
        let node = view.node;
        let classes = css_classes(&node.css_classes, "default");
        let id = esc_text(node.id);
        let text_attrs = &view.style.text;
        let shape = &view.style.shape;
        let color = ink_fill(shape, text_attrs, None);
        let muted = if color.is_empty() { r#" fill="var(--_m)""# } else { color.as_str() };
        let (w, h) = (view.w, view.h);

        if view.kind == Kind::Boundary {
            let x = c.x - c.w / 2.0;
            let y = c.y - c.h / 2.0;
            if paints(shape) {
                fills.push(Fill { area: [x, y, x + c.w, y + c.h], shape: shape.clone() });
            }
            let box_attrs =
                text!(r#" fill="var(--_a)"{} stroke="var(--_b)"{shape}"#, if sets_fill(shape) { "" } else { r#" fill-opacity="0.5""# });
            let title_attrs = text!(r#" class="pele-cluster-label"{muted}{text_attrs}"#);
            let body = if node.shape == NodeShape::Boundary(BoundaryType::Package) {
                let tab_w = js::min(view.label.width + 2.0 * TAB_PAD + 8.0, c.w);
                let tab_h = view.label.height + 2.0 * TAB_PAD;
                text!(
                    r#"<rect class="pele-boundary-tab" x="{}" y="{}" width="{}" height="{}"{box_attrs}/><rect x="{}" y="{}" width="{}" height="{}"{box_attrs}/>{}"#,
                    num(x),
                    num(y),
                    num(tab_w),
                    num(tab_h),
                    num(x),
                    num(y + tab_h),
                    num(c.w),
                    num(c.h - tab_h),
                    label_svg(&view.label, x + tab_w / 2.0, y + tab_h / 2.0, &title_attrs, icons)
                )
            } else {
                text!(
                    r#"<rect x="{}" y="{}" width="{}" height="{}"{}/>{}"#,
                    num(x),
                    num(y),
                    num(c.w),
                    num(c.h),
                    rounded(&box_attrs),
                    label_svg(
                        &view.label,
                        title_x(c, view.label.width, &crossings),
                        y + 8.0 + view.label.height / 2.0,
                        &title_attrs,
                        icons
                    )
                )
            };
            put!(clusters, r#"<g class="pele-cluster pele-boundary{classes}" data-id="{id}">{body}</g>"#);
            continue;
        }

        let (kind, body) = match view.kind {
            Kind::Actor => {
                let top = -h / 2.0;
                let stereotype_y = top + FIGURE_H + FIGURE_GAP + view.stereotype.height / 2.0;
                let body = text!(
                    r#"<g class="pele-actor-figure" transform="translate(0,{})">{}</g>{}{}"#,
                    num(top + FIGURE_H / 2.0),
                    figure(view, icons),
                    label_svg(
                        &view.stereotype,
                        0.0,
                        stereotype_y,
                        &text!(r#" class="pele-stereotype" font-size="{}" fill="var(--_m)""#, js::string(tiny)),
                        icons
                    ),
                    label_svg(&view.label, 0.0, h / 2.0 - view.label.height / 2.0, &text!(r#" class="pele-label"{text_attrs}"#), icons)
                );
                ("pele-actor", body)
            }
            Kind::Json => {
                let x0 = -w / 2.0;
                let mut y = -h / 2.0 + view.head_h;
                let mut cells = String::new();
                let mut lines = text!("M{},{}H{}", num(x0), num(y), num(x0 + w));
                if view.key_w > 0.0 {
                    put!(lines, "M{},{}V{}", num(x0 + view.key_w), num(y), num(h / 2.0));
                }
                for (key, value) in &view.rows {
                    let row_h = js::max(js::max(key.height, value.height), js::round(small * 1.5)) + ROW_PAD;
                    cells += &label_svg(
                        key,
                        x0 + CELL_PAD + key.width / 2.0,
                        y + row_h / 2.0,
                        &text!(r#" class="pele-json-key"{muted}"#),
                        icons,
                    );
                    cells += &left_label(
                        value,
                        x0 + view.key_w + CELL_PAD,
                        y + row_h / 2.0,
                        &text!(r#" class="pele-json-value"{color}{text_attrs}"#),
                        icons,
                    );
                    y += row_h;
                }
                let body = text!(
                    r#"<rect x="{}" y="{}" width="{}" height="{}"{}/><path class="pele-json-lines" d="{lines}" fill="none" stroke="var(--_b)"{}/>{}<g font-size="{}">{cells}</g>"#,
                    num(x0),
                    num(-h / 2.0),
                    num(w),
                    num(h),
                    rounded(&text!("{SHAPE_ATTRS}{shape}")),
                    view.style.line,
                    label_svg(
                        &view.label,
                        0.0,
                        -h / 2.0 + view.head_h / 2.0,
                        &text!(r#" class="pele-label" font-weight="var(--_hw)"{color}{text_attrs}"#),
                        icons
                    ),
                    js::string(small)
                );
                ("pele-json", body)
            }
            _ => {
                let label_y = view.stereotype.height / 2.0;
                let note = node.shape == NodeShape::Note;
                let (kind, outline) = if view.kind == Kind::Ellipse {
                    let mut outline = text!(r#"<ellipse rx="{}" ry="{}"{SHAPE_ATTRS}{shape}/>"#, num(w / 2.0), num(h / 2.0));
                    if node.business {
                        // The slash of a business use case, cutting off the right end of the oval beside the text.
                        let from = w / 2.0 - 15.0;
                        let to = w / 2.0 - 5.0;
                        let arc = |at: f64| (h / 2.0) * (1.0 - (at / (w / 2.0)).powi(2)).sqrt();
                        put!(
                            outline,
                            r#"<path class="pele-business" d="M{},{}L{},{}" fill="none" stroke="var(--_b)"{}/>"#,
                            num(from),
                            num(arc(from)),
                            num(to),
                            num(-arc(to)),
                            view.style.line
                        );
                    }
                    ("pele-usecase", outline)
                } else if note {
                    let r = w / 2.0;
                    let b = h / 2.0;
                    let outline = text!(
                        r#"<path d="M{},{}H{}L{},{}V{}H{}Z" fill="var(--_a)" stroke="var(--_b)" stroke-linejoin="round"{shape}/><path d="M{},{}V{}H{}" fill="none" stroke="var(--_b)" stroke-linejoin="round"{}/>"#,
                        num(-r),
                        num(-b),
                        num(r - FOLD),
                        num(r),
                        num(FOLD - b),
                        num(b),
                        num(-r),
                        num(r - FOLD),
                        num(-b),
                        num(FOLD - b),
                        num(r),
                        view.style.line
                    );
                    ("pele-note", outline)
                } else {
                    let outline = text!(
                        r#"<rect x="{}" y="{}" width="{}" height="{}"{}/>"#,
                        num(-w / 2.0),
                        num(-h / 2.0),
                        num(w),
                        num(h),
                        rounded(&text!("{SHAPE_ATTRS}{shape}"))
                    );
                    ("pele-usecase", outline)
                };
                let size_attr = if note { text!(r#" font-size="{}""#, js::string(small)) } else { String::new() };
                let body = text!(
                    "{outline}{}{}",
                    label_svg(
                        &view.stereotype,
                        0.0,
                        -view.label.height / 2.0,
                        &text!(r#" class="pele-stereotype" font-size="{}"{muted}"#, js::string(tiny)),
                        icons
                    ),
                    label_svg(&view.label, 0.0, label_y, &text!(r#" class="pele-label"{size_attr}{color}{text_attrs}"#), icons)
                );
                (kind, body)
            }
        };
        put!(
            nodes_out,
            r#"<g class="pele-node {kind}{classes}" data-id="{id}" transform="translate({},{})">{body}</g>"#,
            num(c.x),
            num(c.y)
        );
    }

    let mut casings = String::new();
    let mut edges_out = String::new();
    let mut labels_out = String::new();
    let mut loop_seen: HashMap<usize, usize> = HashMap::default();
    for (i, ce) in cedges.iter_mut().enumerate() {
        let edge = drawn[i];
        let label = &edge_labels[i];
        let style = if !edge.style.is_empty() || !edge.compiled.is_empty() {
            Some(resolve_style(&edge.compiled.iter().chain(edge.style).collect::<Vec<_>>()))
        } else {
            None
        };
        let line = style.as_ref().map_or("", |style| style.line.as_str());
        let (start_type, end_type) = (edge.arrow_start, edge.arrow_end);
        let path = if ce.src == ce.dst {
            let c = &cnodes[ce.src];
            let view = &views[ce.src];
            let k = *loop_seen.get(&ce.src).unwrap_or(&0);
            loop_seen.insert(ce.src, k + 1);
            let k = k as f64;
            let side = if sideways { 2 } else { 1 };
            let spread = js::min(side_length(view, side) / 2.0, 8.0 + k * 6.0);
            let reach = LOOP + k * 8.0;
            let (ax, ay) = anchor(view, c, side, -spread);
            let (bx, by) = anchor(view, c, side, spread);
            let len = js::hypot(reach, spread);
            let len = if len == 0.0 || len.is_nan() { 1.0 } else { len };
            let ux = if sideways { spread / len } else { reach / len };
            let uy = if sideways { reach / len } else { spread / len };
            let st = trim(start_type);
            let et = trim(end_type);
            // Both ends leave the node leaning away from each other, and the curve joins them outside it.
            let out = |x: f64, y: f64, sign: f64, far: f64| {
                let lean = if far != 0.0 { 1.0 } else { 0.0 };
                if sideways {
                    text!("{},{}", num(x + sign * spread * lean), num(y + far))
                } else {
                    text!("{},{}", num(x + far), num(y + sign * spread * lean))
                }
            };
            let sx = if sideways { ax - ux * st } else { ax + ux * st };
            let sy = if sideways { ay + uy * st } else { ay - uy * st };
            let ex = bx + ux * et;
            let ey = by + uy * et;
            if sideways {
                ce.label_x = c.x;
                ce.label_y = js::max(ay, by) + reach * 0.75 + 6.0 + label.height / 2.0;
            } else {
                ce.label_x = js::max(ax, bx) + reach * 0.75 + 8.0 + label.width / 2.0;
                ce.label_y = c.y;
            }
            EdgePath {
                d: text!("M{},{}C{} {} {},{}", num(sx), num(sy), out(ax, ay, -1.0, reach), out(bx, by, 1.0, reach), num(ex), num(ey)),
                sx: ax,
                sy: ay,
                sdx: if sideways { ux } else { -ux },
                sdy: if sideways { -uy } else { uy },
                ex: bx,
                ey: by,
                edx: -ux,
                edy: -uy,
            }
        } else {
            if ce.route.len() < 2 {
                continue;
            }
            let (st, et) = (trim(start_type), trim(end_type));
            route_path(&ce.route, None, (st, et), (own_reach(st), own_reach(et)))
        };
        let tips = [[path.sx, path.sy], [path.ex, path.ey]];
        let under = fill_under(&path.d, &tips, &fills);
        // The ink the fill under the edge gives it; empty for a casing.
        let over = match under {
            Under::Page => None,
            Under::Border => Some(""),
            Under::Fill(fill) => Some(edge_ink(fill, line).unwrap_or("")),
        };
        let stroke = style.as_ref().and_then(|style| style.stroke.as_deref());
        let color = match over {
            Some(ink) if !ink.is_empty() => ink.to_string(),
            _ => stroke.map_or("var(--_l)".to_string(), |stroke| esc(stroke).into_owned()),
        };
        if over == Some("") {
            let bg = "var(--_bg)";
            let markers = mark(start_type, (path.sx, path.sy), (path.sdx, path.sdy), bg, bg)
                + &mark(end_type, (path.ex, path.ey), (path.edx, path.edy), bg, bg);
            casings += &casing(&path.d, &markers, line, false);
        }
        // Mermaid animates these dashes. A still picture keeps the dashes.
        let dashes = if edge.internal {
            "2 3"
        } else if edge.dotted {
            "5 4"
        } else if edge.animate {
            "9 5"
        } else {
            ""
        };
        let marks = mark(start_type, (path.sx, path.sy), (path.sdx, path.sdy), &color, "none")
            + &mark(end_type, (path.ex, path.ey), (path.edx, path.edy), &color, "none");
        let rest = regex!(format!(r"^default relationship relationship-[^{s}]+[{s}]?", s = js::SPACE)).replace(&edge.classes, "");
        let ink = over.filter(|ink| !ink.is_empty());
        put!(
            edges_out,
            r#"<g class="pele-edge pele-{}{}" data-id="{}"{}{line}><path d="{}"{}/>{}</g>"#,
            edge.kind.name(),
            class_names(&rest),
            esc_text(&edge.id),
            ink.map_or(String::new(), |ink| text!(r#" stroke="{ink}""#)),
            path.d,
            if dashes.is_empty() { String::new() } else { text!(r#" stroke-dasharray="{dashes}""#) },
            match (under, ink) {
                (Under::Fill(fill), Some(_)) => hollow_on(&marks, fill),
                _ => marks,
            }
        );
        if label.width > 0.0 {
            let attrs = text!(
                "{}{}",
                if edge.kind.semantic() { r#" fill="var(--_m)""# } else { "" },
                style.as_ref().map_or("", |s| s.text.as_str())
            );
            labels_out += &edge_label_svg(&edge.id, label, ce.label_x, ce.label_y, &attrs, icons);
        }
    }

    let mut content = label_svg(&title, width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
    if !clusters.is_empty() {
        put!(content, r#"<g class="pele-clusters">{clusters}</g>"#);
    }
    content += &casings_svg(&casings);
    if !edges_out.is_empty() {
        put!(content, r#"<g class="pele-edges" fill="none" stroke="var(--_l)" stroke-linecap="round">{edges_out}</g>"#);
    }
    if !labels_out.is_empty() {
        put!(content, r#"<g class="pele-edge-labels" font-size="{}">{labels_out}</g>"#, js::string(small));
    }
    put!(content, r#"<g class="pele-nodes">{nodes_out}</g>"#);
    let svg = svg_document("usecase", width, height, size, options, &model.acc, &content);
    Rendered { svg, width, height, links: Vec::new() }
}
