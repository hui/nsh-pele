use super::db::{FlowDb, Stroke};
use super::graph::{Frame, GraphEdge, GraphNode, Picture, PictureKind, build_flow_graph};
use crate::diagrams::common::fit_width::{runs_across, tighten, title_room, turn_to_fit};
use crate::error::Result;
use crate::js;
use crate::layout::compound::{CEdge, CNode, Dir, Size, compound_layout, inherit_crossed_directions, shift_layout};
use crate::layout::layered::LayeredOptions;
use crate::svg::builder::{esc, esc_text, icon_svg, label_svg, num};
use crate::svg::cluster::{Crossings, struck_title};
use crate::svg::edges::{
    Fill, Loop, Over, SideReach, casings_svg, edge_casing, edge_label_svg, marker, marker_trim, over_fills, route_path,
};
use crate::svg::ink::{ink_fill, paints};
use crate::svg::root::svg_document;
use crate::svg::shapes::{draw_shape, end_side, inset_route, shape_filled, shape_has_label, shape_size, shape_span};
use crate::svg::theme::{ResolvedStyle, class_names, resolve_style, rounded, sets_fill};
use crate::svg::title::{TITLE_ATTRS, title_label};
use crate::text::entities::decode_entities;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::style;
use crate::types::{IconResolver, LinkInfo, RenderOptions, Rendered};
use crate::util::url::{image_url, internal_link, linked, rel_attr, safe_url};
use crate::value::Config;
use crate::util::hash::HashMap;

const NODE_SEP: f64 = 40.0;
const EDGE_SEP: f64 = 16.0;
const RANK_SEP: f64 = 48.0;
const GROUP_PAD: f64 = 20.0;
const LOOP: f64 = 26.0;
const SHAPE_ATTRS: &str = r#" fill="var(--_s)" stroke="var(--_b)""#;
const LINE_ATTRS: &str = r#" stroke="var(--_b)""#;

/// A diagram type that is a flowchart with a different layout, which draws its top-level groups itself.
pub struct FlowVariant {
    pub kind: &'static str,
    pub prepare: fn(&mut Vec<GraphNode>),
    pub layout: fn(&mut [CNode], &mut [CEdge], Dir, &LayeredOptions, tight: bool) -> Size,
    pub draw_group: fn(&Group, Dir, Option<&IconResolver>) -> String,
    /// The part of such a group that takes its fill, as left, top, right, bottom.
    pub filled_area: fn(&CNode, Dir) -> [f64; 4],
}

/// A group to draw. The classes and id are ready to be written.
#[cfg_attr(not(any(every_diagram, feature = "swimlane")), allow(dead_code))]
pub struct Group<'a> {
    pub node: &'a CNode,
    pub label: &'a Label,
    pub style: &'a ResolvedStyle,
    pub classes: &'a str,
    pub id: &'a str,
}

struct NodeView<'a> {
    node: &'a GraphNode,
    style: ResolvedStyle,
    label: Label,
    w: f64,
    h: f64,
    dy: f64,
}

pub fn render_flowchart(db: &FlowDb, config: &Config, options: &RenderOptions, variant: Option<&FlowVariant>) -> Result<Rendered> {
    let fitted = |down: bool| tighten(options, |tight| Ok(draw(db, config, options, variant, down, tight)));
    if runs_across(Some(&db.direction)) { turn_to_fit(options, fitted) } else { fitted(false) }
}

fn picture_svg(picture: &Picture, h: f64, has_label: bool, shape_style: &str, options: &RenderOptions) -> String {
    let (width, height) = (picture.width, picture.height);
    let top = match (has_label, picture.label_first) {
        (true, true) => h / 2.0 - height,
        (true, false) => -h / 2.0,
        (false, _) => -height / 2.0,
    };
    match &picture.kind {
        PictureKind::Image { url, keep_ratio } => image_url(&safe_url(url), options).map_or(String::new(), |src| {
            text!(
                r#"<image href="{}" x="{}" y="{}" width="{}" height="{}" preserveAspectRatio="{}"/>"#,
                esc(src),
                num(-width / 2.0),
                num(top),
                num(width),
                num(height),
                if *keep_ratio { "xMidYMid meet" } else { "none" }
            )
        }),
        PictureKind::Icon { name, frame } => {
            let frame = match frame {
                Frame::None => String::new(),
                Frame::Circle => text!(
                    r#"<circle cy="{}" r="{}"{SHAPE_ATTRS}{shape_style}/>"#,
                    num(top + height / 2.0),
                    num(height / 2.0)
                ),
                Frame::Square | Frame::Rounded => text!(
                    r#"<rect x="{}" y="{}" width="{side}" height="{side}" rx="{}"{SHAPE_ATTRS}{shape_style}/>"#,
                    num(-height / 2.0),
                    num(top),
                    if *frame == Frame::Rounded { 8 } else { 0 },
                    side = num(height),
                ),
            };
            let glyph = height * 0.6;
            frame + &icon_svg(name, -glyph / 2.0, top + (height - glyph) / 2.0, glyph, options.icons.as_ref())
        }
    }
}

// `turned` draws a flowchart that runs across as one that runs down. `tight` sets nodes closer together.
fn draw(db: &FlowDb, config: &Config, options: &RenderOptions, variant: Option<&FlowVariant>, turned: bool, tight: bool) -> Rendered {
    let group_pad = if tight { 12.0 } else { GROUP_PAD };
    let empty = Config::new();
    let flow = variant.and_then(|variant| config.object(variant.kind)).or_else(|| config.object("flowchart")).unwrap_or(&empty);
    let number = |key: &str, fallback: f64| flow.number(key).filter(|&value| value > 0.0).map_or(fallback, |value| value.min(2000.0));
    let curve = flow.str("curve");
    let (mut nodes, edges) = build_flow_graph(db, curve);
    if let Some(variant) = variant {
        (variant.prepare)(&mut nodes);
    }
    let size = options.font_size.unwrap_or(16.0);
    let edge_size = js::round(size * 0.875);
    let measurer = options.measurer();
    let measurer = &*measurer;
    let packed = variant.is_some() && tight;
    let wrap_width = number("wrappingWidth", 200.0).min(if packed { 100.0 } else { f64::INFINITY });
    let pad = options.padding.unwrap_or(8.0);
    let icons = options.icons.as_ref();

    let index: HashMap<&str, usize> = nodes.iter().enumerate().map(|(i, node)| (node.id.as_str(), i)).collect();
    let mut views: Vec<NodeView> = Vec::with_capacity(nodes.len());
    let mut cnodes: Vec<CNode> = Vec::with_capacity(nodes.len());
    for node in &nodes {
        let style = resolve_style(&node.styles);
        let text_style = if style.bold { style::BOLD } else { 0 } | if style.italic { style::ITALIC } else { 0 };
        let font_size = style.font_size.unwrap_or(size);
        let measure = |text: &str, width: f64| layout_label(text, node.label.markdown, measurer, font_size, width, text_style);
        let parent = node.parent.as_deref().and_then(|parent| index.get(parent)).copied();
        let (label, w, h, dy) = if node.is_group {
            (measure(&node.label.text, if packed { js::max(80.0, title_room(options) / 2.0) } else { 4000.0 }), 0.0, 0.0, 0.0)
        } else {
            let labelled = node.picture.is_some() || shape_has_label(node.shape);
            let label = measure(if labelled { &node.label.text } else { "" }, wrap_width);
            if let Some(picture) = &node.picture {
                let w = js::max(picture.width, label.width + 8.0);
                let has_label = label.height > 0.0;
                let h = picture.height + if has_label { label.height + 6.0 } else { 0.0 };
                let dy = if picture.label_first { -picture.height } else { picture.height } / 2.0;
                (label, w, h, if has_label { dy } else { 0.0 })
            } else {
                let size = shape_size(node.shape, label.width, label.height);
                (label, size.w, size.h, size.dy)
            }
        };
        let mut c = CNode { seq: views.len(), ..CNode::new(w, h, parent) };
        if node.is_group {
            c.is_group = true;
            c.dir = node.dir;
            c.pad_x = group_pad;
            c.pad_top = if label.height > 0.0 { label.height + 16.0 } else { GROUP_PAD };
            c.pad_bottom = group_pad;
            c.min_w = label.width + 2.0 * group_pad - 12.0;
        }
        views.push(NodeView { node, style, label, w, h, dy });
        cnodes.push(c);
    }
    let ends = |edge: &GraphEdge| Some((*index.get(edge.start.as_str())?, *index.get(edge.end.as_str())?));
    inherit_crossed_directions(&mut cnodes, edges.iter().filter_map(ends));

    let root_dir = if turned { Dir::TB } else { Dir::named(&db.direction) };
    // Whether the flow runs across around each node. Groups can contain each other here.
    let sideways: Vec<bool> = (0..cnodes.len())
        .map(|i| {
            let around = std::iter::successors(cnodes[i].parent, |&p| cnodes[p].parent).take(cnodes.len());
            !around.filter_map(|p| cnodes[p].dir).next().unwrap_or(root_dir).is_vertical()
        })
        .collect();
    // The edges on one side of a node spread along it; a picture or an icon keeps them at its middle.
    for ((c, view), &sideways) in cnodes.iter_mut().zip(&views).zip(&sideways) {
        if view.node.is_group {
            c.span = f64::INFINITY;
        } else if view.node.picture.is_none() {
            c.span = shape_span(view.node.shape, view.w, view.h, sideways);
        }
    }

    let mut cedges: Vec<CEdge> = Vec::with_capacity(edges.len());
    let mut drawn: Vec<(&GraphEdge, Label)> = Vec::with_capacity(edges.len());
    for edge in &edges {
        let Some((src, dst)) = ends(edge) else { continue };
        let label = layout_label(&edge.label.text, edge.label.markdown, measurer, edge_size, wrap_width, 0);
        let room = |size: f64, gap: f64| if size > 0.0 { size + gap } else { 0.0 };
        if src == dst {
            // A self-loop sits beside the node, across the flow, and the node's box grows to hold it.
            if sideways[src] {
                cnodes[src].h += 2.0 * (LOOP + room(label.height, 8.0));
            } else {
                cnodes[src].w += 2.0 * (LOOP + room(label.width, 12.0));
            }
        }
        let (label_w, label_h) = (room(label.width, 12.0), room(label.height, 4.0));
        cedges.push(CEdge { src, dst, minlen: edge.length, label_w, label_h, ..CEdge::default() });
        drawn.push((edge, label));
    }

    let layout_options = LayeredOptions {
        node_sep: number("nodeSpacing", NODE_SEP) * if tight { 0.5 } else { 1.0 },
        edge_sep: EDGE_SEP,
        rank_sep: number("rankSpacing", RANK_SEP) * if tight { 0.75 } else { 1.0 },
        port_sep: 20.0,
        tracks: curve.is_some_and(|curve| curve.starts_with("step")),
        straight: curve == Some("linear"),
        head_room: marker_trim("arrow_point"),
        ..LayeredOptions::default()
    };
    let layout = match variant {
        Some(variant) => (variant.layout)(&mut cnodes, &mut cedges, root_dir, &layout_options, tight),
        None => compound_layout(&mut cnodes, &mut cedges, root_dir, &layout_options),
    };

    let title = title_label(db.title.as_deref(), measurer, size, if tight { title_room(options) } else { 4000.0 });
    let title_height = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };
    let inner = js::max(layout.width, title.width);
    shift_layout(&mut cnodes, &mut cedges, pad + (inner - layout.width) / 2.0, pad + title_height);
    let width = (inner + 2.0 * pad).ceil();
    let height = (layout.height + title_height + 2.0 * pad).ceil();
    let mut links: Vec<LinkInfo> = Vec::new();

    let mut crossings = Crossings::default();
    if cnodes.iter().any(|c| c.is_group) {
        cedges.iter().for_each(|e| crossings.mark(&e.route));
    }

    let mut clusters = String::new();
    let mut struck_titles = String::new();
    let mut nodes_out = String::new();
    let mut fills: Vec<Fill> = Vec::new();
    for (i, (view, c)) in views.iter().zip(&cnodes).enumerate() {
        let NodeView { node, style, label, .. } = view;
        let (x, y) = (c.x, c.y);
        let given = node.classes.strip_prefix("default").map_or(node.classes.as_str(), |rest| rest.strip_prefix(js::is_space).unwrap_or(rest));
        let classes = class_names(given);
        let id = esc_text(&node.id);
        if c.is_group {
            let own = variant.filter(|_| c.parent.is_none());
            if paints(&style.shape) {
                let area = match own {
                    Some(variant) => (variant.filled_area)(c, root_dir),
                    None => [x - c.w / 2.0, y - c.h / 2.0, x + c.w / 2.0, y + c.h / 2.0],
                };
                fills.push(Fill { area, shape: style.shape.clone() });
            }
            if let Some(variant) = own {
                clusters += &(variant.draw_group)(&Group { node: c, label, style, classes: &classes, id: &id }, root_dir, icons);
                continue;
            }
            let title_x = crossings.title_x(c, label.width, group_pad);
            let title_y = y - c.h / 2.0 + 8.0 + label.height / 2.0;
            let struck = crossings.cross_title(c, label.width, title_x);
            // A title drawn over the edges sits on a halo in the theme's colors.
            let muted = "var(--_m)";
            let ink = if struck { text!(r#" fill="{muted}""#) } else { ink_fill(&style.shape, &style.text, Some(muted)) };
            let title_attrs = text!(r#" class="pele-cluster-label"{ink}{}"#, style.text);
            let title = if struck {
                struck_titles += &struck_title(label, (title_x, title_y), &title_attrs, &id, &cnodes, i, icons);
                String::new()
            } else {
                label_svg(label, title_x, title_y, &title_attrs, icons)
            };
            put!(
                clusters,
                r#"<g class="pele-cluster{classes}" data-id="{id}"><rect x="{}" y="{}" width="{}" height="{}" fill="var(--_a)"{} stroke="var(--_b)"{}/>{title}</g>"#,
                num(x - c.w / 2.0),
                num(y - c.h / 2.0),
                num(c.w),
                num(c.h),
                if sets_fill(&style.shape) { "" } else { r#" fill-opacity="0.5""# },
                rounded(&style.shape)
            );
            continue;
        }

        let mut ink = String::new();
        let figure = if let Some(picture) = &node.picture {
            picture_svg(picture, view.h, label.height > 0.0, &style.shape, options)
        } else {
            if shape_filled(node.shape) {
                ink = ink_fill(&style.shape, &style.text, None);
            }
            draw_shape(node.shape, view.w, view.h, &text!("{SHAPE_ATTRS}{}", style.shape), &text!("{LINE_ATTRS}{}", style.line))
        };
        let mut text = label_svg(label, 0.0, view.dy, &text!(r#" class="pele-label"{ink}{}"#, style.text), icons);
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
            r#"<g class="pele-node pele-shape-{}{classes}" data-id="{id}" transform="translate({},{})">{body}</g>"#,
            node.shape,
            num(x),
            num(y)
        );
    }

    // The sides of its nodes that an edge leaves and arrives at.
    let sides = |ce: &CEdge| {
        let side = |point: Option<&[f64; 3]>, node: usize| point.and_then(|&point| end_side(point, &cnodes[node]));
        (side(ce.route.first(), ce.src), side(ce.route.last(), ce.dst))
    };
    let mut reach = SideReach::default();
    for (ce, (edge, _)) in cedges.iter().zip(&drawn) {
        if ce.src != ce.dst && edge.stroke != Stroke::Invisible && ce.route.len() >= 2 {
            let (from, to) = sides(ce);
            reach.add(ce.src, from, edge.arrows.0);
            reach.add(ce.dst, to, edge.arrows.1);
        }
    }

    let mut casings = String::new();
    let mut edges_out = String::new();
    let mut labels_out = String::new();
    let mut loops = vec![0; views.len()];
    for (ce, (edge, label)) in cedges.iter().zip(&drawn) {
        let style = resolve_style(&edge.styles);
        let mut label_at = (ce.label_x, ce.label_y);
        if edge.stroke != Stroke::Invisible {
            let (start, end) = edge.arrows;
            let path = if ce.src == ce.dst {
                let (view, c, k) = (&views[ce.src], &cnodes[ce.src], loops[ce.src]);
                loops[ce.src] += 1;
                let shape = Loop { x: c.x, y: c.y, w: view.w, h: view.h, k, sideways: sideways[ce.src], base: LOOP, trim: marker_trim(end) };
                let (path, at) = shape.path(ce.label_w, ce.label_h);
                label_at = at;
                path
            } else {
                let (from, to) = sides(ce);
                let mut route = ce.route.clone();
                let mut inset = |at: usize, node: usize| {
                    if let Some(point) = route.get_mut(at) {
                        inset_route(point, views[node].node.shape, views[node].w, views[node].h, &cnodes[node]);
                    }
                };
                inset(0, ce.src);
                inset(ce.route.len().saturating_sub(1), ce.dst);
                let trims = (marker_trim(start), marker_trim(end));
                route_path(&route, edge.curve.as_deref(), trims, (reach.of(ce.src, from), reach.of(ce.dst, to)))
            };
            let over = over_fills(&path.d, &[[path.sx, path.sy], [path.ex, path.ey]], &fills, &style.line);
            let thick = edge.stroke == Stroke::Thick;
            let (color, stroke) = match over {
                Over::Ink(ink) => (ink.into(), text!(r#" stroke="{ink}""#)),
                _ => (style.stroke.as_deref().filter(|stroke| !stroke.is_empty()).map_or("var(--_l)".into(), esc), String::new()),
            };
            if over == Over::Casing {
                casings += &edge_casing(&path, start, end, &style.line, thick);
            }
            let attrs = match edge.stroke {
                Stroke::Thick => r#" stroke-width="2.5""#,
                Stroke::Dotted => r#" stroke-dasharray="3 4""#,
                _ => "",
            };
            put!(
                edges_out,
                r#"<g class="pele-edge" data-id="{}"{stroke}{}><path d="{}"{attrs}/>{}{}</g>"#,
                esc_text(&edge.id),
                style.line,
                path.d,
                marker(start, (path.sx, path.sy), (path.sdx, path.sdy), &color, "none"),
                marker(end, (path.ex, path.ey), (path.edx, path.edy), &color, "none")
            );
        }
        if label.width > 0.0 {
            labels_out += &edge_label_svg(&edge.id, label, label_at.0, label_at.1, &style.text, icons);
        }
    }

    let group = |open: &str, body: &str| if body.is_empty() { String::new() } else { text!("<g {open}>{body}</g>") };
    let content = [
        label_svg(&title, width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None),
        group(r#"class="pele-clusters""#, &clusters),
        casings_svg(&casings),
        group(r#"class="pele-edges" fill="none" stroke="var(--_l)" stroke-linecap="round""#, &edges_out),
        group(r#"class="pele-cluster-titles""#, &struck_titles),
        group(&text!(r#"class="pele-edge-labels" font-size="{}""#, js::string(edge_size)), &labels_out),
        text!(r#"<g class="pele-nodes">{nodes_out}</g>"#),
    ]
    .concat();
    let svg = svg_document(variant.map_or("flowchart", |variant| variant.kind), width, height, size, options, &db.accessible, &content);
    Rendered { svg, width, height, links }
}
