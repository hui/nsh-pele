use super::markers::{MARKER_LENGTH, er_marker};
use super::{Attribute, Cardinality, ErDiagram};
use crate::diagrams::common::fit_width::{runs_across, turn_to_fit};
use crate::diagrams::common::generics::parse_generic_types;
use crate::error::Result;
use crate::js;
use crate::layout::compound::{CEdge, CNode, Dir, compound_layout, shift_layout};
use crate::layout::layered::LayeredOptions;
use crate::svg::builder::{esc, esc_text, icon_svg, label_svg, num, shared_style, span_style, text_style};
use crate::svg::cluster::Crossings;
use crate::svg::edges::{Fill, Under, casing, casings_svg, edge_ink, edge_label_svg, fill_under, hollow_on, own_reach, route_path};
use crate::svg::ink::{ON_DARK, ON_LIGHT, ink, ink_fill, paints};
use crate::svg::root::svg_document;
use crate::svg::theme::{ROUNDED, ResolvedStyle, class_names, resolve_style, rounded, sets_fill};
use crate::svg::title::{TITLE_ATTRS, title_label};
use crate::text::entities::decode_entities;
use crate::text::label::{Label, has_math, label_line, layout_label, line_middle};
use crate::text::measurer::style as bits;
use crate::types::{IconResolver, LinkInfo, MonospacePart, RenderOptions, Rendered};
use crate::util::url::{internal_link, rel_attr};
use crate::value::Config;
use crate::util::hash::HashMap;

const NODE_SEP: f64 = 48.0;
const EDGE_SEP: f64 = 20.0;
const RANK_SEP: f64 = 64.0;
const GROUP_PAD: f64 = 20.0;
const LOOP: f64 = 28.0;
const LOOP_BAND: f64 = 38.0;
const MIN_WIDTH: f64 = 96.0;
const BOX_PAD_X: f64 = 18.0;
const BOX_PAD_Y: f64 = 12.0;
const HEAD_PAD_Y: f64 = 9.0;
const CELL_PAD_X: f64 = 12.0;
const CELL_GAP: f64 = 16.0;
const ROW_PAD: f64 = 9.0;
const COMMENT_WRAP: f64 = 260.0;
const NO_WRAP: f64 = 1e6;
const PORT_GAP: f64 = 18.0;
const PORT_MARGIN: f64 = 14.0;
const BOX_ATTRS: &str = r#" fill="var(--_s)" stroke="var(--_b)""#;

fn number_option(config: &Config, key: &str, fallback: f64) -> f64 {
    match config.object("er").and_then(|er| er.number(key)) {
        Some(value) if value > 0.0 => value.min(2000.0),
        _ => fallback,
    }
}

struct GraphNode<'a> {
    id: String,
    label: &'a str,
    alias: &'a str,
    attributes: &'a [Attribute],
    is_group: bool,
    parent: Option<&'a str>,
    css_styles: &'a [String],
    compiled: Vec<String>,
    css_classes: String,
    dir: Option<&'static str>,
}

struct GraphEdge<'a> {
    id: String,
    start: &'a str,
    end: &'a str,
    label: &'a str,
    start_type: Cardinality,
    end_type: Cardinality,
    dashed: bool,
}

// Resolves a parsed ER diagram into what is drawn: subgraphs as groups, entities as nodes with
// their class styles, and relationships as edges with a marker type at each end.
fn build_graph(model: &ErDiagram) -> (Vec<GraphNode<'_>>, Vec<GraphEdge<'_>>) {
    let compiled = |class_names: &mut dyn Iterator<Item = &str>| {
        let mut out = Vec::new();
        for name in class_names {
            let Some(def) = model.classes.get(name) else { continue };
            out.extend(def.styles.iter().map(|style| js::trim(style).to_string()));
            out.extend(def.text_styles.iter().map(|style| js::trim(style).to_string()));
        }
        out
    };

    let mut parent_of: HashMap<&str, &str> = HashMap::default();
    let mut subgraph_ids = crate::util::hash::HashSet::default();
    for subgraph in model.subgraphs.iter().rev() {
        subgraph_ids.insert(subgraph.id.as_str());
        for id in &subgraph.nodes {
            parent_of.insert(id, &subgraph.id);
        }
    }

    let mut nodes = Vec::new();
    for subgraph in model.subgraphs.iter().rev() {
        nodes.push(GraphNode {
            id: subgraph.id.clone(),
            label: &subgraph.title,
            alias: "",
            attributes: &[],
            is_group: true,
            parent: parent_of.get(subgraph.id.as_str()).copied(),
            css_styles: &subgraph.css_styles,
            compiled: compiled(&mut subgraph.classes.iter().map(String::as_str)),
            css_classes: subgraph.classes.join(" "),
            dir: subgraph.dir,
        });
    }

    // A name that is also a subgraph id stands for the subgraph. Mermaid drops such an entity and
    // leaves relationships written before the subgraph pointing at nothing; here they follow it.
    let mut moved: HashMap<&str, &str> = HashMap::default();
    for entity in &model.entities {
        if subgraph_ids.contains(entity.label.as_str()) {
            moved.insert(&entity.id, &entity.label);
            continue;
        }
        nodes.push(GraphNode {
            id: entity.id.clone(),
            label: &entity.label,
            alias: &entity.alias,
            attributes: &entity.attributes,
            is_group: false,
            parent: parent_of.get(entity.label.as_str()).copied(),
            css_styles: &entity.css_styles,
            compiled: compiled(&mut entity.css_classes.split(' ')),
            css_classes: entity.css_classes.clone(),
            dir: None,
        });
    }

    let edges = model
        .relationships
        .iter()
        .enumerate()
        .map(|(index, r)| GraphEdge {
            id: text!("id_{}_{}_{index}", r.entity_a, r.entity_b),
            start: moved.get(r.entity_a.as_str()).copied().unwrap_or(&r.entity_a),
            end: moved.get(r.entity_b.as_str()).copied().unwrap_or(&r.entity_b),
            label: &r.role_a,
            start_type: r.spec.card_b,
            end_type: r.spec.card_a,
            dashed: !r.spec.identifying,
        })
        .collect();
    (nodes, edges)
}

struct Row {
    // Type, name, keys, comment.
    cells: [Label; 4],
    h: f64,
}

struct NodeView {
    style: ResolvedStyle,
    label: Label,
    w: f64,
    h: f64,
    head_h: f64,
    rows: Vec<Row>,
    // Left edge of each column, measured from the left edge of the box.
    cols: Vec<f64>,
    row_size: f64,
    key_size: f64,
    mono: u32,
    // Whether self-relationships loop out of the bottom side rather than the right.
    below: bool,
}

// A relationship from an entity to itself, with the stretch of the side it loops out of.
struct Loop {
    edge: usize,
    band: f64,
    at: f64,
}

// Writes a measured label starting at x, with the baseline of its first line at y.
fn text_left(label: &Label, x: f64, y: f64, attrs: &str, icons: Option<&IconResolver>, mono: u32) -> String {
    let lines = &label.lines;
    if lines.is_empty() {
        return String::new();
    }
    // The short form collapses repeated spaces in monospace text.
    if let [line] = lines.as_slice()
        && let [only] = line.as_slice()
        && only.is_text()
        && only.style == mono
        && !(mono != 0 && only.text.contains("  "))
    {
        return text!(r#"<text{} x="{}" y="{}">{}</text>"#, text_style(attrs, mono), num(x), num(y), esc(&only.text));
    }
    let shared = shared_style(label);
    let shift = label.size * 0.35;
    let top = y - shift - label.line_height / 2.0;
    let mut body = String::new();
    let mut extra = String::new();
    for (i, line) in lines.iter().enumerate() {
        let middle = top + line_middle(label, i);
        if has_math(line) {
            extra += &label_svg(&label_line(label, i), x + label.widths[i] / 2.0, middle, attrs, icons);
            continue;
        }
        let y = middle + shift;
        let has_icon = line.iter().any(|span| span.icon.is_some());
        let mut sx = x;
        let mut placed = false;
        for span in line {
            if let Some(icon) = &span.icon {
                let side = label.size * 1.1;
                extra += &icon_svg(icon, sx, y - label.size * 0.35 - side / 2.0, side, icons);
            } else if !span.text.is_empty() {
                let pos = if has_icon || !placed { text!(r#" x="{}" y="{}""#, num(sx), num(y)) } else { String::new() };
                put!(body, "<tspan{pos}{}>{}</tspan>", span_style(span.style & !shared), esc(&span.text));
                placed = true;
            }
            sx += span.width;
        }
    }
    text!(r#"<text{} xml:space="preserve">{body}</text>{extra}"#, text_style(attrs, shared))
}

// Mermaid reads `~` pairs as angle brackets. They are written as entities so the label parser
// does not take `<int>` for a tag.
fn cell_text(raw: &str) -> String {
    let converted = parse_generic_types(raw);
    if converted == raw { converted } else { converted.replace('<', "&lt;").replace('>', "&gt;") }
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

fn straighten(route: &[[f64; 3]]) -> Vec<[f64; 3]> {
    let mut out: Vec<[f64; 3]> = route.iter().take(1).copied().collect();
    for k in 1..route.len() {
        if let (Some(prev), Some(next)) = (out.last(), route.get(k + 1)) {
            let flat = |axis: usize| (prev[axis] - route[k][axis]).abs() < 0.01 && (route[k][axis] - next[axis]).abs() < 0.01;
            if flat(0) || flat(1) {
                continue;
            }
        }
        out.push(route[k]);
    }
    out
}

// An end of an edge on a side of a node: the edge, its point, and where the edge heads from there.
type End = (usize, usize, f64);

// The layout brings every edge that ends on one side of a box to the middle of that side, where
// their markers would cover each other. This spaces them along the side, in the order they fan out.
fn spread_ends(cedges: &mut [CEdge], cnodes: &[CNode], views: &[NodeView]) {
    let mut sides: Vec<((usize, usize), Vec<End>)> = Vec::new();
    let mut side_at: HashMap<(usize, usize), usize> = HashMap::default();
    let mut add = |node: usize, e: usize, route: &[[f64; 3]], at: usize, next: usize| {
        let c = &cnodes[node];
        let dx = route[at][0] - c.x;
        let dy = route[at][1] - c.y;
        let side = if (dy.abs() - c.h / 2.0).abs() < 0.5 {
            if dy < 0.0 { 0 } else { 2 }
        } else if (dx.abs() - c.w / 2.0).abs() < 0.5 {
            if dx < 0.0 { 3 } else { 1 }
        } else {
            return;
        };
        let end = (e, at, route[next][side & 1]);
        match side_at.get(&(node, side)) {
            Some(&k) => sides[k].1.push(end),
            None => {
                side_at.insert((node, side), sides.len());
                sides.push(((node, side), vec![end]));
            }
        }
    };
    for (i, e) in cedges.iter().enumerate() {
        if e.src == e.dst || e.route.len() < 2 {
            continue;
        }
        let last = e.route.len() - 1;
        add(e.src, i, &e.route, 0, 1);
        add(e.dst, i, &e.route, last, last - 1);
    }
    for ((node, side), mut ends) in sides {
        if ends.len() < 2 {
            continue;
        }
        let vertical = side & 1 == 1;
        let (w, h) = if cnodes[node].is_group { (cnodes[node].w, cnodes[node].h) } else { (views[node].w, views[node].h) };
        let length = if vertical { h } else { w };
        let count = ends.len() as f64;
        let step = js::max(js::min(PORT_GAP, (length - 2.0 * PORT_MARGIN) / (count - 1.0)), 0.0);
        let center = if vertical { cnodes[node].y } else { cnodes[node].x };
        ends.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
        for (i, &(e, at, _)) in ends.iter().enumerate() {
            cedges[e].route[at][usize::from(vertical)] = center + (i as f64 - (count - 1.0) / 2.0) * step;
        }
    }
}

// An entity with a self-relationship is laid out larger than it is drawn; this moves a route end
// from the side of that larger box onto the entity's own side.
fn inset(point: &mut [f64; 3], view: &NodeView, c: &CNode) {
    if c.is_group {
        return;
    }
    let dx = point[0] - c.x;
    let dy = point[1] - c.y;
    if c.w != view.w && (dx.abs() - c.w / 2.0).abs() < 0.5 {
        point[0] -= (sign(dx) * (c.w - view.w)) / 2.0;
    }
    if c.h != view.h && (dy.abs() - c.h / 2.0).abs() < 0.5 {
        point[1] -= (sign(dy) * (c.h - view.h)) / 2.0;
    }
}

pub fn render_er(model: &ErDiagram, config: &Config, options: &RenderOptions) -> Result<Rendered> {
    if !runs_across(Some(model.direction)) {
        return Ok(draw(model, config, options, false));
    }
    turn_to_fit(options, |down| Ok(draw(model, config, options, down)))
}

// `turned` draws a diagram that runs across as one that runs down.
fn draw(model: &ErDiagram, config: &Config, options: &RenderOptions, turned: bool) -> Rendered {
    let (nodes, edges) = build_graph(model);
    let monospaced = options.monospace.contains(&MonospacePart::Attributes);
    let size = options.font_size.unwrap_or(16.0);
    let small_size = js::round(size * 0.875);
    let measurer = options.measurer();
    let measurer = measurer.as_ref();
    let pad = options.padding.unwrap_or(8.0);
    let icons = options.icons.as_ref();

    let mut index: HashMap<&str, usize> = HashMap::default();
    for (i, node) in nodes.iter().enumerate() {
        index.insert(&node.id, i);
    }

    let mut cedges: Vec<CEdge> = Vec::new();
    let mut edge_labels: Vec<Label> = Vec::new();
    let mut drawn: Vec<&GraphEdge> = Vec::new();
    let mut loops: Vec<Vec<Loop>> = nodes.iter().map(|_| Vec::new()).collect();
    let mut loop_of: Vec<Option<(usize, usize)>> = Vec::new();
    for edge in &edges {
        let (Some(&src), Some(&dst)) = (index.get(edge.start), index.get(edge.end)) else { continue };
        let label = layout_label(edge.label, true, measurer, small_size, 200.0, 0);
        let mut at = None;
        if src == dst {
            at = Some((src, loops[src].len()));
            loops[src].push(Loop { edge: cedges.len(), band: 0.0, at: 0.0 });
        }
        loop_of.push(at);
        drawn.push(edge);
        cedges.push(CEdge {
            src,
            dst,
            minlen: 1,
            label_w: if label.width > 0.0 { label.width + 12.0 } else { 0.0 },
            label_h: if label.height > 0.0 { label.height + 4.0 } else { 0.0 },
            ..CEdge::default()
        });
        edge_labels.push(label);
    }

    // The direction of the level a node is laid out in: its nearest subgraph that sets one, or the diagram's.
    let horizontal = |i: usize| {
        let mut at = i;
        // Subgraphs can name each other as members, so the walk up is bounded.
        for _ in 0..nodes.len() {
            let Some(up) = nodes[at].parent.and_then(|parent| index.get(parent)).copied() else { break };
            if let Some(dir) = nodes[up].dir {
                return dir == "LR" || dir == "RL";
            }
            at = up;
        }
        model.direction == "LR" || model.direction == "RL"
    };

    let mut views: Vec<NodeView> = Vec::new();
    let mut cnodes: Vec<CNode> = Vec::new();
    for (i, node) in nodes.iter().enumerate() {
        let style = if node.css_styles.is_empty() {
            resolve_style(&node.compiled)
        } else {
            resolve_style(&[node.compiled.as_slice(), node.css_styles].concat())
        };
        let base = if style.bold { bits::BOLD } else { 0 } | if style.italic { bits::ITALIC } else { 0 };
        let mono =
            if monospaced && !style.text.contains("\"font-family:") && !style.text.contains(";font-family:") { bits::MONO } else { 0 };
        let name_size = style.font_size.unwrap_or(size);
        let row_size = style.font_size.unwrap_or(small_size);
        let key_size = style.font_size.unwrap_or_else(|| js::round(size * 0.75));
        let label = if node.is_group {
            layout_label(node.label, true, measurer, name_size, 4000.0, base)
        } else {
            let name = if node.alias.is_empty() { node.label } else { node.alias };
            layout_label(name, true, measurer, name_size, 240.0, base)
        };
        // Loops leave by a side the layout keeps free of other edges: the right when ranks run down,
        // the bottom when they run across.
        let below = !loops[i].is_empty() && !node.is_group && horizontal(i);
        let mut view =
            NodeView { style, label, w: 0.0, h: 0.0, head_h: 0.0, rows: Vec::new(), cols: Vec::new(), row_size, key_size, mono, below };
        let mut reach: f64 = 0.0;
        let mut bands = 0.0;
        for lp in &mut loops[i] {
            let label = &edge_labels[lp.edge];
            lp.band = js::max(LOOP_BAND, if below { label.width + 12.0 } else { label.height + 6.0 });
            bands += lp.band;
            reach = js::max(reach, if below { label.height } else { label.width });
        }
        let min_w = js::max(MIN_WIDTH, if below { bands + 8.0 } else { 0.0 });
        let mut c;
        if node.is_group {
            c = CNode::new(0.0, 0.0, None);
            c.is_group = true;
            c.dir = node.dir.map(Dir::named);
            c.pad_x = GROUP_PAD;
            c.pad_top = if view.label.height > 0.0 { view.label.height + 16.0 } else { GROUP_PAD };
            c.pad_bottom = GROUP_PAD;
            c.min_w = js::max(view.label.width + 2.0 * GROUP_PAD - 12.0, MIN_WIDTH);
        } else {
            let label = &view.label;
            let name_h = js::max(label.height, js::round(name_size * 1.5));
            if node.attributes.is_empty() {
                view.w = js::max(label.width + 2.0 * BOX_PAD_X, min_w);
                view.h = js::max(name_h + 2.0 * BOX_PAD_Y, if below { 0.0 } else { bands + 8.0 });
            } else {
                let row_line = js::round(row_size * 1.5);
                let mut widths = [0.0; 4];
                for attribute in node.attributes {
                    let cells = [
                        layout_label(&cell_text(&attribute.kind), true, measurer, row_size, NO_WRAP, base | mono),
                        layout_label(&cell_text(&attribute.name), true, measurer, row_size, NO_WRAP, base | mono),
                        layout_label(&attribute.keys.join(", "), false, measurer, key_size, NO_WRAP, base | mono),
                        layout_label(&cell_text(&attribute.comment), true, measurer, row_size, COMMENT_WRAP, base),
                    ];
                    let mut h = row_line;
                    for (k, cell) in cells.iter().enumerate() {
                        if cell.width > widths[k] {
                            widths[k] = cell.width;
                        }
                        if cell.height > h {
                            h = cell.height;
                        }
                    }
                    view.rows.push(Row { cells, h: h + ROW_PAD });
                    view.h += h + ROW_PAD;
                }
                let mut columns = 0.0;
                let mut inner = 0.0;
                for &w in &widths {
                    if w == 0.0 {
                        continue;
                    }
                    inner += w + if columns > 0.0 { CELL_GAP } else { 0.0 };
                    columns += 1.0;
                }
                view.w = js::max(js::max(inner + 2.0 * CELL_PAD_X, view.label.width + 2.0 * BOX_PAD_X), min_w);
                // A box wider than its table shares the spare width between the columns.
                let spare = if columns > 0.0 { (view.w - inner - 2.0 * CELL_PAD_X) / columns } else { 0.0 };
                let mut x = CELL_PAD_X;
                for &w in &widths {
                    view.cols.push(x);
                    if w > 0.0 {
                        x += w + spare + CELL_GAP;
                    }
                }
                view.head_h = name_h + 2.0 * HEAD_PAD_Y;
                view.h += view.head_h;
            }
            // The layout keeps a node centered in its box, so room for loops is added on both sides.
            let room = if loops[i].is_empty() { 0.0 } else { 2.0 * (MARKER_LENGTH + LOOP * 0.75 + 10.0 + reach) };
            c = if below { CNode::new(view.w, view.h + room, None) } else { CNode::new(view.w + room, view.h, None) };
        }
        c.seq = views.len();
        views.push(view);
        cnodes.push(c);
    }
    for (c, node) in cnodes.iter_mut().zip(&nodes) {
        c.parent = node.parent.and_then(|parent| index.get(parent)).copied();
    }

    let opt = LayeredOptions {
        node_sep: number_option(config, "nodeSpacing", NODE_SEP),
        edge_sep: EDGE_SEP,
        rank_sep: number_option(config, "rankSpacing", RANK_SEP),
        port_sep: 24.0,
        ..LayeredOptions::default()
    };
    let layout = compound_layout(&mut cnodes, &mut cedges, if turned { Dir::TB } else { Dir::named(model.direction) }, &opt);

    spread_ends(&mut cedges, &cnodes, &views);

    // A subgraph gets its size from the layout, so its loops hang outside it and may widen the diagram.
    let mut layout_width = layout.width;
    for (c, own) in cnodes.iter().zip(&loops) {
        if !c.is_group || own.is_empty() {
            continue;
        }
        let reach = own.iter().fold(0.0, |reach, lp| js::max(reach, edge_labels[lp.edge].width));
        layout_width = js::max(layout_width, c.x + c.w / 2.0 + MARKER_LENGTH + LOOP * 0.75 + 10.0 + reach);
    }

    let title = title_label(model.title.as_deref(), measurer, size, 4000.0);
    let title_height = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };
    let inner = js::max(layout_width, title.width);
    let ox = pad + (inner - layout_width) / 2.0;
    let oy = pad + title_height;
    shift_layout(&mut cnodes, &mut cedges, ox, oy);
    let width = (inner + 2.0 * pad).ceil();
    let height = (layout.height + title_height + 2.0 * pad).ceil();
    let mut links: Vec<LinkInfo> = Vec::new();

    let mut crossings = Crossings::default();
    if cnodes.iter().any(|c| c.is_group) {
        for e in &cedges {
            crossings.mark(&e.route);
        }
    }

    let mut clusters = String::new();
    let mut fills: Vec<Fill> = Vec::new();
    let mut nodes_out = String::new();
    for ((view, c), node) in views.iter_mut().zip(&cnodes).zip(&nodes) {
        let raw = &node.css_classes;
        let raw = raw.strip_prefix("default").map_or(raw.as_str(), |rest| {
            js::char_at(rest, 0).filter(|&c| js::is_space(c)).map_or(rest, |space| &rest[space.len_utf8()..])
        });
        let classes = class_names(raw);
        let style = &view.style;
        if c.is_group {
            view.w = c.w;
            view.h = c.h;
            let x = c.x - c.w / 2.0;
            let y = c.y - c.h / 2.0;
            let title_x = crossings.title_x(c, view.label.width, GROUP_PAD);
            if paints(&style.shape) {
                fills.push(Fill { area: [x, y, x + c.w, y + c.h], shape: style.shape.clone() });
            }
            put!(
                clusters,
                r#"<g class="pele-cluster{classes}" data-id="{}"><rect x="{}" y="{}" width="{}" height="{}" fill="var(--_a)"{} stroke="var(--_b)"{}/>{}</g>"#,
                esc_text(&node.id),
                num(x),
                num(y),
                num(c.w),
                num(c.h),
                if sets_fill(&style.shape) { "" } else { r#" fill-opacity="0.5""# },
                rounded(&style.shape),
                label_svg(
                    &view.label,
                    title_x,
                    y + 8.0 + view.label.height / 2.0,
                    &text!(r#" class="pele-cluster-label"{}{}"#, ink_fill(&style.shape, &style.text, Some("var(--_m)")), style.text),
                    icons
                )
            );
            continue;
        }

        let (w, h) = (view.w, view.h);
        let x0 = -w / 2.0;
        let y0 = -h / 2.0;
        let text = &style.text;
        let color = ink_fill(&style.shape, &style.text, None);
        let muted = if color.is_empty() { r#" fill="var(--_m)""# } else { &color };
        let shape = text!(r#"x="{}" y="{}" width="{}" height="{}""#, num(x0), num(y0), num(w), num(h));
        let name_y = if view.rows.is_empty() { 0.0 } else { y0 + view.head_h / 2.0 };
        let mut name = label_svg(&view.label, 0.0, name_y, &text!(r#" class="pele-label"{color}{text}"#), icons);
        let display = decode_entities(if node.alias.is_empty() { node.label } else { node.alias });
        if (classes.clone() + " ").contains(" internal-link ") && !name.is_empty() && options.links != Some(false) {
            // The name ends up in an href, so it gets the same check as a URL.
            let safe = internal_link(&display, options);
            let target = esc(&display);
            let href = if safe { text!(r#" href="{target}"{}"#, rel_attr(options)) } else { String::new() };
            name = text!(r#"<a class="internal-link"{href} data-href="{target}">{name}</a>"#);
            links.push(LinkInfo { id: node.label.into(), href: display.to_string(), internal: true });
        }

        let body = if view.rows.is_empty() {
            text!("<rect {shape}{}/>{name}", rounded(&text!("{BOX_ATTRS}{}", style.shape)))
        } else {
            let row_line = js::round(view.row_size * 1.5);
            let line_color = style.stroke.as_deref().map_or("var(--_b)".into(), esc);
            let mut stripes = String::new();
            let mut cells = String::new();
            let mut y = y0 + view.head_h;
            for (r, row) in view.rows.iter().enumerate() {
                if r % 2 == 0 {
                    let span = text!(r#"x="{}" width="{}""#, num(x0), num(w));
                    if r == view.rows.len() - 1 {
                        // The last row follows the box's rounded bottom corners: a rounded rect, squared off on top.
                        put!(
                            stripes,
                            r#"<rect {span} y="{}" height="{}"{ROUNDED}/><rect {span} y="{}" height="{}"/>"#,
                            num(y),
                            num(row.h),
                            num(y),
                            num(row.h / 2.0)
                        );
                    } else {
                        put!(stripes, r#"<rect {span} y="{}" height="{}"/>"#, num(y), num(row.h));
                    }
                }
                let baseline = y + ROW_PAD / 2.0 + row_line / 2.0 + view.row_size * 0.35;
                let [kind, attribute, keys, comment] = &row.cells;
                cells += &text_left(kind, x0 + view.cols[0], baseline, &text!(r#" class="pele-er-type"{muted}{text}"#), icons, view.mono);
                cells +=
                    &text_left(attribute, x0 + view.cols[1], baseline, &text!(r#" class="pele-er-name"{color}{text}"#), icons, view.mono);
                cells += &text_left(
                    keys,
                    x0 + view.cols[2],
                    baseline,
                    &text!(r#" class="pele-er-keys" font-size="{}"{muted}{text}"#, js::string(view.key_size)),
                    icons,
                    view.mono,
                );
                cells += &text_left(comment, x0 + view.cols[3], baseline, &text!(r#" class="pele-er-comment"{muted}{text}"#), icons, 0);
                y += row.h;
            }
            let divider_y = num(y0 + view.head_h);
            // Keep row shading light on light fills and dark on dark fills to preserve text contrast.
            let shade = match ink(&style.shape, "") {
                Some(ON_LIGHT) => ON_DARK,
                Some(ON_DARK) => ON_LIGHT,
                _ => "var(--_bg)",
            };
            // Over a fill the diagram chose, the shading is a tint of that fill. The opacity is on the
            // group because the two parts of the last row overlap.
            text!(
                r#"<rect {shape}{}/><g class="pele-er-stripes" fill="{shade}"{}>{stripes}</g><path class="pele-er-divider" d="M{},{divider_y}H{}" stroke="{line_color}"/><rect {shape} fill="none" stroke="var(--_b)"{}/>{name}<g class="pele-er-attributes" font-size="{}">{cells}</g>"#,
                rounded(&text!("{BOX_ATTRS}{}", style.shape)),
                if style.shape.contains("fill:") { r#" opacity="0.6""# } else { "" },
                num(x0),
                num(x0 + w),
                rounded(&style.line),
                js::string(view.row_size)
            )
        };
        put!(
            nodes_out,
            r#"<g class="pele-node pele-entity{classes}" data-id="{}" transform="translate({},{})">{body}</g>"#,
            esc_text(node.label),
            num(c.x),
            num(c.y)
        );
    }

    // Self-relationships share the side they loop out of, squeezed together if it is too short for them.
    for (view, own) in views.iter().zip(&mut loops) {
        if own.is_empty() {
            continue;
        }
        let total: f64 = own.iter().map(|lp| lp.band).sum();
        let scale = js::min(1.0, js::max(if view.below { view.w } else { view.h } - 8.0, 0.0) / total);
        let mut at = (-total * scale) / 2.0;
        for lp in own.iter_mut() {
            lp.band *= scale;
            lp.at = at + lp.band / 2.0;
            at += lp.band;
        }
    }

    let mut edges_out = String::new();
    let mut casings = String::new();
    let mut labels_out = String::new();
    for (i, ce) in cedges.iter_mut().enumerate() {
        let edge = drawn[i];
        let label = &edge_labels[i];
        let (d, mut start, mut end);
        if let Some((node, k)) = loop_of[i] {
            let lp = &loops[node][k];
            let c = &cnodes[ce.src];
            let view = &views[ce.src];
            let spread = js::max(js::min(lp.band / 2.0 - 6.0, 13.0), 1.0);
            let far = MARKER_LENGTH + LOOP * 0.75 + 6.0;
            if view.below {
                let x = c.x + lp.at;
                let y = c.y + view.h / 2.0;
                let turn = num(y + MARKER_LENGTH);
                let out = num(y + MARKER_LENGTH + LOOP);
                d = text!(
                    "M{},{}V{turn}C{},{out} {},{out} {},{turn}V{}",
                    num(x - spread),
                    num(y),
                    num(x - spread),
                    num(x + spread),
                    num(x + spread),
                    num(y)
                );
                start = er_marker(edge.start_type, x - spread, y, 0.0, -1.0);
                end = er_marker(edge.end_type, x + spread, y, 0.0, -1.0);
                ce.label_x = x;
                ce.label_y = y + far + label.height / 2.0;
            } else {
                let x = c.x + view.w / 2.0;
                let y = c.y + lp.at;
                let turn = num(x + MARKER_LENGTH);
                let out = num(x + MARKER_LENGTH + LOOP);
                d = text!(
                    "M{},{}H{turn}C{out},{} {out},{} {turn},{}H{}",
                    num(x),
                    num(y - spread),
                    num(y - spread),
                    num(y + spread),
                    num(y + spread),
                    num(x)
                );
                start = er_marker(edge.start_type, x, y - spread, -1.0, 0.0);
                end = er_marker(edge.end_type, x, y + spread, -1.0, 0.0);
                ce.label_x = x + far + label.width / 2.0;
                ce.label_y = y;
            }
        } else {
            let mut route = straighten(&ce.route);
            if route.len() < 2 {
                continue;
            }
            let last = route.len() - 1;
            inset(&mut route[0], &views[ce.src], &cnodes[ce.src]);
            inset(&mut route[last], &views[ce.dst], &cnodes[ce.dst]);
            // A curve stops short of each box so that the marker sits on a straight run of line.
            let dx = (route[last][0] - route[0][0]).abs();
            let dy = (route[last][1] - route[0][1]).abs();
            let direct = route.len() == 2 && (dx < 0.01 || dy < 0.01 || js::hypot(dx, dy) <= 3.0 * MARKER_LENGTH);
            let stub = if direct { 0.0 } else { MARKER_LENGTH };
            let path = route_path(&route, None, (stub, stub), (own_reach(stub), own_reach(stub)));
            d = if stub > 0.0 {
                text!("M{},{}L{}L{},{}", num(path.sx), num(path.sy), &path.d[1..], num(path.ex), num(path.ey))
            } else {
                path.d.clone()
            };
            start = er_marker(edge.start_type, path.sx, path.sy, path.sdx, path.sdy);
            end = er_marker(edge.end_type, path.ex, path.ey, path.edx, path.edy);
        }
        let under = fill_under(&d, &[], &fills);
        let over = match under {
            Under::Page => None,
            Under::Border => Some(""),
            Under::Fill(fill) => Some(edge_ink(fill, "").unwrap_or("")),
        };
        if over == Some("") {
            casings += &casing(&d, &(start.clone() + &end), "", false);
        }
        if let (Under::Fill(fill), Some(ink)) = (under, over)
            && !ink.is_empty()
        {
            start = hollow_on(&start, fill);
            end = hollow_on(&end, fill);
        }
        let stroke = over.filter(|ink| !ink.is_empty()).map_or(String::new(), |ink| text!(r#" stroke="{ink}""#));
        put!(
            edges_out,
            r#"<g class="pele-edge pele-er-{}" data-id="{}"{stroke}><path d="{d}"{}/>{start}{end}</g>"#,
            if edge.dashed { "non-identifying" } else { "identifying" },
            esc_text(&edge.id),
            if edge.dashed { r#" stroke-dasharray="4 3""# } else { "" }
        );
        if label.width > 0.0 {
            labels_out += &edge_label_svg(&edge.id, label, ce.label_x, ce.label_y, "", icons);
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
        put!(content, r#"<g class="pele-edge-labels" font-size="{}">{labels_out}</g>"#, js::string(small_size));
    }
    put!(content, r#"<g class="pele-nodes">{nodes_out}</g>"#);
    let svg = svg_document("er", width, height, size, options, &model.acc, &content);
    Rendered { svg, width, height, links }
}
