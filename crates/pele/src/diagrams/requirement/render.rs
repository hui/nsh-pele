use super::RequirementDiagram;
use crate::diagrams::common::fit_width::{runs_across, turn_to_fit};
use crate::error::Result;
use crate::js;
use crate::layout::compound::{CEdge, CNode, Dir, compound_layout};
use crate::layout::layered::LayeredOptions;
use crate::svg::builder::{esc, esc_text, label_svg, num, shared_style, span_style, text_style};
use crate::svg::edges::{EdgePath, edge_label_svg, own_reach, route_path};
use crate::svg::ink::ink_fill;
use crate::svg::root::svg_document;
use crate::svg::theme::{ResolvedStyle, class_names, resolve_style, rounded};
use crate::svg::title::{TITLE_ATTRS, title_label};
use crate::text::label::{Label, has_math, label_line, layout_label, line_middle};
use crate::text::measurer::{TextMeasurer, style as bits};
use crate::types::{RenderOptions, Rendered};
use crate::util::hash::HashMap;

const NODE_SEP: f64 = 40.0;
const EDGE_SEP: f64 = 16.0;
const RANK_SEP: f64 = 56.0;
const PAD_X: f64 = 14.0;
const PAD_Y: f64 = 10.0;
const ROW_GAP: f64 = 2.0;
const COLUMN_GAP: f64 = 12.0;
const MIN_WIDTH: f64 = 120.0;
const NAME_WRAP: f64 = 280.0;
const VALUE_WRAP: f64 = 240.0;
const LOOP: f64 = 26.0;
const CONTAINS_RADIUS: f64 = 6.0;
const ARROW_LENGTH: f64 = 9.0;
const ARROW_HALF: f64 = 4.5;
const END_STEP: f64 = 28.0;
const END_MARGIN: f64 = 14.0;

struct Row {
    key: Label,
    value: Label,
    height: f64,
}

struct NodeView<'a> {
    id: &'a str,
    requirement: bool,
    classes: String,
    style: ResolvedStyle,
    kind: Label,
    name: Label,
    rows: Vec<Row>,
    key_width: f64,
    head_height: f64,
    w: f64,
    h: f64,
}

// Adds bold or italic to a whole label after its markdown is read, since emphasis markers only
// toggle styles the label does not start with.
fn restyle(mut label: Label, add: u32, measurer: &dyn TextMeasurer) -> Label {
    if add == 0 || label.lines.is_empty() {
        return label;
    }
    let mut width = 0.0;
    let mut widths = Vec::with_capacity(label.lines.len());
    for line in &mut label.lines {
        let mut total = 0.0;
        for span in line.iter_mut() {
            span.style |= add;
            if span.is_text() {
                span.width = measurer.width(&span.text, label.size, span.style);
            }
            total += span.width;
        }
        widths.push(total);
        if total > width {
            width = total;
        }
    }
    label.widths = widths;
    label.width = width;
    label
}

// Writes a measured label with its lines starting at x, the first line's box starting at top.
fn start_text(label: &Label, x: f64, top: f64, attrs: &str) -> String {
    let shared = shared_style(label);
    let mut body = String::new();
    let mut math = String::new();
    for (i, line) in label.lines.iter().enumerate() {
        let middle = top + line_middle(label, i);
        if has_math(line) {
            math += &label_svg(&label_line(label, i), x + label.widths[i] / 2.0, middle, attrs, None);
            continue;
        }
        let y = middle + label.size * 0.35;
        let mut first = true;
        for span in line {
            if span.icon.is_some() || span.text.is_empty() {
                continue;
            }
            let at = if first { text!(r#" x="{}" y="{}""#, num(x), num(y)) } else { String::new() };
            put!(body, "<tspan{at}{}>{}</tspan>", span_style(span.style & !shared), esc(&span.text));
            first = false;
        }
    }
    let text = if body.is_empty() {
        String::new()
    } else {
        text!(r#"<text{} text-anchor="start" xml:space="preserve">{body}</text>"#, text_style(attrs, shared))
    };
    text + &math
}

// The containment mark: a circled plus whose rim touches (x, y), where (dx, dy) points at the node.
fn contains_marker(x: f64, y: f64, dx: f64, dy: f64) -> String {
    let r = CONTAINS_RADIUS;
    let cx = x - dx * r;
    let cy = y - dy * r;
    text!(
        r#"<circle class="pele-marker" cx="{}" cy="{}" r="{}"/><path class="pele-marker" d="M{},{}L{},{}M{},{}L{},{}"/>"#,
        num(cx),
        num(cy),
        js::string(r),
        num(cx - dx * r),
        num(cy - dy * r),
        num(cx + dx * r),
        num(cy + dy * r),
        num(cx + dy * r),
        num(cy - dx * r),
        num(cx - dy * r),
        num(cy + dx * r)
    )
}

// An open arrowhead with its tip at (x, y), pointing along (dx, dy).
fn arrow_marker(x: f64, y: f64, dx: f64, dy: f64) -> String {
    let bx = x - dx * ARROW_LENGTH;
    let by = y - dy * ARROW_LENGTH;
    text!(
        r#"<path class="pele-marker" d="M{},{}L{},{}L{},{}" stroke-linejoin="round"/>"#,
        num(bx - dy * ARROW_HALF),
        num(by + dx * ARROW_HALF),
        num(x),
        num(y),
        num(bx + dy * ARROW_HALF),
        num(by - dx * ARROW_HALF)
    )
}

// An end of an edge on a side of a node: the edge, its point, and where the edge heads from there.
type End = (usize, usize, f64);

// The layout attaches every edge to the middle of a node's side. Ends that share a side are
// spread along it, in the order of where they head, so their markers do not sit on each other.
fn spread_ends(cnodes: &[CNode], cedges: &mut [CEdge], views: &[NodeView]) {
    let mut sides: Vec<((usize, usize), Vec<End>)> = Vec::new();
    let mut side_at: HashMap<(usize, usize), usize> = HashMap::default();
    for (e, edge) in cedges.iter().enumerate() {
        let route = &edge.route;
        if edge.src == edge.dst || route.len() < 2 {
            continue;
        }
        for at in [0, route.len() - 1] {
            let node = if at == 0 { edge.src } else { edge.dst };
            let c = &cnodes[node];
            let dx = route[at][0] - c.x;
            let dy = route[at][1] - c.y;
            let next = if at == 0 { 1 } else { at - 1 };
            let side = if (dy.abs() - c.h / 2.0).abs() < 0.5 {
                if dy < 0.0 { 0 } else { 2 }
            } else if (dx.abs() - c.w / 2.0).abs() < 0.5 {
                if dx < 0.0 { 3 } else { 1 }
            } else {
                continue;
            };
            let end = (e, at, route[next][side % 2]);
            match side_at.get(&(node, side)) {
                Some(&k) => sides[k].1.push(end),
                None => {
                    side_at.insert((node, side), sides.len());
                    sides.push(((node, side), vec![end]));
                }
            }
        }
    }
    for ((node, side), mut list) in sides {
        if list.len() < 2 {
            continue;
        }
        let vertical = side % 2 == 1;
        let span = if vertical { views[node].h } else { views[node].w } - 2.0 * END_MARGIN;
        let step = js::max(0.0, js::min(END_STEP, span / (list.len() - 1) as f64));
        list.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
        let count = list.len() as f64;
        for (j, &(e, at, _)) in list.iter().enumerate() {
            let offset = (j as f64 - (count - 1.0) / 2.0) * step;
            if vertical {
                cedges[e].route[at][1] = cnodes[node].y + offset;
            } else {
                cedges[e].route[at][0] = cnodes[node].x + offset;
            }
        }
    }
}

pub fn render_requirement(model: &RequirementDiagram, options: &RenderOptions) -> Result<Rendered> {
    if !runs_across(Some(model.direction)) {
        return Ok(draw(model, options, false));
    }
    turn_to_fit(options, |down| Ok(draw(model, options, down)))
}

// `turned` draws a diagram that runs across as one that runs down.
fn draw(model: &RequirementDiagram, options: &RenderOptions, turned: bool) -> Rendered {
    let size = options.font_size.unwrap_or(16.0);
    let small = js::round(size * 0.875);
    let measurer = options.measurer();
    let measurer = measurer.as_ref();
    let pad = options.padding.unwrap_or(8.0);

    // The nodes to lay out: requirements first, then elements, as Mermaid orders them.
    let requirements = model.requirements.iter().map(|r| {
        let fields = vec![("ID", r.id.as_str()), ("Text", &r.text), ("Risk", &r.risk), ("Verification", &r.verify_method)];
        (r.name.as_str(), Some(r.kind), fields, &r.styled)
    });
    let elements =
        model.elements.iter().map(|e| (e.name.as_str(), None, vec![("Type", e.kind.as_str()), ("Doc Ref", &e.doc_ref)], &e.styled));

    let mut index: HashMap<&str, usize> = HashMap::default();
    let mut views: Vec<NodeView> = Vec::new();
    let mut cnodes: Vec<CNode> = Vec::new();
    for (id, kind, fields, styled) in requirements.chain(elements) {
        let style = resolve_style(&styled.css_styles);
        let base = if style.bold { bits::BOLD } else { 0 } | if style.italic { bits::ITALIC } else { 0 };
        let name_size = style.font_size.unwrap_or(size);
        let body_size = style.font_size.unwrap_or(small);
        let kind_label =
            restyle(layout_label(&text!("«{}»", kind.unwrap_or("Element")), false, measurer, body_size, 4000.0, 0), base, measurer);
        let name = restyle(layout_label(id, true, measurer, name_size, NAME_WRAP, 0), base | bits::BOLD, measurer);
        let mut rows = Vec::new();
        let mut key_width: f64 = 0.0;
        let mut value_width: f64 = 0.0;
        let mut body_height = 0.0;
        for (label, text) in fields {
            if text.is_empty() {
                continue;
            }
            let key = restyle(layout_label(label, false, measurer, body_size, 4000.0, 0), base, measurer);
            let value = restyle(layout_label(text, true, measurer, body_size, VALUE_WRAP, 0), base, measurer);
            let height = js::max(key.height, value.height);
            key_width = js::max(key_width, key.width);
            value_width = js::max(value_width, value.width);
            body_height += height + ROW_GAP;
            rows.push(Row { key, value, height });
        }
        if !rows.is_empty() {
            body_height += 2.0 * PAD_Y - ROW_GAP;
        }
        let head_height = 2.0 * PAD_Y + kind_label.height + name.height;
        let w = js::max(
            js::max(MIN_WIDTH, js::max(kind_label.width, name.width) + 2.0 * PAD_X),
            if rows.is_empty() { 0.0 } else { key_width + COLUMN_GAP + value_width + 2.0 * PAD_X },
        );
        // A requirement and an element may share a name; relationships then go to the requirement.
        index.entry(id).or_insert(views.len());
        let mut c = CNode::new(w, head_height + body_height, None);
        c.seq = views.len();
        cnodes.push(c);
        views.push(NodeView {
            id,
            requirement: kind.is_some(),
            classes: styled.classes.join(" "),
            style,
            kind: kind_label,
            name,
            rows,
            key_width,
            head_height,
            w,
            h: head_height + body_height,
        });
    }

    let root_dir = if turned { Dir::TB } else { Dir::named(model.direction) };
    let sideways = !root_dir.is_vertical();
    let mut cedges: Vec<CEdge> = Vec::new();
    let mut edge_labels: Vec<Label> = Vec::new();
    let mut drawn: Vec<(String, bool)> = Vec::new();
    for (k, relation) in model.relations.iter().enumerate() {
        let (Some(&src), Some(&dst)) = (index.get(relation.src.as_str()), index.get(relation.dst.as_str())) else { continue };
        let label = layout_label(&text!("«{}»", relation.kind), false, measurer, small, 4000.0, 0);
        if src == dst {
            // A self-loop sits beside the node, across the flow, and the node's box grows to hold it.
            if sideways {
                cnodes[src].h += 2.0 * (LOOP + label.height + 8.0);
            } else {
                cnodes[src].w += 2.0 * (LOOP + label.width + 12.0);
            }
        }
        drawn.push((text!("{}-{}-{k}", relation.src, relation.dst), relation.kind == "contains"));
        cedges.push(CEdge { src, dst, minlen: 1, label_w: label.width + 12.0, label_h: label.height + 4.0, ..CEdge::default() });
        edge_labels.push(label);
    }

    let opt = LayeredOptions { node_sep: NODE_SEP, edge_sep: EDGE_SEP, rank_sep: RANK_SEP, port_sep: 20.0, ..LayeredOptions::default() };
    let layout = compound_layout(&mut cnodes, &mut cedges, root_dir, &opt);

    spread_ends(&cnodes, &mut cedges, &views);

    let title = title_label(model.title.as_deref(), measurer, size, 4000.0);
    let title_height = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };
    let inner = js::max(layout.width, title.width);
    let ox = pad + (inner - layout.width) / 2.0;
    let oy = pad + title_height;
    let width = (inner + 2.0 * pad).ceil();
    let height = (layout.height + title_height + 2.0 * pad).ceil();

    let mut nodes_out = String::new();
    for (view, c) in views.iter().zip(&cnodes) {
        let (w, h, style) = (view.w, view.h, &view.style);
        let color = ink_fill(&style.shape, &style.text, None);
        let muted = if color.is_empty() { r#" fill="var(--_m)""# } else { &color };
        let left = -w / 2.0;
        let top = -h / 2.0;
        let mut body = text!(
            r#"<rect x="{}" y="{}" width="{}" height="{}" fill="var(--_s)" stroke="var(--_b)"{}/>"#,
            num(left),
            num(top),
            num(w),
            num(h),
            rounded(&style.shape)
        );
        body += &label_svg(
            &view.kind,
            0.0,
            top + PAD_Y + view.kind.height / 2.0,
            &text!(r#" class="pele-stereotype" font-size="{}"{muted}{}"#, js::string(view.kind.size), style.text),
            None,
        );
        body += &label_svg(
            &view.name,
            0.0,
            top + PAD_Y + view.kind.height + view.name.height / 2.0,
            &text!(r#" class="pele-label" font-size="{}" font-weight="var(--_hw)"{color}{}"#, js::string(view.name.size), style.text),
            None,
        );
        if let Some(first) = view.rows.first() {
            let divider = top + view.head_height;
            put!(body, r#"<path class="pele-divider" d="M{},{}H{}" stroke="var(--_b)"{}/>"#, num(left), num(divider), num(-left), style.line);
            let mut y = divider + PAD_Y;
            let mut rows = String::new();
            for row in &view.rows {
                rows += &start_text(&row.key, left + PAD_X, y, &text!(r#" class="pele-field"{muted}{}"#, style.text));
                rows += &start_text(&row.value, left + PAD_X + view.key_width + COLUMN_GAP, y, &text!(r#" class="pele-value"{color}{}"#, style.text));
                y += row.height + ROW_GAP;
            }
            put!(body, r#"<g class="pele-fields" font-size="{}">{rows}</g>"#, js::string(first.key.size));
        }
        let classes = view.classes.strip_prefix("default").map(|rest| rest.strip_prefix(' ').unwrap_or(rest)).unwrap_or(&view.classes);
        put!(
            nodes_out,
            r#"<g class="pele-node {}{}" data-id="{}" transform="translate({},{})">{body}</g>"#,
            if view.requirement { "pele-requirement" } else { "pele-element" },
            class_names(classes),
            esc_text(view.id),
            num(c.x + ox),
            num(c.y + oy)
        );
    }

    let mut edges_out = String::new();
    let mut labels_out = String::new();
    let mut loop_seen: HashMap<usize, usize> = HashMap::default();
    for ((ce, (id, contains)), label) in cedges.iter().zip(&drawn).zip(&edge_labels) {
        let start_trim = if *contains { 2.0 * CONTAINS_RADIUS } else { 0.0 };
        let mut label_x = ce.label_x + ox;
        let mut label_y = ce.label_y + oy;
        let path = if ce.src == ce.dst {
            let view = &views[ce.src];
            let cx = cnodes[ce.src].x + ox;
            let cy = cnodes[ce.src].y + oy;
            let seen = loop_seen.entry(ce.src).or_insert(0);
            let k = *seen as f64;
            *seen += 1;
            let half = if sideways { view.w } else { view.h } / 2.0;
            let spread = js::min(half - 4.0, 12.0 + k * 6.0);
            let reach = LOOP + k * 8.0;
            // Local frame: `out` points away from the node, `along` runs along its side.
            let at = |out: f64, along: f64| {
                if sideways {
                    text!("{},{}", num(cx + along), num(cy + view.h / 2.0 + out))
                } else {
                    text!("{},{}", num(cx + view.w / 2.0 + out), num(cy + along))
                }
            };
            // A cubic whose control points are this far out peaks at `reach`.
            let pull = reach / 0.75;
            let d = text!("M{}C{} {} {}", at(start_trim, -spread), at(pull, -spread), at(pull, spread), at(0.0, spread));
            if sideways {
                label_x = cx;
                label_y = cy + view.h / 2.0 + reach + 4.0 + ce.label_h / 2.0;
                let side = cy + view.h / 2.0;
                EdgePath { d, sx: cx - spread, sy: side, sdx: 0.0, sdy: -1.0, ex: cx + spread, ey: side, edx: 0.0, edy: -1.0 }
            } else {
                label_x = cx + view.w / 2.0 + reach + 4.0 + ce.label_w / 2.0;
                label_y = cy;
                let side = cx + view.w / 2.0;
                EdgePath { d, sx: side, sy: cy - spread, sdx: -1.0, sdy: 0.0, ex: side, ey: cy + spread, edx: -1.0, edy: 0.0 }
            }
        } else {
            let route: Vec<[f64; 3]> = ce.route.iter().map(|&[x, y, axis]| [x + ox, y + oy, axis]).collect();
            route_path(&route, None, (start_trim, 0.0), (own_reach(start_trim), own_reach(0.0)))
        };
        let marker = if *contains {
            contains_marker(path.sx, path.sy, path.sdx, path.sdy)
        } else {
            arrow_marker(path.ex, path.ey, path.edx, path.edy)
        };
        put!(
            edges_out,
            r#"<g class="pele-edge pele-relationship-{}" data-id="{}"><path d="{}"{}/>{marker}</g>"#,
            if *contains { "contains" } else { "arrow" },
            esc_text(id),
            path.d,
            if *contains { "" } else { r#" stroke-dasharray="5 4""# }
        );
        labels_out += &edge_label_svg(id, label, label_x, label_y, "", None);
    }

    let mut content = label_svg(&title, width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
    if !edges_out.is_empty() {
        put!(content, r#"<g class="pele-edges" fill="none" stroke="var(--_l)" stroke-linecap="round">{edges_out}</g>"#);
    }
    if !labels_out.is_empty() {
        put!(content, r#"<g class="pele-edge-labels" font-size="{}" fill="var(--_m)">{labels_out}</g>"#, js::string(small));
    }
    put!(content, r#"<g class="pele-nodes">{nodes_out}</g>"#);
    let svg = svg_document("requirement", width, height, size, options, &model.acc, &content);
    Rendered { svg, width, height, links: Vec::new() }
}
