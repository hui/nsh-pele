use super::StateDiagram;
use super::graph::{Shape, StateEdge, StateNode};
use crate::diagrams::common::fit_width::{runs_across, turn_to_fit};
use crate::error::Result;
use crate::js;
use crate::layout::compound::{CEdge, CNode, Dir, compound_layout};
use crate::layout::layered::LayeredOptions;
use crate::svg::builder::{esc, esc_text, label_svg, num};
use crate::svg::edges::{EdgePath, Fill, Over, SideReach, casings_svg, edge_casing, edge_label_svg, marker, marker_trim, over_fills, route_path};
use crate::svg::ink::{ink_fill, paints};
use crate::svg::root::svg_document;
use crate::svg::shapes::end_side;
use crate::svg::theme::{ResolvedStyle, class_names, resolve_style, sets_fill};
use crate::svg::title::with_title;
use crate::text::entities::decode_entities;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::style as bits;
use crate::types::{LinkInfo, RenderOptions, Rendered};
use crate::util::url::{linked, safe_url};
use crate::value::Config;
use crate::util::hash::HashMap;

const NODE_SEP: f64 = 40.0;
const EDGE_SEP: f64 = 16.0;
const RANK_SEP: f64 = 44.0;
const GROUP_PAD: f64 = 16.0;
const REGION_PAD: f64 = 10.0;
const PAD_X: f64 = 16.0;
const PAD_Y: f64 = 10.0;
const LOOP: f64 = 26.0;
const FOLD: f64 = 8.0;
const NOTE_WRAP: f64 = 320.0;
const CORNER: f64 = 10.0;
const BAR: f64 = 8.0;
const SURFACE: &str = r#" fill="var(--_s)" stroke="var(--_b)""#;
const RULE: &str = r#" fill="none" stroke="var(--_b)""#;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum K {
    State,
    Described,
    Start,
    End,
    Choice,
    Fork,
    Join,
    Note,
    Composite,
    Region,
    Hidden,
}

impl K {
    fn classes(self) -> &'static str {
        match self {
            K::State | K::Described => "pele-node pele-state",
            K::Start => "pele-node pele-state-start",
            K::End => "pele-node pele-state-end",
            K::Choice => "pele-node pele-state-choice",
            K::Fork => "pele-node pele-state-fork",
            K::Join => "pele-node pele-state-join",
            K::Note => "pele-note",
            _ => "pele-cluster pele-state-composite",
        }
    }
}

fn kind_of(node: &StateNode) -> K {
    if node.is_group {
        return if node.shape == Some(Shape::Divider) { K::Region } else { K::Composite };
    }
    match node.shape {
        Some(Shape::RectWithTitle) => K::Described,
        Some(Shape::StateStart) => K::Start,
        Some(Shape::StateEnd) => K::End,
        Some(Shape::Choice) => K::Choice,
        Some(Shape::Fork) => K::Fork,
        Some(Shape::Join) => K::Join,
        Some(Shape::Note) => K::Note,
        Some(Shape::Divider) => K::Hidden,
        _ => K::State,
    }
}

struct View<'a> {
    // Absent for the unseen helpers the layout needs.
    node: Option<&'a StateNode>,
    kind: K,
    style: Option<ResolvedStyle>,
    label: Label,
    lines: Vec<Label>,
    w: f64,
    h: f64,
    title_h: f64,
}

fn new_view(node: Option<&StateNode>, kind: K) -> View<'_> {
    View { node, kind, style: None, label: Label::default(), lines: Vec::new(), w: 0.0, h: 0.0, title_h: 0.0 }
}

fn vertical(dir: Option<Dir>) -> bool {
    dir.is_some_and(Dir::is_vertical)
}

fn number_option(config: &Config, key: &str, fallback: f64) -> f64 {
    match config.object("state").and_then(|state| state.number(key)) {
        Some(value) if value > 0.0 => value.min(2000.0),
        _ => fallback,
    }
}

// Mermaid keeps the quotes of a click statement's strings and strips them when it draws.
fn unquote(text: &str) -> &str {
    text.trim_matches('"')
}

fn clamp(value: f64, min: f64, max: f64) -> f64 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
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

fn rect(x: f64, y: f64, w: f64, h: f64, rest: &str) -> String {
    text!(r#"<rect x="{}" y="{}" width="{}" height="{}"{rest}/>"#, num(x), num(y), num(w), num(h))
}

fn group(dir: Dir, pad_x: f64, pad_top: f64, pad_bottom: f64) -> CNode {
    CNode { is_group: true, dir: Some(dir), pad_x, pad_top, pad_bottom, ..CNode::default() }
}

// Drops the classes Mermaid gives every state, keeping those the diagram gives it.
fn own_classes(raw: &str) -> String {
    let kept: Vec<&str> = raw
        .split(' ')
        .filter(|class| !matches!(*class, "statediagram-state" | "statediagram-cluster-alt" | "statediagram-cluster" | "statediagram-note"))
        .collect();
    class_names(&kept.join(" "))
}

// Picks where a composite's title sits in its title bar so that edges entering from above do not cross it.
fn title_x(c: &CNode, width: f64, crossings: &HashMap<i64, Vec<f64>>) -> f64 {
    let Some(xs) = crossings.get(&(js::round(c.y - c.h / 2.0) as i64)).filter(|_| width != 0.0) else { return c.x };
    let left = c.x - c.w / 2.0;
    let half = width / 2.0;
    let mut best = c.x;
    let mut best_gap = -1.0;
    for x in [c.x, left + GROUP_PAD + half, left + c.w - GROUP_PAD - half] {
        let mut gap = f64::INFINITY;
        for &cx in xs {
            if cx > left && cx < left + c.w {
                gap = js::min(gap, (cx - x).abs() - half);
            }
        }
        if gap >= 6.0 {
            return x;
        }
        if gap > best_gap + 0.5 {
            best_gap = gap;
            best = x;
        }
    }
    best
}

pub fn render_state(model: &StateDiagram, config: &Config, options: &RenderOptions) -> Result<Rendered> {
    if !runs_across(Some(model.direction)) {
        return Ok(draw(model, config, options, false));
    }
    turn_to_fit(options, |down| Ok(draw(model, config, options, down)))
}

// `turned` draws a diagram that runs across as one that runs down.
fn draw(model: &StateDiagram, config: &Config, options: &RenderOptions, turned: bool) -> Rendered {
    let graph = &model.graph;
    // State diagrams follow the flowchart curve.
    let curve = config.object("flowchart").and_then(|flowchart| flowchart.str("curve"));
    let size = options.font_size.unwrap_or(16.0);
    let small = js::round(size * 0.875);
    let measurer = options.measurer();
    let measurer = measurer.as_ref();
    let wrap_width = number_option(config, "wrappingWidth", 200.0);
    let pad = options.padding.unwrap_or(8.0);
    let icons = options.icons.as_ref();
    let root_dir = if turned { Dir::TB } else { Dir::named(model.direction) };
    let text = |raw: &str, font_size: f64, wrap: f64, style: u32| layout_label(raw, true, measurer, font_size, wrap, style);

    let mut index: HashMap<&str, usize> = HashMap::default();
    let mut views: Vec<View> = Vec::new();
    let mut cnodes: Vec<CNode> = Vec::new();
    for node in &graph.nodes {
        if node.shape == Some(Shape::NoteGroup) {
            continue;
        }
        index.insert(&node.id, views.len());
        views.push(new_view(Some(node), kind_of(node)));
    }
    let states = views.len();
    let state_nodes: Vec<&StateNode> = views.iter().filter_map(|view| view.node).collect();

    let mut logical: Vec<Option<usize>> = (0..states)
        .map(|i| {
            let parent = state_nodes[i].parent.as_deref().and_then(|parent| index.get(parent)).copied();
            parent.filter(|&parent| parent != i && state_nodes[parent].is_group)
        })
        .collect();
    // Composites that are redeclared inside each other form a ring with no way in from the root.
    // One member of each ring moves to the root, which leaves a tree.
    {
        let mut kids: Vec<Vec<usize>> = vec![Vec::new(); states];
        let mut queue: Vec<usize> = Vec::new();
        let mut placed = vec![false; states];
        for i in 0..states {
            match logical[i] {
                None => {
                    placed[i] = true;
                    queue.push(i);
                }
                Some(parent) => kids[parent].push(i),
            }
        }
        let mut done = 0;
        let settle = |queue: &mut Vec<usize>, placed: &mut Vec<bool>, done: &mut usize| {
            while *done < queue.len() {
                for &kid in &kids[queue[*done]] {
                    if !placed[kid] {
                        placed[kid] = true;
                        queue.push(kid);
                    }
                }
                *done += 1;
            }
        };
        settle(&mut queue, &mut placed, &mut done);
        let mut seen: Vec<Option<usize>> = vec![None; states];
        for i in 0..states {
            if placed[i] {
                continue;
            }
            let mut ring = i;
            while seen[ring] != Some(i) {
                seen[ring] = Some(i);
                let Some(up) = logical[ring] else { break };
                ring = up;
            }
            logical[ring] = None;
            placed[ring] = true;
            queue.push(ring);
            settle(&mut queue, &mut placed, &mut done);
        }
    }
    let mut owners: Vec<Option<usize>> = vec![None; states];
    for i in 0..states {
        let Some(owner) = state_nodes[i].note_for.as_deref().and_then(|id| index.get(id)).copied() else { continue };
        owners[i] = Some(owner);
        logical[i] = logical[owner];
    }

    // As in Mermaid, a composite that sets no direction runs top to bottom whatever surrounds it.
    let inner_dir = |composite: usize| Dir::named(state_nodes[composite].dir.unwrap_or(""));
    // Whether the flow around a state runs top to bottom or bottom to top.
    let across = |logical: &[Option<usize>], i: usize| {
        vertical(Some(match logical[i] {
            None => root_dir,
            Some(parent) => inner_dir(parent),
        }))
    };

    let mut degree = vec![0usize; states];
    let mut noted = vec![false; states];
    // When each state first takes part in a transition. Layout follows this order rather than
    // the order of declaration, so a state declared up front does not become the top of the flow.
    let mut appear: Vec<f64> = vec![f64::INFINITY; states];
    let mut appeared = 0.0;
    let mut counts = vec![0usize; 2 * states];
    for edge in &graph.edges {
        let (Some(&src), Some(&dst)) = (index.get(edge.start.as_str()), index.get(edge.end.as_str())) else { continue };
        if edge.dashed {
            noted[if views[src].kind == K::Note { dst } else { src }] = true;
            continue;
        }
        counts[2 * src] += 1;
        degree[src] = degree[src].max(counts[2 * src]);
        counts[2 * dst + 1] += 1;
        degree[dst] = degree[dst].max(counts[2 * dst + 1]);
        for end in [src, dst] {
            if appear[end] == f64::INFINITY {
                appear[end] = appeared;
                appeared += 1.0;
            }
        }
    }

    for i in 0..states {
        let node = state_nodes[i];
        let style = if node.css_styles.is_empty() {
            resolve_style(&node.compiled)
        } else {
            resolve_style(&[node.compiled.as_slice(), node.css_styles.as_slice()].concat())
        };
        let text_style = if style.bold { bits::BOLD } else { 0 } | if style.italic { bits::ITALIC } else { 0 };
        let font_size = style.font_size.unwrap_or(size);
        let is_across = across(&logical, i);
        let inner = if node.is_group { Some(inner_dir(i)) } else { None };
        let view = &mut views[i];
        let mut c = None;
        match view.kind {
            K::Composite => {
                view.label = text(&node.label, font_size, 4000.0, text_style);
                view.title_h = if view.label.height > 0.0 { view.label.height + 12.0 } else { 0.0 };
                let mut g = group(inner.unwrap_or_default(), GROUP_PAD, view.title_h + GROUP_PAD, GROUP_PAD);
                g.min_w = view.label.width + 2.0 * GROUP_PAD;
                c = Some(g);
            }
            K::Region => c = Some(group(inner.unwrap_or_default(), REGION_PAD, REGION_PAD, REGION_PAD)),
            K::Start => (view.w, view.h) = (14.0, 14.0),
            K::End => (view.w, view.h) = (18.0, 18.0),
            K::Choice => (view.w, view.h) = (30.0, 30.0),
            K::Fork | K::Join => {
                let length = clamp(40.0 * degree[i] as f64 + 16.0, 72.0, 320.0);
                view.w = if is_across { length } else { BAR };
                view.h = if is_across { BAR } else { length };
            }
            K::Hidden => {}
            K::Note => {
                view.label = text(&node.label, small, js::max(wrap_width, NOTE_WRAP), 0);
                view.w = view.label.width + 24.0;
                view.h = view.label.height + 16.0;
            }
            K::State | K::Described => {
                view.label = text(&node.label, font_size, wrap_width, text_style);
                let mut width = view.label.width;
                let mut height = view.label.height + 2.0 * PAD_Y;
                if view.kind == K::Described {
                    height += 14.0;
                    for line in &node.description {
                        let label = text(if line.is_empty() { " " } else { line }, small, wrap_width, text_style);
                        if label.width > width {
                            width = label.width;
                        }
                        height += label.height;
                        view.lines.push(label);
                    }
                }
                view.w = js::max(width + 2.0 * PAD_X, 56.0);
                view.h = height;
            }
        }
        view.style = Some(style);
        let mut c = c.unwrap_or_else(|| CNode::new(view.w, view.h, None));
        // The transitions on one side of a state's box spread along it, clear of its corners.
        if matches!(view.kind, K::State | K::Described) {
            c.span = if is_across { view.w } else { view.h } - 24.0;
        }
        cnodes.push(c);
    }

    let mut cedges: Vec<CEdge> = Vec::new();
    let mut edge_labels: Vec<Label> = Vec::new();
    let mut drawn: Vec<&StateEdge> = Vec::new();
    // The transitions each state makes to itself: how many, their widest label, and their labels' height.
    let mut loop_count = vec![0usize; states];
    let mut loop_width = vec![0.0f64; states];
    let mut loop_height = vec![0.0f64; states];
    // A transition between a composite and a state inside it runs between that state and a point
    // just inside the composite, and is then drawn on to the composite's border.
    let mut anchors: HashMap<usize, usize> = HashMap::default();
    let encloses = |cnodes: &[CNode], composite: usize, item: usize| {
        if !cnodes[composite].is_group {
            return false;
        }
        let mut p = logical[item];
        while let Some(at) = p {
            if at == composite {
                return true;
            }
            p = logical[at];
        }
        false
    };
    for edge in &graph.edges {
        let (Some(&src), Some(&dst)) = (index.get(edge.start.as_str()), index.get(edge.end.as_str())) else { continue };
        let (mut src, mut dst) = (src, dst);
        let label = text(&edge.label, small, wrap_width, 0);
        let label_w = if label.width > 0.0 { label.width + 12.0 } else { 0.0 };
        let mut anchor = |composite: usize, first: bool, views: &mut Vec<View>, cnodes: &mut Vec<CNode>| {
            anchors.insert(cedges.len(), composite);
            appear.push(if first { -1.0 } else { f64::INFINITY });
            views.push(new_view(None, K::Hidden));
            cnodes.push(CNode::new(0.0, 0.0, Some(composite)));
            views.len() - 1
        };
        if src == dst {
            loop_count[src] += 1;
            loop_width[src] = js::max(loop_width[src], label_w);
            loop_height[src] += label.height;
        } else if encloses(&cnodes, src, dst) {
            src = anchor(src, true, &mut views, &mut cnodes);
        } else if encloses(&cnodes, dst, src) {
            dst = anchor(dst, false, &mut views, &mut cnodes);
        }
        drawn.push(edge);
        cedges.push(CEdge {
            src,
            dst,
            minlen: 1,
            label_w,
            label_h: if label.height > 0.0 { label.height + 4.0 } else { 0.0 },
            ..CEdge::default()
        });
        edge_labels.push(label);
    }

    // A state with notes, or a composite with self-transitions, sits in an unseen group of its
    // own: the notes go beside the state, across the flow, without disturbing its transitions.
    for i in 0..states {
        if owners[i].is_some() {
            continue;
        }
        let is_across = across(&logical, i);
        let item = &mut cnodes[i];
        // Loops hang off the right, or below when the flow is horizontal, with their labels beyond them.
        let mut room = 0.0;
        if loop_count[i] > 0 {
            let reach = LOOP + (loop_count[i] - 1) as f64 * 8.0;
            room = if is_across { reach + loop_width[i] } else { reach * 0.75 + 4.0 + loop_height[i] };
            if !item.is_group {
                if is_across {
                    item.w += 2.0 * room;
                    item.h = js::max(item.h, loop_height[i]);
                } else {
                    item.h += 2.0 * room;
                    item.w = js::max(item.w, loop_width[i]);
                }
                room = 0.0;
            }
        }
        if !noted[i] && room == 0.0 {
            item.parent = logical[i];
            continue;
        }
        let mut c = if is_across { group(Dir::LR, room, 0.0, 0.0) } else { group(Dir::TB, 0.0, room, room) };
        c.parent = logical[i];
        appear.push(appear[i]);
        views.push(new_view(None, K::Hidden));
        cnodes.push(c);
        cnodes[i].parent = Some(views.len() - 1);
    }
    for i in 0..states {
        if let Some(owner) = owners[i] {
            cnodes[i].parent = cnodes[owner].parent;
        }
    }

    {
        // Numbers the tree so that, at every level, initial states come first and the rest follow
        // in the order the transitions introduce them.
        let mut members: Vec<Vec<usize>> = vec![Vec::new(); cnodes.len()];
        let mut top: Vec<usize> = Vec::new();
        for (i, c) in cnodes.iter().enumerate() {
            match c.parent {
                Some(p) => members[p].push(i),
                None => top.push(i),
            }
        }
        let initial = |i: usize| usize::from(views[i].kind != K::Start);
        let by_flow = |a: &usize, b: &usize| {
            initial(*a).cmp(&initial(*b)).then_with(|| appear[*a].partial_cmp(&appear[*b]).unwrap_or(std::cmp::Ordering::Equal)).then(a.cmp(b))
        };
        let mut seq = 0;
        top.sort_by(by_flow);
        top.reverse();
        let mut pending = top;
        while let Some(i) = pending.pop() {
            cnodes[i].seq = seq;
            seq += 1;
            let inside = &mut members[i];
            inside.sort_by(by_flow);
            pending.extend(inside.iter().rev());
        }
    }

    let stepped = matches!(curve, Some("step" | "stepBefore" | "stepAfter"));
    let opt = LayeredOptions {
        node_sep: number_option(config, "nodeSpacing", NODE_SEP),
        edge_sep: EDGE_SEP,
        rank_sep: number_option(config, "rankSpacing", RANK_SEP),
        port_sep: 20.0,
        tracks: stepped,
        straight: curve == Some("linear"),
        head_room: marker_trim("arrow_point"),
        ..LayeredOptions::default()
    };
    let layout = compound_layout(&mut cnodes, &mut cedges, root_dir, &opt);

    let width = (layout.width + 2.0 * pad).ceil();
    let height = (layout.height + 2.0 * pad).ceil();
    let mut links: Vec<LinkInfo> = Vec::new();

    // Route points by rounded y, to find the edges that cross a composite's title bar.
    let mut crossings: HashMap<i64, Vec<f64>> = HashMap::default();
    for e in &cedges {
        if e.route.len() > 2 {
            for point in &e.route[1..e.route.len() - 1] {
                crossings.entry(js::round(point[1]) as i64).or_default().push(point[0]);
            }
        }
    }

    let mut children: Vec<Vec<usize>> = vec![Vec::new(); cnodes.len()];
    let mut order: Vec<usize> = Vec::new();
    for (i, c) in cnodes.iter().enumerate() {
        match c.parent {
            Some(p) => children[p].push(i),
            None => order.push(i),
        }
    }
    let roots = order.clone();
    let mut q = 0;
    while q < order.len() {
        let at = order[q];
        order.extend(children[at].iter().copied());
        q += 1;
    }

    let mut clusters = String::new();
    let mut fills: Vec<Fill> = Vec::new();
    let mut dividers = String::new();
    let mut nodes_out = String::new();
    let mut notes_out = String::new();
    // Draws the dashed lines between the regions among a composite's members.
    let divide = |dividers: &mut String, items: &[usize], left: f64, top: f64, right: f64, bottom: f64| {
        let regions: Vec<usize> = items.iter().copied().filter(|&i| views[i].kind == K::Region).collect();
        if regions.len() < 2 {
            return;
        }
        let lo = |i: usize, x: bool| if x { cnodes[i].x - cnodes[i].w / 2.0 } else { cnodes[i].y - cnodes[i].h / 2.0 };
        let hi = |i: usize, x: bool| if x { cnodes[i].x + cnodes[i].w / 2.0 } else { cnodes[i].y + cnodes[i].h / 2.0 };
        for x in [true, false] {
            let mut sorted = regions.clone();
            sorted.sort_by(|&a, &b| {
                let d = lo(a, x) - lo(b, x);
                if d < 0.0 {
                    std::cmp::Ordering::Less
                } else if d > 0.0 {
                    std::cmp::Ordering::Greater
                } else {
                    a.cmp(&b)
                }
            });
            if sorted.windows(2).any(|pair| hi(pair[0], x) > lo(pair[1], x) + 0.5) {
                continue;
            }
            for pair in sorted.windows(2) {
                let at = num((hi(pair[0], x) + lo(pair[1], x)) / 2.0 + pad);
                let d = if x { text!("{at},{}V{}", num(top), num(bottom)) } else { text!("{},{at}H{}", num(left), num(right)) };
                put!(dividers, r#"<path class="pele-divider" d="M{d}"/>"#);
            }
            return;
        }
        // Regions that sit neither side by side nor in a stack each get an outline.
        for i in regions {
            let c = &cnodes[i];
            dividers.push_str(&rect(c.x - c.w / 2.0 + pad, c.y - c.h / 2.0 + pad, c.w, c.h, &text!(r#" class="pele-divider" rx="{CORNER}""#)));
        }
    };
    divide(&mut dividers, &roots, pad / 2.0, pad / 2.0, width - pad / 2.0, height - pad / 2.0);

    for &i in &order {
        let view = &views[i];
        let (Some(node), Some(style)) = (view.node, &view.style) else { continue };
        if view.kind >= K::Region {
            continue;
        }
        let c = &cnodes[i];
        let x = c.x + pad;
        let y = c.y + pad;
        let (w, h) = (view.w, view.h);
        let ink = ink_fill(&style.shape, &style.text, None);
        let label_attrs = text!(r#" class="pele-label"{ink}{}"#, style.text);
        let mut body;

        match view.kind {
            K::Composite => {
                let left = x - c.w / 2.0;
                let top = y - c.h / 2.0;
                if paints(&style.shape) {
                    fills.push(Fill { area: [left, top, left + c.w, top + c.h], shape: style.shape.clone() });
                }
                let opacity = if sets_fill(&style.shape) { "" } else { r#" fill-opacity="0.5""# };
                body = rect(left, top, c.w, c.h, &text!(r#" rx="{CORNER}" fill="var(--_a)"{opacity} stroke="var(--_b)"{}"#, style.shape));
                if view.title_h > 0.0 {
                    put!(body, r#"<path d="M{},{}H{}"{RULE}{}/>"#, num(left), num(top + view.title_h), num(left + c.w), style.line);
                    body += &label_svg(
                        &view.label,
                        title_x(c, view.label.width, &crossings) + pad,
                        top + view.title_h / 2.0,
                        &text!(r#" class="pele-cluster-label"{ink}{}"#, style.text),
                        icons,
                    );
                }
                divide(&mut dividers, &children[i], left, top + view.title_h, left + c.w, top + c.h);
            }
            K::Start => body = text!(r#"<circle r="7" fill="var(--_l)"{}/>"#, style.shape),
            K::End => {
                body = text!(r#"<circle r="8.5" fill="var(--_bg)" stroke="var(--_l)"{}/><circle r="5" fill="var(--_l)"{}/>"#, style.line, style.shape)
            }
            K::Choice => {
                body = text!(
                    r#"<polygon points="0,{} {},0 0,{} {},0"{SURFACE}{}/>"#,
                    num(-h / 2.0),
                    num(w / 2.0),
                    num(h / 2.0),
                    num(-w / 2.0),
                    style.shape
                )
            }
            K::Fork | K::Join => body = rect(-w / 2.0, -h / 2.0, w, h, &text!(r#" rx="2" fill="var(--_l)"{}"#, style.shape)),
            K::Note => {
                let r = num(w / 2.0);
                let b = num(h / 2.0);
                let fold = num(w / 2.0 - FOLD);
                let corner = num(FOLD - h / 2.0);
                body = text!(
                    r#"<path d="M-{r},-{b}H{fold}L{r},{corner}V{b}H-{r}Z" fill="var(--_bg)" stroke="var(--_b)"/><path d="M{fold},-{b}V{corner}H{r}"{RULE}/>"#
                );
                body += &label_svg(
                    &view.label,
                    0.0,
                    0.0,
                    &text!(r#" class="pele-label" font-size="{}" fill="var(--_m)""#, js::string(small)),
                    icons,
                );
            }
            _ => {
                body = rect(-w / 2.0, -h / 2.0, w, h, &text!(r#" rx="{}"{SURFACE}{}"#, num(js::min(CORNER, h / 2.0)), style.shape));
                if view.kind == K::State {
                    body += &label_svg(&view.label, 0.0, 0.0, &label_attrs, icons);
                } else {
                    let mut at = PAD_Y - h / 2.0 + view.label.height;
                    put!(body, r#"<path d="M{},{}H{}"{RULE}{}/>"#, num(-w / 2.0), num(at + 6.0), num(w / 2.0), style.line);
                    body += &label_svg(&view.label, 0.0, at - view.label.height / 2.0, &label_attrs, icons);
                    at += 14.0;
                    for line in &view.lines {
                        body += &label_svg(
                            line,
                            0.0,
                            at + line.height / 2.0,
                            &text!(r#" class="pele-state-description" font-size="{}"{ink}{}"#, js::string(small), style.text),
                            icons,
                        );
                        at += line.height;
                    }
                }
            }
        }

        if let Some(link) = model.links.get(&node.id) {
            // Entity codes are resolved first, so the URL is checked in the form a browser would follow.
            let tooltip = decode_entities(unquote(&link.tooltip));
            if !tooltip.is_empty() {
                body = text!("<title>{}</title>{body}", esc(&tooltip));
            }
            body = linked(body, &safe_url(unquote(&link.url)), &node.id, &mut links, options, r#" target="_blank""#);
        }
        let open = text!(r#"<g class="{}{}" data-id="{}""#, view.kind.classes(), own_classes(&node.css_classes), esc_text(&node.id));
        match view.kind {
            K::Composite => put!(clusters, "{open}>{body}</g>"),
            K::Note => put!(notes_out, r#"{open} transform="translate({},{})">{body}</g>"#, num(x), num(y)),
            _ => put!(nodes_out, r#"{open} transform="translate({},{})">{body}</g>"#, num(x), num(y)),
        }
    }

    // Moves a route end from the layout box onto the drawn shape, and spreads the ends along a bar.
    let attach = |route: &mut [[f64; 3]], at: usize, i: usize| {
        let c = &cnodes[i];
        if c.is_group {
            return;
        }
        let view = &views[i];
        let bar = matches!(view.kind, K::Fork | K::Join);
        let other = if at == 0 { 1 } else { at - 1 };
        // 0 is the x axis and 1 the y axis; the end sits on a side that faces along `axis`.
        for axis in [1, 0] {
            let (extent, drawn_extent, breadth) = if axis == 1 { (c.h, view.h, view.w) } else { (c.w, view.w, view.h) };
            let center = if axis == 1 { c.y } else { c.x } + pad;
            let cross = if axis == 1 { c.x } else { c.y } + pad;
            let delta = route[at][axis] - center;
            if (delta.abs() - extent / 2.0).abs() >= 0.5 {
                continue;
            }
            route[at][axis] -= (sign(delta) * (extent - drawn_extent)) / 2.0;
            if bar && breadth > drawn_extent {
                route[at][1 - axis] = clamp(route[other][1 - axis], cross - breadth / 2.0 + 6.0, cross + breadth / 2.0 - 6.0);
            }
            return;
        }
    };

    let mut reach = SideReach::default();
    for (ce, edge) in cedges.iter().zip(&drawn) {
        if ce.src == ce.dst || ce.route.len() < 2 || edge.dashed {
            continue;
        }
        reach.add(ce.dst, end_side(ce.route[ce.route.len() - 1], &cnodes[ce.dst]), "arrow_point");
    }

    let mut casings = String::new();
    let mut edges_out = String::new();
    let mut labels_out = String::new();
    let mut loop_seen = vec![0usize; states];
    let mut loop_text = vec![0.0f64; states];
    for (i, ce) in cedges.iter_mut().enumerate() {
        let edge = drawn[i];
        let label = &edge_labels[i];
        let note = edge.dashed;
        let end_type = if note { "none" } else { "arrow_point" };
        let path = if ce.src == ce.dst {
            let a = &cnodes[ce.src];
            let view = &views[ce.src];
            let k = loop_seen[ce.src] as f64;
            loop_seen[ce.src] += 1;
            // The loop hangs off a side the flow does not use: the right, or below when the flow is horizontal.
            let side = across(&logical, ce.src);
            let w = if a.is_group { a.w } else { view.w };
            let h = if a.is_group { a.h } else { view.h };
            let out = if side { w } else { h } / 2.0;
            let spread = js::max(js::min(if side { h } else { w } / 2.0 - 4.0, 8.0 + k * 6.0), 2.0);
            let reach = LOOP + k * 8.0;
            let length = js::hypot(reach, spread);
            let trim = marker_trim(end_type) / if length == 0.0 || length.is_nan() { 1.0 } else { length };
            // Offsets are given for a loop on the right and turned a quarter for one below.
            let px = |dx: f64, dy: f64| a.x + pad + if side { out + dx } else { -dy };
            let py = |dx: f64, dy: f64| a.y + pad + if side { dy } else { out + dx };
            let at = |dx: f64, dy: f64| text!("{},{}", num(px(dx, dy)), num(py(dx, dy)));
            let mut path = EdgePath {
                d: text!(
                    "M{}C{} {} {}",
                    at(0.0, -spread),
                    at(reach, -2.0 * spread),
                    at(reach, 2.0 * spread),
                    at(reach * trim, spread + spread * trim)
                ),
                ex: px(0.0, spread),
                ey: py(0.0, spread),
                edx: px(-reach, -spread) - px(0.0, 0.0),
                edy: py(-reach, -spread) - py(0.0, 0.0),
                ..EdgePath::default()
            };
            let len = js::hypot(path.edx, path.edy);
            let len = if len == 0.0 || len.is_nan() { 1.0 } else { len };
            path.edx /= len;
            path.edy /= len;
            // Labels stack beyond the outermost loop, in the order of their transitions.
            let furthest = LOOP + (loop_count[ce.src] - 1) as f64 * 8.0;
            let below = loop_text[ce.src] + label.height / 2.0;
            loop_text[ce.src] += label.height;
            ce.label_x = if side { a.x + out + furthest + 4.0 + ce.label_w / 2.0 } else { a.x };
            ce.label_y = if side { a.y - loop_height[ce.src] / 2.0 + below } else { a.y + out + furthest * 0.75 + 4.0 + below };
            path
        } else {
            let mut route = ce.route.clone();
            let leaves = route.first().map_or(0.0, |&first| reach.of(ce.src, end_side(first, &cnodes[ce.src])));
            let arrives = route.last().map_or(0.0, |&last| reach.of(ce.dst, end_side(last, &cnodes[ce.dst])));
            for point in &mut route {
                point[0] += pad;
                point[1] += pad;
            }
            if !route.is_empty() {
                let last = route.len() - 1;
                attach(&mut route, 0, ce.src);
                attach(&mut route, last, ce.dst);
            }
            if let Some(&composite) = anchors.get(&i)
                && route.len() >= 2
            {
                let g = &cnodes[composite];
                let inward = views[ce.src].kind == K::Hidden;
                let at = if inward { 0 } else { route.len() - 1 };
                let near = matches!(g.dir, Some(Dir::TB | Dir::LR)) == inward;
                let point = if vertical(g.dir) {
                    [route[at][0], g.y + pad + if near { views[composite].title_h - g.h / 2.0 } else { g.h / 2.0 }, 0.0]
                } else {
                    [g.x + pad + if near { -g.w / 2.0 } else { g.w / 2.0 }, route[at][1], 1.0]
                };
                if inward {
                    route.insert(0, point);
                } else {
                    route.push(point);
                }
            }
            route_path(&route, curve, (0.0, marker_trim(end_type)), (leaves, arrives))
        };
        let over = over_fills(&path.d, &[[path.ex, path.ey]], &fills, "");
        if over == Over::Casing {
            casings += &edge_casing(&path, "none", end_type, "", false);
        }
        let color = match over {
            Over::Ink(color) => Some(color),
            _ => None,
        };
        let kind = if note {
            text!(r#"pele-note-edge" stroke="{}" stroke-dasharray="3 4"#, color.unwrap_or("var(--_b)"))
        } else if let Some(color) = color {
            text!(r#"pele-transition" stroke="{color}"#)
        } else {
            "pele-transition".into()
        };
        put!(
            edges_out,
            r#"<g class="pele-edge {kind}" data-id="{}"><path d="{}"/>{}</g>"#,
            esc_text(&edge.id),
            path.d,
            marker(end_type, (path.ex, path.ey), (path.edx, path.edy), color.unwrap_or("var(--_l)"), "none")
        );
        if label.width > 0.0 {
            labels_out += &edge_label_svg(&edge.id, label, ce.label_x + pad, ce.label_y + pad, "", icons);
        }
    }

    let mut content = String::new();
    if !clusters.is_empty() {
        put!(content, r#"<g class="pele-clusters">{clusters}</g>"#);
    }
    if !dividers.is_empty() {
        put!(content, r#"<g class="pele-dividers" stroke-dasharray="4 4"{RULE}>{dividers}</g>"#);
    }
    content += &casings_svg(&casings);
    if !edges_out.is_empty() {
        put!(content, r#"<g class="pele-edges" fill="none" stroke="var(--_l)" stroke-linecap="round">{edges_out}</g>"#);
    }
    if !labels_out.is_empty() {
        put!(content, r#"<g class="pele-edge-labels" font-size="{}">{labels_out}</g>"#, js::string(small));
    }
    put!(content, r#"<g class="pele-nodes">{nodes_out}{notes_out}</g>"#);
    let titled = with_title(model.title.as_deref(), measurer, size, pad, width, height, content);
    let svg = svg_document("state", titled.width, titled.height, size, options, &model.acc, &titled.content);
    Rendered { svg, width: titled.width, height: titled.height, links }
}
