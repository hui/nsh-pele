use super::common::fit_width::{title_room, turn_to_fit};
use super::common::outline::{Decoration, NodeType, OutlineDb, parse_outline};
use crate::core::{Diagram, Model, Source};
use crate::error::{PeleError, Result};
use crate::js;
use crate::svg::builder::{esc_text, icon_svg, label_svg, num};
use crate::svg::root::{Accessible, svg_document};
use crate::svg::shapes::{draw_shape, shape_inset, shape_size};
use crate::svg::theme::{class_names, series_color};
use crate::svg::title::{TITLE_ATTRS, title_label};
use crate::text::icons::has_icon;
use crate::text::label::{Label, label_line, layout_label, line_middle};
use crate::types::{IconResolver, RenderOptions, Rendered};
use crate::value::Config;

pub static DIAGRAM: Diagram = Diagram { section: "mindmap", keep_comments: false, math: true, parse };

const SECTIONS: usize = 11;

struct Node {
    node_id: String,
    level: i64,
    descr: String,
    kind: NodeType,
    children: Vec<usize>,
    // Index of the first-level branch the node belongs to, wrapping after eleven as in Mermaid.
    section: Option<usize>,
    class: Option<String>,
    icon: Option<String>,
}

#[derive(Default)]
struct Mindmap {
    title: Option<String>,
    // In source order, which is depth-first. The first node is the root.
    nodes: Vec<Node>,
    base_level: i64,
    // The chain of nodes that can still take children, with strictly increasing levels.
    open: Vec<usize>,
}

impl OutlineDb for Mindmap {
    fn add_node(&mut self, level: usize, id: &str, descr: &str, kind: NodeType, _: Option<&str>) -> Result<()> {
        let is_root = self.nodes.is_empty();
        if is_root {
            self.base_level = level as i64;
        }
        let level = level as i64 - self.base_level;

        // Mermaid's parent is the last node with a smaller indentation, wherever it is in the tree.
        let mut depth = self.open.len();
        while depth > 0 && self.nodes[self.open[depth - 1]].level >= level {
            depth -= 1;
        }
        let parent = depth.checked_sub(1).map(|d| self.open[d]);
        if parent.is_none() && !is_root {
            return Err(PeleError::semantic(text!("There can be only one root. No parent could be found for (\"{descr}\")")));
        }
        let index = self.nodes.len();
        let mut node = Node {
            node_id: id.into(),
            level,
            descr: descr.into(),
            kind,
            children: Vec::new(),
            section: None,
            class: None,
            icon: None,
        };
        if let Some(p) = parent {
            node.section = if p == 0 { Some(self.nodes[p].children.len() % SECTIONS) } else { self.nodes[p].section };
            self.nodes[p].children.push(index);
        }
        self.open.truncate(depth);
        self.open.push(index);
        self.nodes.push(node);
        Ok(())
    }

    // Mermaid throws a TypeError when a decoration comes before any node. Here it is ignored.
    fn decorate_node(&mut self, decoration: Decoration) {
        let Some(node) = self.nodes.last_mut() else { return };
        match decoration {
            Decoration::Icon(icon) if !icon.is_empty() => node.icon = Some(icon.into()),
            Decoration::Class(class) if !class.is_empty() => node.class = Some(class.into()),
            _ => {}
        }
    }
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut db = Mindmap { title: source.title, ..Mindmap::default() };
    parse_outline(source.text, &mut db, false)?;
    Ok(Box::new(db))
}

// A node without delimiters is text on a line, except the root.
fn shape_of(kind: NodeType) -> &'static str {
    match kind {
        NodeType::Default => "",
        NodeType::RoundedRect => "rounded",
        NodeType::Rect => "rect",
        NodeType::Circle => "circle",
        NodeType::Cloud => "cloud",
        NodeType::Bang => "bang",
        NodeType::Hexagon => "hex",
    }
}
const ROOT_SHAPE: &str = "stadium";

const GAP_X: f64 = 36.0;
const GAP_Y: f64 = 8.0;
// Between two subtrees, of which at least one has children of its own.
const GROUP_GAP: f64 = 18.0;
const BRANCH_GAP_X: f64 = 52.0;
const BRANCH_GAP_Y: f64 = 28.0;
const TEXT_PAD: f64 = 6.0;
const PILL_PAD: f64 = 12.0;
const TINT: f64 = 0.22;
const ICON_GAP: f64 = 6.0;
// Running down, each level is set in by this much, and links leave a node this far from its left edge.
const INDENT: f64 = 28.0;
const STEM: f64 = 12.0;
const BEND: f64 = 8.0;
const ROW_GAP: f64 = 10.0;

const LABEL_ATTRS: &str = r#" class="pele-label""#;

// A label with each line starting at `left`, for an outline, where centered lines would look ragged.
fn left_label(label: &Label, left: f64, cy: f64, icons: Option<&IconResolver>) -> String {
    if label.lines.len() < 2 {
        return label_svg(label, left + label.width / 2.0, cy, LABEL_ATTRS, icons);
    }
    let top = cy - label.height / 2.0;
    let mut out = String::new();
    for k in 0..label.lines.len() {
        out += &label_svg(&label_line(label, k), left + label.widths[k] / 2.0, top + line_middle(label, k), LABEL_ATTRS, icons);
    }
    out
}

impl Model for Mindmap {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        turn_to_fit(options, |down| Ok(self.draw(config, options, down)))
    }
}

// Stacks subtrees top to bottom and returns the height at which their parent's anchor belongs,
// and the height of the stack.
fn stack(list: &[usize], nodes: &[Node], gap: f64, extent: &[f64], own: &[f64], anchor: &[f64], rel: &mut [f64]) -> (f64, f64) {
    let mut y = 0.0;
    let mut last = 0.0;
    for (k, &c) in list.iter().enumerate() {
        rel[c] = y;
        let grouped = !nodes[c].children.is_empty() || list.get(k + 1).is_some_and(|&next| !nodes[next].children.is_empty());
        last = if grouped { js::max(gap, GROUP_GAP) } else { gap };
        y += extent[c] + last;
    }
    let stacked = y - last;
    let (a, b) = (list[0], list[list.len() - 1]);
    ((rel[a] + own[a] + anchor[a] + rel[b] + own[b] + anchor[b]) / 2.0, stacked)
}

impl Mindmap {
    // `down` draws the map as an outline: the root at the top, and each level set in under its parent.
    // It is far narrower than branches spreading to both sides, and as tall as it needs to be.
    fn draw(&self, config: &Config, options: &RenderOptions, down: bool) -> Rendered {
        let size = options.font_size.unwrap_or(16.0);
        let measurer = options.measurer();
        let measurer = &*measurer;
        let pad = options.padding.unwrap_or(8.0);
        let icons = options.icons.as_ref();
        let max_node_width = config.object("mindmap").and_then(|c| c.number("maxNodeWidth"));
        let wrap = max_node_width.filter(|&w| w > 0.0).map_or(200.0, |w| js::min(w, 2000.0));
        let glyph = size * 1.25;

        let nodes = &self.nodes;
        let n = nodes.len();
        let mut parent = vec![0; n];
        let mut depth = vec![0usize; n];
        for i in 0..n {
            for &child in &nodes[i].children {
                parent[child] = i;
                depth[child] = depth[i] + 1;
            }
        }
        // An outline has the width the host gives it, less what its level is set in.
        let room = match options.max_width {
            Some(width) if down && width > 0.0 => width - 2.0 * pad,
            _ => f64::INFINITY,
        };
        let mut labels = Vec::with_capacity(n);
        let mut shapes = Vec::with_capacity(n);
        let mut w = vec![0.0; n];
        let mut h = vec![0.0; n];
        let mut dy = vec![0.0; n];
        // Where links meet the node, measured down from its top: its middle.
        let mut anchor = vec![0.0; n];
        // Whether the host has the node's icon. One it does not have takes no room.
        let mut drawn = vec![false; n];

        for (i, node) in nodes.iter().enumerate() {
            drawn[i] = node.icon.as_deref().is_some_and(has_icon);
            let reserved = if drawn[i] { glyph + ICON_GAP } else { 0.0 };
            let fit = js::min(wrap, js::max(72.0, room - depth[i] as f64 * INDENT - 2.0 * TEXT_PAD - reserved));
            let label = layout_label(&node.descr, true, measurer, size, fit, 0);
            let tw = label.width + if drawn[i] { glyph + if label.width > 0.0 { ICON_GAP } else { 0.0 } } else { 0.0 };
            let th = js::max(label.height, js::round(size * 1.5));
            let mut shape = match shape_of(node.kind) {
                "" if i == 0 => ROOT_SHAPE,
                shape => shape,
            };
            // In an outline the root heads a column, and the trunk drops from under its left end. A circle
            // or a cloud would stand wide of that, so the root is a pill there unless it is a box already.
            if down && i == 0 && shape != "rect" && shape != "rounded" {
                shape = ROOT_SHAPE;
            }
            if shape.is_empty() {
                // A node with no shape of its own is plain text when it ends a branch, and text in a
                // tinted pill when the branch goes on from it, which sets the levels apart.
                let pill = !node.children.is_empty();
                w[i] = tw + 2.0 * if pill { PILL_PAD } else { TEXT_PAD };
                h[i] = th + if pill { 6.0 } else { 0.0 };
                anchor[i] = h[i] / 2.0;
            } else {
                let s = shape_size(shape, tw, th);
                w[i] = s.w;
                h[i] = s.h;
                dy[i] = s.dy;
                anchor[i] = s.h / 2.0;
            }
            shapes.push(shape);
            labels.push(label);
        }

        // Each subtree takes a band of height `extent`. `rel` is a subtree's offset among its siblings,
        // `own` the node's offset inside its band, and `kids` the offset of its children's bands.
        let mut extent = vec![0.0; n];
        let mut rel = vec![0.0; n];
        let mut own = vec![0.0; n];
        let mut kids = vec![0.0; n];

        // Nodes are in depth-first order, so going backwards visits children before their parent.
        for i in (1..n).rev() {
            let children = &nodes[i].children;
            if children.is_empty() {
                extent[i] = h[i];
                continue;
            }
            let (middle, stacked) = stack(children, nodes, GAP_Y, &extent, &own, &anchor, &mut rel);
            let top = middle - anchor[i];
            let low = js::min(0.0, top);
            extent[i] = js::max(stacked, top + h[i]) - low;
            own[i] = top - low;
            kids[i] = -low;
        }

        let mut x = vec![0.0; n];
        let mut y = vec![0.0; n];
        let mut band = vec![0.0; n];
        let mut side = vec![0.0; n];
        // Running down: how far the trunk under each node has been drawn.
        let mut trunk = vec![0.0; n];

        if down {
            // Nodes are in depth-first order, which is the order of an outline's rows.
            let mut row = 0.0;
            for i in 0..n {
                if i > 0 && parent[i] == 0 {
                    row += ROW_GAP;
                }
                x[i] = depth[i] as f64 * INDENT + w[i] / 2.0;
                y[i] = row;
                row += h[i] + ROW_GAP;
            }
        } else if n > 0 {
            // The first branches go right and the rest left, split where the two sides are closest in height.
            let branches = &nodes[0].children;
            let count = branches.len();
            let mut total = 0.0;
            for &branch in branches {
                total += extent[branch];
            }
            let mut split = count;
            let mut best = f64::INFINITY;
            let mut right = 0.0;
            for k in 1..count {
                right += extent[branches[k - 1]];
                let diff = (2.0 * right - total + (2.0 * k as f64 - count as f64) * BRANCH_GAP_Y).abs();
                if diff < best {
                    best = diff;
                    split = k;
                }
            }
            for (from, to, dir) in [(0, split, 1.0), (split, count, -1.0)] {
                if from >= count {
                    break;
                }
                let list = &branches[from..to];
                let (middle, _) = stack(list, nodes, BRANCH_GAP_Y, &extent, &own, &anchor, &mut rel);
                for &c in list {
                    band[c] = rel[c] - middle;
                    side[c] = dir;
                }
            }
            y[0] = -h[0] / 2.0;
            for i in 0..n {
                if i > 0 {
                    y[i] = band[i] + own[i];
                }
                for &c in &nodes[i].children {
                    if i > 0 {
                        side[c] = side[i];
                        band[c] = band[i] + kids[i] + rel[c];
                    }
                    x[c] = x[i] + side[c] * (w[i] / 2.0 + if i > 0 { GAP_X } else { BRANCH_GAP_X } + w[c] / 2.0);
                }
            }
        }

        let (mut min_x, mut max_x, mut min_y, mut max_y) = (0.0, 0.0, 0.0, 0.0);
        let mut out = String::new();
        let mut edges = String::new();
        let mut body = String::new();
        let mut color = String::new();
        let flush = |out: &mut String, edges: &mut String, body: &mut String, color: &str, section: Option<usize>| {
            if body.is_empty() {
                return;
            }
            put!(
                out,
                r#"<g class="pele-branch pele-section-{}"><g class="pele-edges" fill="none" stroke="{color}" stroke-width="1.5">{edges}</g>{body}</g>"#,
                section.unwrap_or(0)
            );
            edges.clear();
            body.clear();
        };

        // The root is drawn last, on top of the links that leave it.
        for k in 1..=n {
            let i = k % n;
            let node = &nodes[i];
            let shape = shapes[i];
            let label = &labels[i];
            let cx = x[i];
            let top = y[i];
            min_x = js::min(min_x, cx - w[i] / 2.0);
            max_x = js::max(max_x, cx + w[i] / 2.0);
            min_y = js::min(min_y, top);
            max_y = js::max(max_y, top + h[i]);

            if i == 0 || parent[i] == 0 {
                flush(&mut out, &mut edges, &mut body, &color, nodes[k - 1].section);
            }
            if i > 0 && parent[i] == 0 {
                color = series_color(node.section.unwrap_or(0));
            }
            if i > 0 && down {
                let p = parent[i];
                // The link drops from under its parent and turns in to the node's left. It starts where
                // the link to the sibling above turned in, so each stretch of a shared trunk has one color.
                // Under the root's rounded end, the trunk starts where that end has come down to the bottom.
                let stem = if p == 0 { js::min(js::max(STEM, h[0] / 2.0), INDENT - BEND) } else { STEM };
                let x1 = x[p] - w[p] / 2.0 + js::min(stem, w[p] / 2.0);
                let y1 = if trunk[p] != 0.0 && !f64::is_nan(trunk[p]) { trunk[p] } else { y[p] + h[p] };
                let left = cx - w[i] / 2.0;
                let x2 = left + if shape.is_empty() { 0.0 } else { shape_inset(shape, w[i], h[i], 3, 0.0) };
                let y2 = top + anchor[i];
                let bend = js::max(0.0, js::min(BEND, js::min(x2 - x1, y2 - y1)));
                // The next link carries on from where this one leaves the trunk, so the trunk has no gap.
                trunk[p] = y2 - bend;
                put!(
                    edges,
                    r#"<path class="pele-edge" d="M{},{}V{}Q{},{} {},{}H{}"/>"#,
                    num(x1),
                    num(y1),
                    num(y2 - bend),
                    num(x1),
                    num(y2),
                    num(x1 + bend),
                    num(y2),
                    num(x2)
                );
            } else if i > 0 {
                let p = parent[i];
                let dir = side[i];
                let from = if dir > 0.0 { 1 } else { 3 };
                let x1 = x[p] + dir * (w[p] / 2.0 - if shapes[p].is_empty() { 0.0 } else { shape_inset(shapes[p], w[p], h[p], from, 0.0) });
                let y1 = y[p] + anchor[p];
                let near = cx - (dir * w[i]) / 2.0;
                let x2 = near + if shape.is_empty() { 0.0 } else { dir * shape_inset(shape, w[i], h[i], 4 - from, 0.0) };
                let y2 = top + anchor[i];
                let mid = num((x1 + x2) / 2.0);
                put!(
                    edges,
                    r#"<path class="pele-edge" d="M{},{}C{mid},{} {mid},{} {},{}"/>"#,
                    num(x1),
                    num(y1),
                    num(y1),
                    num(y2),
                    num(x2),
                    num(y2)
                );
            }

            let pill = shape.is_empty() && !node.children.is_empty();
            // Every node off the root is filled with a tint of its branch's color and outlined in it,
            // whether its shape was given in the source or is the pill of a node that branches.
            // The root is neutral.
            let tint = text!(r#" fill="{color}" fill-opacity="{TINT}" stroke="{color}""#);
            let mut inner = if !shape.is_empty() {
                if i > 0 {
                    draw_shape(shape, w[i], h[i], &tint, &text!(r#" stroke="{color}""#))
                } else {
                    draw_shape(shape, w[i], h[i], r#" fill="var(--_s)" stroke="var(--_b)""#, r#" stroke="var(--_b)""#)
                }
            } else if pill {
                text!(
                    r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}"{tint}/>"#,
                    num(-w[i] / 2.0),
                    num(-h[i] / 2.0),
                    num(w[i]),
                    num(h[i]),
                    num(h[i] / 2.0)
                )
            } else {
                String::new()
            };
            let mut shift = 0.0;
            if let Some(icon) = node.icon.as_deref().filter(|_| drawn[i]) {
                shift = (glyph + if label.width > 0.0 { ICON_GAP } else { 0.0 }) / 2.0;
                inner += &icon_svg(icon, -shift - label.width / 2.0, dy[i] - glyph / 2.0, glyph, icons);
            }
            let kind = match shape {
                "" if pill => "branch",
                "" => "text",
                shape => shape,
            };
            let text = if down && shape.is_empty() {
                left_label(label, shift - label.width / 2.0, dy[i], icons)
            } else {
                label_svg(label, shift, dy[i], LABEL_ATTRS, icons)
            };
            let group = text!(
                r#"<g class="pele-node pele-shape-{kind}{}{}" data-id="{}" transform="translate({},{})">{inner}{text}</g>"#,
                if i > 0 { "" } else { " pele-root" },
                class_names(node.class.as_deref().unwrap_or_default()),
                esc_text(&node.node_id),
                num(cx),
                num(top + h[i] / 2.0)
            );
            if i > 0 {
                body += &group;
            } else {
                out += &group;
            }
        }

        let title = title_label(self.title.as_deref(), measurer, size, title_room(options));
        let title_height = if title.height > 0.0 { title.height + 16.0 } else { 0.0 };
        let width = js::max(max_x - min_x, title.width);
        let total_width = (width + 2.0 * pad).ceil();
        let total_height = (max_y - min_y + title_height + 2.0 * pad).ceil();
        let mut content = label_svg(&title, total_width / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
        put!(
            content,
            r#"<g transform="translate({},{})">{out}</g>"#,
            num(pad - min_x + (width - max_x + min_x) / 2.0),
            num(pad + title_height - min_y)
        );
        let svg = svg_document("mindmap", total_width, total_height, size, options, &Accessible::default(), &content);
        Rendered { svg, width: total_width, height: total_height, links: Vec::new() }
    }
}
