use super::ClassNode;
use super::db::ClassDb;
use super::graph::{GraphNode, Shape, build_class_graph};
use super::markers::{class_marker, class_marker_trim};
use super::members::ClassMember;
use crate::diagrams::common::fit_width::{runs_across, tighten, turn_to_fit};
use crate::diagrams::common::generics::parse_generic_types;
use crate::error::Result;
use crate::js;
use crate::layout::components::wrap_components;
use crate::layout::compound::{CEdge, CNode, Dir, compound_layout};
use crate::layout::layered::LayeredOptions;
use crate::regex;
use crate::svg::builder::{esc, esc_text, label_svg, num};
use crate::svg::cluster::{Crossings, struck_title};
use crate::svg::edges::{EdgePath, edge_label_svg, own_reach, route_path};
use crate::svg::ink::ink_fill;
use crate::svg::root::{Accessible, svg_document};
use crate::svg::shapes::end_side;
use crate::svg::theme::{FONT_MONO, ROUNDED, ResolvedStyle, class_names, resolve_style, rounded};
use crate::svg::title::with_title;
use crate::text::entities::decode_entities;
use crate::text::label::{Label, has_math, layout_label};
use crate::text::measurer::{TextMeasurer, style as font};
use crate::types::{LinkInfo, MonospacePart, RenderOptions, Rendered};
use crate::util::url::linked;
use crate::value::Config;
use crate::util::hash::HashMap;

const NODE_SEP: f64 = 40.0;
const EDGE_SEP: f64 = 16.0;
const RANK_SEP: f64 = 56.0;
const GROUP_PAD: f64 = 20.0;
const LOOP: f64 = 26.0;
const PAD_X: f64 = 12.0;
const TITLE_PAD: f64 = 8.0;
const SECTION_PAD: f64 = 6.0;
const EMPTY_SECTION: f64 = 10.0;
const MIN_WIDTH: f64 = 64.0;
const FOLD: f64 = 8.0;
const LINE: &str = "var(--_l)";
const TARGETS: [&str; 4] = ["_self", "_blank", "_parent", "_top"];

fn number_option(config: Option<&Config>, key: &str, fallback: f64) -> f64 {
    config.and_then(|c| c.number(key)).filter(|&v| v > 0.0).map_or(fallback, |v| v.min(2000.0))
}

struct Line {
    text: String,
    width: f64,
    classifier: Option<char>,
}

enum Annotation {
    Text(String),
    Math(Label),
}

struct View {
    style: ResolvedStyle,
    label: Label,
    w: f64,
    h: f64,
    annotations: Vec<Annotation>,
    attributes: Vec<Line>,
    methods: Vec<Line>,
    title_h: f64,
    attributes_h: f64,
    font_size: f64,
}

impl View {
    fn plain(label: Label, w: f64, h: f64, font_size: f64) -> View {
        View {
            style: resolve_style::<&str>(&[]),
            label,
            w,
            h,
            annotations: Vec::new(),
            attributes: Vec::new(),
            methods: Vec::new(),
            title_h: 0.0,
            attributes_h: 0.0,
            font_size,
        }
    }
}

#[derive(Clone, Copy)]
struct Attach {
    edge: usize,
    last: bool,
    toward: f64,
    order: usize,
    room: f64,
    side: usize,
    // Whether the text of this end goes on the right of, or below, its line.
    after: bool,
}

struct Card {
    text: String,
    math: Option<Label>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    parent: usize,
}

fn member_line(member: &ClassMember, measurer: &dyn TextMeasurer, size: f64, mono: bool) -> Line {
    let text = js::trim(&decode_entities(&member.display_text())).to_string();
    let style = (if member.classifier == Some('*') { font::ITALIC } else { 0 }) | (if mono { font::MONO } else { 0 });
    let width = measurer.width(&text, size, style);
    Line { text, width, classifier: member.classifier }
}

/// A class may carry the declarations of many classDefs many times over. Each distinct declaration
/// is checked once, and only the last value of each property that has an effect is resolved.
#[derive(Default)]
struct StyleCache {
    effect: HashMap<String, String>,
    from_defs: HashMap<String, Vec<(String, String)>>,
    kept: Vec<(String, String)>,
}

impl StyleCache {
    fn keep(&mut self, decl: &str) {
        let prop = self.effect.entry(decl.into()).or_insert_with(|| {
            let one = resolve_style(&[decl]);
            if one.shape.is_empty() && one.text.is_empty() {
                String::new()
            } else {
                js::trim(&decl[..decl.find(':').unwrap_or(decl.len().saturating_sub(1))]).to_lowercase()
            }
        });
        if prop.is_empty() {
            return;
        }
        match self.kept.iter_mut().find(|(p, _)| p == prop) {
            Some(slot) => slot.1 = decl.into(),
            None => self.kept.push((prop.clone(), decl.into())),
        }
    }

    fn style(&mut self, db: &ClassDb, cls: &ClassNode) -> ResolvedStyle {
        self.kept.clear();
        match self.from_defs.get(&cls.css_classes) {
            Some(base) => self.kept.clone_from(base),
            None => {
                for name in cls.css_classes.split(' ') {
                    let Some(def) = db.style_classes.get(name) else { continue };
                    for s in def {
                        for part in s.split(',') {
                            self.keep(part);
                        }
                    }
                }
                self.from_defs.insert(cls.css_classes.clone(), self.kept.clone());
            }
        }
        for s in &cls.styles {
            self.keep(s);
        }
        let values: Vec<&str> = self.kept.iter().map(|(_, decl)| decl.as_str()).collect();
        resolve_style(&values)
    }
}

pub fn render_class(db: &ClassDb, config: &Config, options: &RenderOptions) -> Result<Rendered> {
    let fitted = |down: bool| tighten(options, |tight| Ok(draw(db, config, options, down, tight)));
    if runs_across(Some(&db.direction)) { turn_to_fit(options, fitted) } else { fitted(false) }
}

// `turned` draws a diagram that runs across as one that runs down. `tight` gives up the room
// that keeps a namespace's name clear of an edge coming in beside it.
fn draw(db: &ClassDb, config: &Config, options: &RenderOptions, turned: bool, tight: bool) -> Rendered {
    let conf = config.object("class");
    let graph = build_class_graph(db, conf.and_then(|c| c.get("hierarchicalNamespaces")) != Some(&crate::value::Value::Bool(false)));
    let hide_empty = conf.and_then(|c| c.bool("hideEmptyMembersBox")) == Some(true);
    let monospaced = options.monospace.contains(&MonospacePart::Members);
    // Explicit class fonts override monospace.
    let mono = |style: &ResolvedStyle| monospaced && !regex!(r#"[";]font-family:"#).is_match(&style.text);
    let size = options.font_size.unwrap_or(16.0);
    let small = js::round(size * 0.875);
    let tiny = js::round(size * 0.8);
    let tiny_height = js::round(tiny * 1.4);
    let measurer = options.measurer();
    let measurer = measurer.as_ref();
    let pad = options.padding.unwrap_or(8.0);
    let icons = options.icons.as_ref();
    // Keep annotations and cardinalities literal unless math is typeset.
    let math_text = |raw: &str, font_size: f64| -> Option<Label> {
        if !raw.contains("$$") {
            return None;
        }
        let label = layout_label(raw, false, measurer, font_size, 4000.0, 0);
        label.lines.iter().any(|line| has_math(line)).then_some(label)
    };
    let card_width = |raw: &str| {
        if raw.is_empty() {
            0.0
        } else {
            math_text(raw, tiny).map_or_else(|| measurer.width(&decode_entities(raw), tiny, 0), |label| label.width)
        }
    };
    let root_dir = if turned { Dir::TB } else { Dir::named(&db.direction) };
    let mut styles = StyleCache::default();

    let n = graph.nodes.len();
    let mut children = vec![0usize; n];
    for node in &graph.nodes {
        if let Some(p) = node.parent {
            children[p] += 1;
        }
    }

    // Namespaces that an edge may cross into are made wide enough for the title to sit beside it.
    let mut crossed = vec![false; n];
    for edge in &graph.edges {
        let (Some(s), Some(t)) = (edge.source, edge.target) else { continue };
        let (a, b) = (graph.nodes[s].parent, graph.nodes[t].parent);
        if a == b {
            continue;
        }
        for start in [a, b] {
            let mut g = start;
            while let Some(at) = g.filter(|&at| !crossed[at]) {
                crossed[at] = true;
                g = graph.nodes[at].parent;
            }
        }
    }

    let class_view = |styles: &mut StyleCache, cls: &ClassNode| -> View {
        let style = styles.style(db, cls);
        let font_size = style.font_size.unwrap_or(size);
        let member_size = js::round(font_size * 0.875);
        let line_height = js::round(member_size * 1.5);
        // The generic type is escaped so that `<T>` is not read as a tag.
        let generic = if cls.kind.is_empty() {
            String::new()
        } else {
            text!("&lt;{}&gt;", parse_generic_types(&cls.kind).replace('<', "&lt;").replace('>', "&gt;"))
        };
        let base = font::BOLD | if style.italic { font::ITALIC } else { 0 };
        let label = layout_label(&text!("{}{generic}", cls.label), false, measurer, font_size, 4000.0, base);
        let annotations: Vec<Annotation> = cls
            .annotations
            .iter()
            .map(|a| match math_text(&text!("«{}»", js::trim(a)), tiny) {
                Some(label) => Annotation::Math(label),
                None => Annotation::Text(text!("«{}»", js::trim(&decode_entities(a)))),
            })
            .collect();
        let mono = mono(&style);
        let attributes: Vec<Line> = cls.members.iter().map(|m| member_line(m, measurer, member_size, mono)).collect();
        let methods: Vec<Line> = cls.methods.iter().map(|m| member_line(m, measurer, member_size, mono)).collect();
        let mut inner = label.width;
        let mut annotations_h = 0.0;
        for a in &annotations {
            match a {
                Annotation::Text(text) => {
                    inner = js::max(inner, measurer.width(text, tiny, 0));
                    annotations_h += tiny_height;
                }
                Annotation::Math(label) => {
                    inner = js::max(inner, label.width);
                    annotations_h += js::max(tiny_height, label.height);
                }
            }
        }
        for line in attributes.iter().chain(&methods) {
            inner = js::max(inner, line.width);
        }
        let sections = !(hide_empty && attributes.is_empty() && methods.is_empty());
        let section = |count: usize| {
            if !sections {
                0.0
            } else if count > 0 {
                2.0 * SECTION_PAD + count as f64 * line_height
            } else {
                EMPTY_SECTION
            }
        };
        let title_h = 2.0 * TITLE_PAD + annotations_h + js::max(label.height, js::round(font_size * 1.5));
        let attributes_h = section(attributes.len());
        let h = title_h + attributes_h + section(methods.len());
        View {
            w: js::max(inner + 2.0 * PAD_X, MIN_WIDTH),
            h,
            style,
            label,
            annotations,
            attributes,
            methods,
            title_h,
            attributes_h,
            font_size,
        }
    };

    let mut views: Vec<View> = Vec::with_capacity(n);
    let mut cnodes: Vec<CNode> = Vec::with_capacity(n);
    for (i, node) in graph.nodes.iter().enumerate() {
        let (view, mut c) = match (node.shape, node.class_node) {
            (Shape::Namespace, _) => {
                let label = layout_label(node.label, false, measurer, size, 4000.0, 0);
                if children[i] > 0 {
                    let mut c = CNode::new(0.0, 0.0, None);
                    c.is_group = true;
                    c.pad_x = GROUP_PAD;
                    c.pad_top = if label.height > 0.0 { label.height + 16.0 } else { GROUP_PAD };
                    c.pad_bottom = GROUP_PAD;
                    c.min_w =
                        label.width + 2.0 * GROUP_PAD - 12.0 + if crossed[i] && !tight { js::min(label.width + 24.0, 240.0) } else { 0.0 };
                    (View::plain(label, 0.0, 0.0, size), c)
                } else {
                    let w = js::max(label.width + 2.0 * GROUP_PAD, 80.0);
                    let h = label.height + 2.0 * GROUP_PAD;
                    (View::plain(label, w, h, size), CNode::new(w, h, None))
                }
            }
            (_, Some(cls)) => {
                let view = class_view(&mut styles, cls);
                let c = CNode::new(view.w, view.h, None);
                (view, c)
            }
            (Shape::Note, None) => {
                let label = layout_label(node.label, true, measurer, small, 260.0, 0);
                let (w, h) = (js::max(label.width + 2.0 * PAD_X, 40.0), label.height + 2.0 * TITLE_PAD);
                (View::plain(label, w, h, small), CNode::new(w, h, None))
            }
            _ => {
                let label = layout_label(node.label, false, measurer, small, 200.0, 0);
                let (w, h) = (js::max(label.width, 12.0) + 4.0, js::max(label.height, 12.0));
                (View::plain(label, w, h, small), CNode::new(w, h, None))
            }
        };
        c.parent = node.parent;
        c.seq = i;
        views.push(view);
        cnodes.push(c);
    }

    struct Drawn<'g, 'a> {
        edge: &'g super::graph::GraphEdge<'a>,
        label: Label,
        start_room: f64,
        end_room: f64,
    }
    let mut cedges: Vec<CEdge> = Vec::new();
    let mut drawn: Vec<Drawn> = Vec::new();
    // Edges leave one side of a class and arrive at the other, so a class with many of them
    // is widened until they, and the text at their ends, fit side by side.
    let mut crowd = vec![[0.0f64; 4]; n];
    let meet = |crowd: &mut Vec<[f64; 4]>, item: usize, slot: usize, room: f64| {
        crowd[item][slot] += 1.0;
        if room > crowd[item][slot + 1] {
            crowd[item][slot + 1] = room;
        }
    };
    for edge in &graph.edges {
        let (Some(source), Some(target)) = (edge.source, edge.target) else { continue };
        let label = layout_label(edge.label.unwrap_or_default(), true, measurer, small, 200.0, 0);
        let start_w = card_width(edge.start_label);
        let end_w = card_width(edge.end_label);
        if source == target {
            cnodes[source].w += 2.0 * (LOOP + if label.width > 0.0 { label.width + 12.0 } else { 0.0 });
        } else {
            meet(&mut crowd, source, 0, start_w);
            meet(&mut crowd, target, 2, end_w);
        }
        cedges.push(CEdge {
            src: source,
            dst: target,
            minlen: 1,
            label_w: if label.width > 0.0 { label.width + 12.0 } else { 0.0 },
            label_h: if label.height > 0.0 { label.height + 4.0 } else { 0.0 },
            ..CEdge::default()
        });
        drawn.push(Drawn { edge, label, start_room: start_w, end_room: end_w });
    }

    if root_dir.is_vertical() {
        for i in 0..n {
            if graph.nodes[i].class_node.is_none() {
                continue;
            }
            let mut need = 0.0;
            for slot in [0, 2] {
                let count = crowd[i][slot];
                let room = crowd[i][slot + 1];
                if count > 1.0 {
                    need = js::max(need, (count - 1.0) * if room > 0.0 { room + 24.0 } else { 14.0 } + 24.0);
                }
            }
            need = js::min(need, 480.0);
            if need > views[i].w {
                cnodes[i].w += need - views[i].w;
                views[i].w = need;
            }
        }
    }

    let lettered = drawn.iter().any(|d| d.start_room > 0.0 || d.end_room > 0.0);
    // Cardinalities at both ends of a vertical edge need room for their height between the ranks.
    let mut tall_cards = 0.0;
    if root_dir.is_vertical() {
        let card_height = |raw: &str| {
            if raw.is_empty() { 0.0 } else { js::max(tiny_height, math_text(raw, tiny).map_or(0.0, |label| label.height)) }
        };
        for d in &drawn {
            tall_cards = js::max(tall_cards, card_height(d.edge.start_label) + card_height(d.edge.end_label) - 2.0 * tiny_height);
        }
    }
    let node_sep = number_option(conf, "nodeSpacing", NODE_SEP);
    let layout = compound_layout(
        &mut cnodes,
        &mut cedges,
        root_dir,
        &LayeredOptions {
            node_sep,
            edge_sep: EDGE_SEP,
            rank_sep: number_option(conf, "rankSpacing", if lettered { RANK_SEP + 16.0 } else { RANK_SEP }) + tall_cards,
            port_sep: 20.0,
            apart: true,
            ..LayeredOptions::default()
        },
    );

    // Every edge reaches the middle of a side. Where several share a side they are spread along it,
    // in the order of where they come from. An end with text runs straight for the length of the text,
    // which sits beside it on the side the line then bends toward, away from the neighbors that bend
    // the other way. Neighbors are set apart far enough for the text between them.
    let mut sides: Vec<(usize, Vec<Attach>)> = Vec::new();
    let mut side_at: HashMap<usize, usize> = HashMap::default();
    let mut attach = |cedges: &mut Vec<CEdge>, edge: usize, last: bool, item: usize, room: f64| -> Option<Attach> {
        let route = &mut cedges[edge].route;
        let at = if last { route.len() - 1 } else { 0 };
        let c = &cnodes[item];
        let side = end_side(route[at], c)?;
        let slack = (c.w - views[item].w) / 2.0;
        if side == 1 {
            route[at][0] -= slack;
        } else if side == 3 {
            route[at][0] += slack;
        }
        let across = side & 1;
        let toward = route[if at == 0 { 1 } else { at - 1 }][across];
        let bend = toward - route[at][across];
        let end = Attach { edge, last, toward, order: edge, room, side, after: if across == 1 { bend > 0.0 } else { bend >= 0.0 } };
        let key = item * 4 + side;
        match side_at.get(&key) {
            Some(&k) => sides[k].1.push(end),
            None => {
                side_at.insert(key, sides.len());
                sides.push((key, vec![end]));
            }
        }
        Some(end)
    };
    let mut starts: Vec<Option<Attach>> = Vec::with_capacity(cedges.len());
    let mut ends: Vec<Option<Attach>> = Vec::with_capacity(cedges.len());
    for i in 0..cedges.len() {
        let (src, dst) = (cedges[i].src, cedges[i].dst);
        let routed = src != dst && cedges[i].route.len() >= 2;
        starts.push(if routed { attach(&mut cedges, i, false, src, drawn[i].start_room) } else { None });
        ends.push(if routed { attach(&mut cedges, i, true, dst, drawn[i].end_room) } else { None });
    }
    // Whether a point lies on the border of one of the namespaces around a class.
    let on_border = |item: usize, x: f64, y: f64| {
        let mut g = cnodes[item].parent;
        let mut hops = 0;
        while let Some(at) = g.filter(|_| hops < 10000) {
            let c = &cnodes[at];
            let dx = (x - c.x).abs();
            let dy = (y - c.y).abs();
            if ((dy - c.h / 2.0).abs() < 0.5 && dx <= c.w / 2.0 + 0.5) || ((dx - c.w / 2.0).abs() < 0.5 && dy <= c.h / 2.0 + 0.5) {
                return true;
            }
            g = c.parent;
            hops += 1;
        }
        false
    };
    let mut gaps: Vec<f64> = Vec::new();
    for (key, list) in &mut sides {
        if list.len() < 2 {
            continue;
        }
        let item = *key >> 2;
        let across = *key & 1;
        let length = if across == 1 { views[item].h } else { views[item].w };
        list.sort_by(|a, b| {
            let d = a.toward - b.toward;
            if d != 0.0 && !d.is_nan() { d.total_cmp(&0.0) } else { a.order.cmp(&b.order) }
        });
        let mut total = 0.0;
        for j in 0..list.len() - 1 {
            let (a, b) = (list[j], list[j + 1]);
            let mut gap = if across == 1 { 20.0 } else { 24.0 };
            if a.room > 0.0 && a.after {
                gap += if across == 1 { tiny_height + 6.0 } else { a.room };
            }
            if b.room > 0.0 && !b.after {
                gap += if across == 1 { tiny_height + 6.0 } else { b.room };
            }
            if gaps.len() <= j {
                gaps.push(gap);
            } else {
                gaps[j] = gap;
            }
            total += gap;
        }
        let scale = js::min(1.0, (length - 24.0) / total);
        if scale <= 0.0 {
            continue;
        }
        let mut at = (if across == 1 { cnodes[item].y } else { cnodes[item].x }) - (total * scale) / 2.0;
        for (j, end) in list.iter().enumerate() {
            let route = &mut cedges[end.edge].route;
            let last = route.len() - 1;
            let end_at = if end.last { last } else { 0 };
            // An edge that crosses the border of the class's namespace close by runs straight to it:
            // the point where it crosses moves into line with its end.
            let first = if end.last { last - 1 } else { 1 };
            let mut border = None;
            let mut k = first;
            while (route[k][across] - route[first][across]).abs() < 0.5 {
                if on_border(item, route[k][0], route[k][1]) {
                    border = Some(k);
                    break;
                }
                if end.last {
                    if k == 0 {
                        break;
                    }
                    k -= 1;
                } else {
                    k += 1;
                    if k > last {
                        break;
                    }
                }
            }
            if let Some(border) = border.filter(|_| (route[first][across] - at).abs() <= 24.0) {
                let (from, to) = if first <= border { (first, border) } else { (border, first) };
                for point in &mut route[from..=to] {
                    point[across] = at;
                }
            }
            route[end_at][across] = at;
            at += gaps.get(j).copied().unwrap_or(f64::NAN) * scale;
        }
    }

    let straighten = |route: &mut Vec<[f64; 3]>, end: Option<Attach>, room: f64, first: bool| {
        let Some(end) = end.filter(|_| room > 0.0) else { return };
        let across = end.side & 1;
        let at = if first { 0 } else { route.len() - 1 };
        let along = 1 - across;
        let reach = (route[if first { 1 } else { at - 1 }][along] - route[at][along]).abs();
        let length = js::min(if across == 1 { room + 10.0 } else { tiny_height + 6.0 }, reach * 0.35);
        if length < 4.0 {
            return;
        }
        let mut point = route[at];
        point[along] += if end.side == 0 || end.side == 3 { -1.0 } else { 1.0 } * length;
        route.insert(if first { 1 } else { at }, point);
    };
    for i in 0..cedges.len() {
        straighten(&mut cedges[i].route, starts[i], drawn[i].start_room, true);
        straighten(&mut cedges[i].route, ends[i], drawn[i].end_room, false);
    }

    let mut min_x = 0.0;
    let mut min_y = 0.0;
    let mut max_x = layout.width;
    let mut max_y = layout.height;
    let mut cards: Vec<Card> = Vec::new();
    let mut card = |parent: usize, raw: &str, width: f64, (x, y): (f64, f64), side: usize, after: bool| {
        if raw.is_empty() {
            return;
        }
        let math = math_text(raw, tiny);
        let h = math.as_ref().map_or(tiny_height, |math| js::max(tiny_height, math.height));
        let (mut cx, mut cy) = (x, y);
        if side & 1 == 1 {
            cx += if side == 3 { -1.0 } else { 1.0 } * (5.0 + width / 2.0);
            cy += if after { 1.0 } else { -1.0 } * (7.0 + h / 2.0);
        } else {
            cx += if after { 1.0 } else { -1.0 } * (9.0 + width / 2.0);
            cy += if side == 0 { -1.0 } else { 1.0 } * (3.0 + h / 2.0);
        }
        cards.push(Card { text: decode_entities(raw).into_owned(), math, x: cx, y: cy, w: width, h, parent });
        min_x = js::min(min_x, cx - width / 2.0);
        max_x = js::max(max_x, cx + width / 2.0);
        min_y = js::min(min_y, cy - h / 2.0);
        max_y = js::max(max_y, cy + h / 2.0);
    };
    let mut loop_seen: HashMap<usize, usize> = HashMap::default();
    let mut loop_at = vec![0usize; cedges.len()];
    for (i, ce) in cedges.iter_mut().enumerate() {
        let d = &drawn[i];
        if ce.src == ce.dst {
            let k = *loop_seen.get(&ce.src).unwrap_or(&0);
            loop_seen.insert(ce.src, k + 1);
            loop_at[i] = k;
            let c = &cnodes[ce.src];
            let view = &views[ce.src];
            let x = c.x + view.w / 2.0;
            let spread = js::min(view.h / 2.0 - 4.0, 8.0 + k as f64 * 6.0);
            card(ce.src, d.edge.start_label, d.start_room, (x, c.y - spread), 1, false);
            card(ce.dst, d.edge.end_label, d.end_room, (x, c.y + spread), 1, true);
            ce.label_x = c.x + view.w / 2.0 + LOOP + k as f64 * 8.0 + 4.0 + ce.label_w / 2.0;
            ce.label_y = c.y;
        } else if ce.route.len() >= 2 {
            let (first, last) = (ce.route[0], ce.route[ce.route.len() - 1]);
            let from = starts[i];
            let to = ends[i];
            card(ce.src, d.edge.start_label, d.start_room, (first[0], first[1]), from.map_or(2, |e| e.side), from.is_none_or(|e| e.after));
            card(ce.dst, d.edge.end_label, d.end_room, (last[0], last[1]), to.map_or(0, |e| e.side), to.is_none_or(|e| e.after));
        }
    }

    if let Some(available) = options.max_width.filter(|&w| w > 0.0 && max_x - min_x + 2.0 * pad > w) {
        let mut all = cnodes.clone();
        all.extend(cards.iter().map(|item| CNode { x: item.x, y: item.y, ..CNode::new(item.w, item.h, Some(item.parent)) }));
        if let Some(wrapped) = wrap_components(&mut all, &mut cedges, js::max(1.0, available - 2.0 * pad), node_sep) {
            for (item, c) in cards.iter_mut().zip(&all[n..]) {
                item.x = c.x;
                item.y = c.y;
            }
            all.truncate(n);
            cnodes = all;
            min_x = 0.0;
            min_y = 0.0;
            max_x = wrapped.width;
            max_y = wrapped.height;
        }
    }

    let ox = pad - min_x;
    let oy = pad - min_y;
    let width = (max_x - min_x + 2.0 * pad).ceil();
    let height = (max_y - min_y + 2.0 * pad).ceil();
    let mut links: Vec<LinkInfo> = Vec::new();

    let mut crossings = Crossings::default();
    if graph.nodes.first().is_some_and(GraphNode::is_group) {
        for e in &cedges {
            crossings.mark(&e.route);
        }
    }

    let mut class_svg = |view: &View, cls: &ClassNode, id: &str, at: &str| -> String {
        let (w, h, style) = (view.w, view.h, &view.style);
        let left = -w / 2.0;
        let top = -h / 2.0;
        let member_size = js::round(view.font_size * 0.875);
        let line_height = js::round(member_size * 1.5);
        let mut body = text!(
            r#"<rect x="{}" y="{}" width="{}" height="{}" fill="var(--_s)" stroke="var(--_b)"{}/>"#,
            num(left),
            num(top),
            num(w),
            num(h),
            rounded(&style.shape)
        );
        let ink = ink_fill(&style.shape, &style.text, None);
        let muted = if ink.is_empty() { r#" fill="var(--_m)""# } else { ink.as_str() };
        let first = top + view.title_h;
        let second = first + view.attributes_h;
        if h > view.title_h {
            let stroke = style.stroke.as_ref().map_or(String::new(), |stroke| text!(r#" style="stroke:{}""#, esc(stroke)));
            body += &text!(
                r#"<path class="pele-divider" d="M{},{}H{}M{},{}H{}" fill="none" stroke="var(--_b)"{stroke}/>"#,
                num(left),
                num(first),
                num(-left),
                num(left),
                num(second),
                num(-left)
            );
        }
        let mut y = top + TITLE_PAD;
        for annotation in &view.annotations {
            match annotation {
                Annotation::Text(text) => {
                    body += &text!(
                        r#"<text class="pele-annotation" x="0" y="{}" text-anchor="middle" font-size="{}"{muted}>{}</text>"#,
                        num(y + tiny_height / 2.0 + tiny * 0.35),
                        js::string(tiny),
                        esc(text)
                    );
                    y += tiny_height;
                }
                Annotation::Math(label) => {
                    let h = js::max(tiny_height, label.height);
                    let attrs = text!(r#" class="pele-annotation" font-size="{}"{muted}"#, js::string(tiny));
                    body += &label_svg(label, 0.0, y + h / 2.0, &attrs, icons);
                    y += h;
                }
            }
        }
        let title_size = if view.font_size == size { String::new() } else { text!(r#" font-size="{}""#, num(view.font_size)) };
        let attrs = text!(r#" class="pele-label"{title_size} font-weight="var(--_hw)"{ink}{}"#, style.text);
        body += &label_svg(&view.label, 0.0, (y + first - TITLE_PAD) / 2.0, &attrs, icons);
        let lines = |list: &[Line], kind: &str, from: f64| -> String {
            let mut out = String::new();
            let mut baseline = from + SECTION_PAD + line_height / 2.0 + member_size * 0.35;
            for line in list {
                let mark = match line.classifier {
                    Some('$') if !style.text.is_empty() => {
                        text!(r#" pele-static"{}text-decoration:underline""#, &style.text[..style.text.len() - 1])
                    }
                    Some('$') => r#" pele-static" style="text-decoration:underline""#.to_string(),
                    Some('*') => text!(r#" pele-abstract" font-style="italic"{}"#, style.text),
                    _ => text!("\"{}", style.text),
                };
                out += &text!(
                    r#"<text class="pele-member pele-{kind}{mark} x="{}" y="{}">{}</text>"#,
                    num(left + PAD_X),
                    num(baseline),
                    esc(&line.text)
                );
                baseline += line_height;
            }
            out
        };
        if !view.attributes.is_empty() || !view.methods.is_empty() {
            body += &text!(
                r#"<g class="pele-members" font-size="{}"{ink}{}>{}{}</g>"#,
                js::string(member_size),
                if mono(style) { text!(r#" font-family="{FONT_MONO}""#) } else { String::new() },
                lines(&view.attributes, "attribute", first),
                lines(&view.methods, "method", second)
            );
        }
        if let Some(tooltip) = cls.tooltip.as_deref().filter(|t| !t.is_empty()) {
            body = text!("<title>{}</title>{body}", esc_text(tooltip));
        }
        if let Some(link) = cls.link.as_deref().filter(|l| !l.is_empty()) {
            let target = match cls.link_target.as_deref() {
                Some(target) if TARGETS.contains(&target) => text!(r#" target="{target}""#),
                _ => String::new(),
            };
            body = linked(body, link, &cls.id, &mut links, options, &target);
        }
        let css = cls
            .css_classes
            .strip_prefix("default")
            .map_or(cls.css_classes.as_str(), |rest| rest.strip_prefix(|c: char| js::is_space(c)).unwrap_or(rest));
        text!(r#"<g class="pele-node pele-class{}" data-id="{id}"{at}>{body}</g>"#, class_names(css))
    };

    let mut clusters = String::new();
    let mut struck_titles = String::new();
    let mut nodes_out = String::new();
    for (i, (view, node)) in views.iter().zip(&graph.nodes).enumerate() {
        let c = &cnodes[i];
        let x = c.x + ox;
        let y = c.y + oy;
        let id = esc_text(node.id);
        let w = if c.is_group { c.w } else { view.w };
        let h = if c.is_group { c.h } else { view.h };
        if node.is_group() {
            let title_x = if c.is_group { crossings.title_x(c, view.label.width, GROUP_PAD) } else { c.x };
            let title_y = y - h / 2.0 + 8.0 + view.label.height / 2.0;
            let title_attrs = r#" class="pele-cluster-label" fill="var(--_m)""#;
            let struck = c.is_group && crossings.cross_title(c, view.label.width, title_x);
            if struck {
                struck_titles += &struck_title(&view.label, (title_x + ox, title_y), title_attrs, &id, &cnodes, i, None);
            }
            clusters += &text!(
                r#"<g class="pele-cluster pele-namespace" data-id="{id}"><rect x="{}" y="{}" width="{}" height="{}" fill="var(--_a)" fill-opacity="0.5" stroke="var(--_b)"{ROUNDED}/>{}</g>"#,
                num(x - w / 2.0),
                num(y - h / 2.0),
                num(w),
                num(h),
                if struck { String::new() } else { label_svg(&view.label, title_x + ox, title_y, title_attrs, None) }
            );
            continue;
        }
        let at = text!(r#" transform="translate({},{})""#, num(x), num(y));
        if let Some(cls) = node.class_node {
            nodes_out += &class_svg(view, cls, &id, &at);
        } else if node.shape == Shape::Note {
            let r = w / 2.0;
            let t = -h / 2.0;
            nodes_out += &text!(
                r#"<g class="pele-node pele-note" data-id="{id}"{at}><path d="M{},{}H{}L{},{}V{}H{}Z" fill="var(--_a)" stroke="var(--_b)" stroke-linejoin="round"/><path d="M{},{}V{}H{}" fill="none" stroke="var(--_b)" stroke-linejoin="round"/>{}</g>"#,
                num(-r),
                num(t),
                num(r - FOLD),
                num(r),
                num(t + FOLD),
                num(-t),
                num(-r),
                num(r - FOLD),
                num(t),
                num(t + FOLD),
                num(r),
                label_svg(&view.label, 0.0, 0.0, &text!(r#" class="pele-label" font-size="{}""#, js::string(small)), icons)
            );
        } else {
            nodes_out += &text!(
                r#"<g class="pele-node pele-interface" data-id="{id}"{at}>{}</g>"#,
                label_svg(&view.label, 0.0, 0.0, &text!(r#" class="pele-label" font-size="{}""#, js::string(small)), icons)
            );
        }
    }

    let mut edges_out = String::new();
    let mut labels_out = String::new();
    for (i, ce) in cedges.iter_mut().enumerate() {
        let d = &drawn[i];
        let edge = d.edge;
        let start_trim = class_marker_trim(edge.start);
        let end_trim = class_marker_trim(edge.end);
        let path = if ce.src == ce.dst {
            let c = &cnodes[ce.src];
            let view = &views[ce.src];
            let k = loop_at[i] as f64;
            let x = c.x + ox + view.w / 2.0;
            let y = c.y + oy;
            let spread = js::min(view.h / 2.0 - 4.0, 8.0 + k * 6.0);
            let reach = LOOP + k * 8.0;
            EdgePath {
                d: text!(
                    "M{},{}C{},{} {},{} {},{}",
                    num(x + start_trim),
                    num(y - spread),
                    num(x + reach + start_trim),
                    num(y - spread),
                    num(x + reach + end_trim),
                    num(y + spread),
                    num(x + end_trim),
                    num(y + spread)
                ),
                sx: x,
                sy: y - spread,
                sdx: -1.0,
                sdy: 0.0,
                ex: x,
                ey: y + spread,
                edx: -1.0,
                edy: 0.0,
            }
        } else {
            for point in &mut ce.route {
                point[0] += ox;
                point[1] += oy;
            }
            route_path(&ce.route, None, (start_trim, end_trim), (own_reach(start_trim), own_reach(end_trim)))
        };
        let attrs = if edge.dashed {
            r#" stroke-dasharray="6 4""#
        } else if edge.dotted {
            r#" stroke-dasharray="2 4""#
        } else {
            ""
        };
        edges_out += &text!(
            r#"<g class="pele-edge{}" data-id="{}"><path d="{}"{attrs}/>{}{}</g>"#,
            if edge.dotted { " pele-note-edge" } else { " pele-relation" },
            esc_text(&edge.id),
            path.d,
            class_marker(edge.start, path.sx, path.sy, path.sdx, path.sdy, LINE),
            class_marker(edge.end, path.ex, path.ey, path.edx, path.edy, LINE)
        );
        if d.label.width > 0.0 {
            labels_out += &edge_label_svg(&edge.id, &d.label, ce.label_x + ox, ce.label_y + oy, "", icons);
        }
    }

    let mut cards_out = String::new();
    for item in &cards {
        cards_out += &match &item.math {
            Some(math) => label_svg(math, item.x + ox, item.y + oy, r#" class="pele-cardinality""#, icons),
            None => text!(
                r#"<text class="pele-cardinality" x="{}" y="{}" text-anchor="middle">{}</text>"#,
                num(item.x + ox),
                num(item.y + oy + tiny * 0.35),
                esc(&item.text)
            ),
        };
    }

    let mut content = String::new();
    if !clusters.is_empty() {
        content += &text!(r#"<g class="pele-clusters">{clusters}</g>"#);
    }
    if !edges_out.is_empty() {
        content += &text!(r#"<g class="pele-edges" fill="none" stroke="{LINE}" stroke-linecap="round">{edges_out}</g>"#);
    }
    if !struck_titles.is_empty() {
        content += &text!(r#"<g class="pele-cluster-titles">{struck_titles}</g>"#);
    }
    if !labels_out.is_empty() {
        content += &text!(r#"<g class="pele-edge-labels" font-size="{}">{labels_out}</g>"#, js::string(small));
    }
    if !cards_out.is_empty() {
        content += &text!(r#"<g class="pele-cardinalities" font-size="{}" fill="var(--_m)">{cards_out}</g>"#, js::string(tiny));
    }
    content += &text!(r#"<g class="pele-nodes">{nodes_out}</g>"#);
    let titled = with_title(db.title.as_deref(), measurer, size, pad, width, height, content);
    let acc = Accessible { title: db.acc_title.clone(), descr: db.acc_descr.clone() };
    let svg = svg_document("class", titled.width, titled.height, size, options, &acc, &titled.content);
    Rendered { svg, width: titled.width, height: titled.height, links }
}
