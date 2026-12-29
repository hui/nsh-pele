use super::graph::{FLOW_SLOT, Kind, build_agent_graph};
use crate::diagrams::common::fit_width::{runs_across, turn_to_fit};
use crate::diagrams::flowchart::FlowDb;
use crate::diagrams::flowchart::db::Stroke;
use crate::diagrams::flowchart::graph::{GraphEdge, GraphNode};
use crate::error::Result;
use crate::js;
use crate::layout::compound::{CEdge, CNode, Dir, compound_layout, inherit_crossed_directions, shift_layout};
use crate::layout::layered::LayeredOptions;
use crate::svg::builder::{esc, esc_text, label_svg, num};
use crate::svg::cluster::Crossings;
use crate::svg::edges::{
    EdgePath, Fill, Loop, Over, casings_svg, edge_casing, edge_label_svg, marker, marker_trim, over_fills, own_reach, route_path,
};
use crate::svg::ink::{ink_fill, paints};
use crate::svg::root::svg_document;
use crate::svg::shapes::{PAD_X, PAD_Y, draw_shape, inset_route, shape_size};
use crate::svg::theme::{ResolvedStyle, class_names, resolve_style, rounded, series_color, sets_fill};
use crate::svg::title::{TITLE_ATTRS, title_label};
use crate::text::entities::decode_entities;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::style;
use crate::types::{LinkInfo, RenderOptions, Rendered};
use crate::util::url::{internal_link, linked, rel_attr};
use crate::value::Config;
use crate::util::hash::HashMap;

const NODE_SEP: f64 = 40.0;
const EDGE_SEP: f64 = 16.0;
const RANK_SEP: f64 = 48.0;
const GROUP_PAD: f64 = 20.0;
const LOOP: f64 = 26.0;
// The room for the dots that mark a collapsed flow.
const DOTS: f64 = 14.0;

struct NodeView<'a> {
    node: &'a GraphNode,
    kind: Option<Kind>,
    style: ResolvedStyle,
    label: Label,
    w: f64,
    h: f64,
    dy: f64,
}

pub fn render_agentflow(db: &FlowDb, config: &Config, options: &RenderOptions) -> Result<Rendered> {
    let fitted = |down: bool| Ok(draw(db, config, options, down));
    if runs_across(Some(&db.direction)) { turn_to_fit(options, fitted) } else { fitted(false) }
}

// A palette color as an outline with a light wash of the same color inside.
// A fill the author set replaces the wash and stays opaque.
fn tint(slot: usize, wash: &str, style: &ResolvedStyle) -> String {
    let color = series_color(slot);
    let wash = if sets_fill(&style.shape) { String::new() } else { text!(r#" fill-opacity="{wash}""#) };
    text!(r#" fill="{color}"{wash} stroke="{color}"{}"#, style.shape)
}

fn flow_rect(x: f64, y: f64, w: f64, h: f64, style: &ResolvedStyle) -> String {
    let attrs = rounded(&tint(FLOW_SLOT, "0.06", style));
    text!(r#"<rect x="{}" y="{}" width="{}" height="{}"{attrs}/>"#, num(x), num(y), num(w), num(h))
}

// A collapsed flow: its frame, with three dots under a line.
fn collapsed_flow(w: f64, h: f64, style: &ResolvedStyle) -> String {
    let color = series_color(FLOW_SLOT);
    let line = h / 2.0 - DOTS - 2.0;
    let y = num(line + (DOTS + 2.0) / 2.0);
    let dots = [-9.0, 0.0, 9.0].map(|x| text!("M{},{y}a1.75,1.75 0 1 0 3.5,0a1.75,1.75 0 1 0 -3.5,0Z", num(x - 1.75))).concat();
    text!(
        r#"{}<path d="M{},{}H{}" fill="none" stroke="{color}" stroke-dasharray="3 3"{}/><path class="pele-collapsed-mark" d="{dots}" fill="{color}" stroke="none"/>"#,
        flow_rect(-w / 2.0, -h / 2.0, w, h, style),
        num(-w / 2.0 + 10.0),
        num(line),
        num(w / 2.0 - 10.0),
        style.line
    )
}

// The groups around a node, from the inside out.
fn around(cnodes: &[CNode], i: usize) -> impl Iterator<Item = usize> {
    std::iter::successors(cnodes[i].parent, |&p| cnodes[p].parent).take(cnodes.len())
}

// Whether another node is in the way of a straight line to or from node `own`.
fn blocked(cnodes: &[CNode], own: usize, [[ax, ay, _], [bx, by, _]]: [[f64; 3]; 2]) -> bool {
    cnodes.iter().enumerate().any(|(k, c)| {
        k != own
            && !c.is_group
            && c.x + c.w / 2.0 > ax.min(bx) - 1.0
            && c.x - c.w / 2.0 < ax.max(bx) + 1.0
            && c.y + c.h / 2.0 > ay.min(by) - 1.0
            && c.y - c.h / 2.0 < ay.max(by) + 1.0
    })
}

// An edge between a node and a container around it runs straight between the node and the
// container's border: out along the flow, or in against it. If another node is in the way it
// takes a side instead, and failing that the far end.
fn held_route(cnodes: &[CNode], node: usize, group: usize, out: bool, flow: Dir, careful: bool) -> [[f64; 3]; 2] {
    let (n, g) = (&cnodes[node], &cnodes[group]);
    // The side a flow runs toward, with sides numbered clockwise from the top.
    let end = match flow {
        Dir::BT => 0,
        Dir::LR => 1,
        Dir::TB => 2,
        Dir::RL => 3,
    };
    let first = if out { end } else { (end + 2) % 4 };
    let toward = |side: usize| {
        let sign = if side == 0 || side == 3 { -1.0 } else { 1.0 };
        let (from, to) = if side.is_multiple_of(2) {
            ([n.x, n.y + (sign * n.h) / 2.0, 0.0], [n.x, g.y + (sign * g.h) / 2.0, 0.0])
        } else {
            ([n.x + (sign * n.w) / 2.0, n.y, 1.0], [g.x + (sign * g.w) / 2.0, n.y, 1.0])
        };
        if out { [from, to] } else { [to, from] }
    };
    let route = toward(first);
    if !careful || !blocked(cnodes, node, route) {
        return route;
    }
    [1, 3, 2].map(|turn| toward((first + turn) % 4)).into_iter().find(|&other| !blocked(cnodes, node, other)).unwrap_or(route)
}

#[derive(Default)]
struct EdgesOut {
    casings: String,
    edges: String,
    labels: String,
}

impl EdgesOut {
    fn put(&mut self, edge: &GraphEdge, label: &Label, path: &EdgePath, (x, y): (f64, f64), fills: &[Fill], options: &RenderOptions) {
        let style = resolve_style(&edge.styles);
        let end = edge.arrows.1;
        let (color, stroke) = match over_fills(&path.d, &[[path.ex, path.ey]], fills, &style.line) {
            Over::Ink(ink) => (ink.into(), text!(r#" stroke="{ink}""#)),
            over => {
                if over == Over::Casing {
                    self.casings += &edge_casing(path, "none", end, &style.line, false);
                }
                let own = style.stroke.as_deref().filter(|stroke| !stroke.is_empty());
                (own.map_or("var(--_l)".into(), esc), String::new())
            }
        };
        let dotted = edge.stroke == Stroke::Dotted;
        put!(
            self.edges,
            r#"<g class="pele-edge pele-edge-{}" data-id="{}"{stroke}{}><path d="{}"{}/>{}</g>"#,
            match end {
                _ if dotted => "reference",
                "arrow_cross" => "failure",
                _ => "sequence",
            },
            esc_text(&edge.id),
            style.line,
            path.d,
            if dotted { r#" stroke-dasharray="3 4""# } else { "" },
            marker(end, (path.ex, path.ey), (path.edx, path.edy), &color, "none")
        );
        if label.width > 0.0 {
            self.labels += &edge_label_svg(&edge.id, label, x, y, &style.text, options.icons.as_ref());
        }
    }
}

// `turned` draws a diagram that runs across as one that runs down.
fn draw(db: &FlowDb, config: &Config, options: &RenderOptions, turned: bool) -> Rendered {
    let (nodes, edges) = build_agent_graph(db, config.object("flowchart").and_then(|flow| flow.str("curve")));
    let own = config.object("agentflow");
    let number = |key: &str, fallback: f64| {
        own.and_then(|own| own.number(key)).filter(|&value| value > 0.0).map_or(fallback, |value| value.min(2000.0))
    };
    let size = options.font_size.unwrap_or(16.0);
    let edge_size = js::round(size * 0.875);
    let measurer = options.measurer();
    let measurer = &*measurer;
    let wrap_width = number("wrappingWidth", 120.0);
    let min_width = number("minNodeWidth", 120.0);
    let pad = options.padding.unwrap_or(8.0);
    let icons = options.icons.as_ref();

    let index: HashMap<&str, usize> = nodes.iter().enumerate().map(|(i, (node, _))| (node.id.as_str(), i)).collect();
    let mut views: Vec<NodeView> = Vec::with_capacity(nodes.len());
    let mut cnodes: Vec<CNode> = Vec::with_capacity(nodes.len());
    for (node, kind) in &nodes {
        let style = resolve_style(&node.styles);
        let text_style = if style.bold { style::BOLD } else { 0 } | if style.italic { style::ITALIC } else { 0 };
        let width = if node.is_group { 4000.0 } else { wrap_width };
        let label = layout_label(&node.label.text, node.label.markdown, measurer, style.font_size.unwrap_or(size), width, text_style);
        let (w, h, dy) = if node.is_group {
            (0.0, 0.0, 0.0)
        } else if kind.is_none() {
            (js::max(label.width, min_width) + 2.0 * PAD_X, label.height + 2.0 * PAD_Y + DOTS, -DOTS / 2.0)
        } else {
            // A diamond grows twice as fast as its label, so it keeps the label's own width.
            let width = if node.shape == "diam" { label.width } else { js::max(label.width, min_width) };
            let size = shape_size(node.shape, width, label.height);
            (size.w, size.h, size.dy)
        };
        let parent = node.parent.as_deref().and_then(|parent| index.get(parent)).copied();
        let mut c = CNode { seq: views.len(), ..CNode::new(w, h, parent) };
        if node.is_group {
            c.is_group = true;
            c.dir = node.dir;
            c.pad_x = GROUP_PAD;
            c.pad_top = if label.height > 0.0 { label.height + 16.0 } else { GROUP_PAD };
            c.pad_bottom = GROUP_PAD;
            c.min_w = label.width + 2.0 * GROUP_PAD - 12.0;
        }
        views.push(NodeView { node, kind: *kind, style, label, w, h, dy });
        cnodes.push(c);
    }
    let ends = |edge: &GraphEdge| Some((*index.get(edge.start.as_str())?, *index.get(edge.end.as_str())?));
    inherit_crossed_directions(&mut cnodes, edges.iter().filter_map(ends));

    let root_dir = if turned { Dir::TB } else { Dir::named(&db.direction) };
    // The direction of the level each node sits in.
    let flow_of: Vec<Dir> =
        (0..cnodes.len()).map(|i| around(&cnodes, i).find_map(|p| cnodes[p].dir).unwrap_or(root_dir)).collect();

    let mut cedges: Vec<CEdge> = Vec::with_capacity(edges.len());
    let mut drawn: Vec<(&GraphEdge, Label)> = Vec::with_capacity(edges.len());
    // Edges between a node and a container around it. The layout has no place for them, so they
    // are drawn afterwards, between the node and the container's border.
    let mut held: Vec<(&GraphEdge, Label, usize, usize)> = Vec::new();
    for edge in &edges {
        let Some((src, dst)) = ends(edge) else { continue };
        let label = layout_label(&edge.label.text, edge.label.markdown, measurer, edge_size, wrap_width, 0);
        if around(&cnodes, dst).any(|p| p == src) || around(&cnodes, src).any(|p| p == dst) {
            held.push((edge, label, src, dst));
            continue;
        }
        let room = |size: f64, gap: f64| if size > 0.0 { size + gap } else { 0.0 };
        if src == dst {
            // A self-loop sits beside the node, across the flow, and the node's box grows to hold it.
            if flow_of[src].is_vertical() {
                cnodes[src].w += 2.0 * (LOOP + room(label.width, 12.0));
            } else {
                cnodes[src].h += 2.0 * (LOOP + room(label.height, 8.0));
            }
        }
        let (label_w, label_h) = (room(label.width, 12.0), room(label.height, 4.0));
        cedges.push(CEdge { src, dst, minlen: edge.length, label_w, label_h, ..CEdge::default() });
        drawn.push((edge, label));
    }

    let layout_options = LayeredOptions {
        node_sep: number("nodeSpacing", NODE_SEP),
        edge_sep: EDGE_SEP,
        rank_sep: number("rankSpacing", RANK_SEP),
        port_sep: 20.0,
        ..LayeredOptions::default()
    };
    let layout = compound_layout(&mut cnodes, &mut cedges, root_dir, &layout_options);

    let title = title_label(db.title.as_deref(), measurer, size, 4000.0);
    let title_height = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };
    let inner = js::max(layout.width, title.width);
    shift_layout(&mut cnodes, &mut cedges, pad + (inner - layout.width) / 2.0, pad + title_height);
    let width = (inner + 2.0 * pad).ceil();
    let height = (layout.height + title_height + 2.0 * pad).ceil();
    let mut links: Vec<LinkInfo> = Vec::new();

    let careful = held.len() * cnodes.len() < 2_000_000;
    let held_routes: Vec<[[f64; 3]; 2]> = held
        .iter()
        .map(|&(_, _, src, dst)| {
            let out = around(&cnodes, src).any(|p| p == dst);
            let (node, group) = if out { (src, dst) } else { (dst, src) };
            held_route(&cnodes, node, group, out, cnodes[group].dir.unwrap_or(flow_of[group]), careful)
        })
        .collect();

    let mut crossings = Crossings::default();
    if cnodes.iter().any(|c| c.is_group) {
        cedges.iter().for_each(|e| crossings.mark(&e.route));
        held_routes.iter().for_each(|route| crossings.mark(route));
    }

    let mut clusters = String::new();
    let mut nodes_out = String::new();
    let mut fills: Vec<Fill> = Vec::new();
    for (view, c) in views.iter().zip(&cnodes) {
        let NodeView { node, kind, style, label, w, h, dy } = view;
        let (x, y) = (c.x, c.y);
        let given = node.classes.strip_prefix("default").map_or(node.classes.as_str(), |rest| rest.strip_prefix(js::is_space).unwrap_or(rest));
        let classes = class_names(given);
        let id = esc_text(&node.id);
        if c.is_group {
            let (left, top) = (x - c.w / 2.0, y - c.h / 2.0);
            if paints(&style.shape) {
                fills.push(Fill { area: [left, top, x + c.w / 2.0, y + c.h / 2.0], shape: style.shape.clone() });
            }
            let title_x = crossings.title_x(c, label.width, GROUP_PAD);
            let ink = ink_fill(&style.shape, &style.text, Some("var(--_m)"));
            let attrs = text!(r#" class="pele-cluster-label"{ink}{}"#, style.text);
            put!(
                clusters,
                r#"<g class="pele-cluster pele-flow{classes}" data-id="{id}">{}{}</g>"#,
                flow_rect(left, top, c.w, c.h, style),
                label_svg(label, title_x, top + 8.0 + label.height / 2.0, &attrs, icons)
            );
            continue;
        }

        let (figure, names) = match *kind {
            None => (collapsed_flow(*w, *h, style), "collapsed".to_string()),
            Some(kind) => {
                let line = text!(r#" stroke="{}"{}"#, series_color(kind as usize), style.line);
                let figure = draw_shape(node.shape, *w, *h, &tint(kind as usize, "0.14", style), &line);
                (figure, text!("{} pele-kind-{}", node.shape, kind.name()))
            }
        };
        let ink = ink_fill(&style.shape, &style.text, None);
        let mut text = label_svg(label, 0.0, *dy, &text!(r#" class="pele-label"{ink}{}"#, style.text), icons);
        if classes.split(' ').any(|class| class == "internal-link") && !node.label.text.is_empty() && options.links != Some(false) {
            // The label is a note name, but it still ends up in an href, so it gets the same check as a URL.
            let name = decode_entities(&node.label.text);
            let target = esc(&name);
            let href = if internal_link(&name, options) { text!(r#" href="{target}"{}"#, rel_attr(options)) } else { String::new() };
            text = text!(r#"<a class="internal-link"{href} data-href="{target}">{text}</a>"#);
            links.push(LinkInfo { id: node.id.clone(), href: name.clone().into_owned(), internal: true });
        }
        let mut body = figure + &text;
        if let Some(tooltip) = node.tooltip.as_deref().filter(|tooltip| !tooltip.is_empty()) {
            body = text!("<title>{}</title>{body}", esc_text(tooltip));
        }
        if let Some(link) = &node.link {
            let target = node.link_target.as_ref().map_or(String::new(), |target| text!(r#" target="{}""#, esc(target)));
            body = linked(body, link, &node.id, &mut links, options, &target);
        }
        put!(
            nodes_out,
            r#"<g class="pele-node pele-shape-{names}{classes}" data-id="{id}" transform="translate({},{})">{body}</g>"#,
            num(x),
            num(y)
        );
    }

    let mut out = EdgesOut::default();
    let mut loops = vec![0; views.len()];
    let inset = |point: Option<&mut [f64; 3]>, node: usize| {
        if let Some(point) = point {
            inset_route(point, views[node].node.shape, views[node].w, views[node].h, &cnodes[node]);
        }
    };
    for (ce, (edge, label)) in cedges.iter().zip(&drawn) {
        let trim = marker_trim(edge.arrows.1);
        let (path, at) = if ce.src == ce.dst {
            let (view, c, k) = (&views[ce.src], &cnodes[ce.src], loops[ce.src]);
            loops[ce.src] += 1;
            let sideways = !flow_of[ce.src].is_vertical();
            Loop { x: c.x, y: c.y, w: view.w, h: view.h, k, sideways, base: LOOP, trim }.path(ce.label_w, ce.label_h)
        } else {
            let mut route = ce.route.clone();
            inset(route.first_mut(), ce.src);
            inset(route.last_mut(), ce.dst);
            (route_path(&route, edge.curve.as_deref(), (0.0, trim), (0.0, own_reach(trim))), (ce.label_x, ce.label_y))
        };
        out.put(edge, label, &path, at, &fills, options);
    }
    for ((edge, label, src, dst), mut route) in held.iter().zip(held_routes) {
        let [[ax, ay, _], [bx, by, _]] = route;
        inset(route.first_mut(), *src);
        inset(route.last_mut(), *dst);
        let trim = marker_trim(edge.arrows.1);
        let path = route_path(&route, Some("linear"), (0.0, trim), (0.0, own_reach(trim)));
        out.put(edge, label, &path, ((ax + bx) / 2.0, (ay + by) / 2.0), &fills, options);
    }

    let group = |open: &str, body: &str| if body.is_empty() { String::new() } else { text!("<g {open}>{body}</g>") };
    let content = [
        label_svg(&title, width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None),
        group(r#"class="pele-clusters""#, &clusters),
        casings_svg(&out.casings),
        group(r#"class="pele-edges" fill="none" stroke="var(--_l)" stroke-linecap="round""#, &out.edges),
        group(&text!(r#"class="pele-edge-labels" font-size="{}""#, js::string(edge_size)), &out.labels),
        text!(r#"<g class="pele-nodes">{nodes_out}</g>"#),
    ]
    .concat();
    let svg = svg_document("agentflow", width, height, size, options, &db.accessible, &content);
    Rendered { svg, width, height, links }
}
