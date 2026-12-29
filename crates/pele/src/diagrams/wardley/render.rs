use super::builder::{Class, Flow, Node};
use super::model::WardleyModel;
use crate::diagrams::common::fit_width::fit_width;
use crate::error::Result;
use crate::js;
use crate::svg::builder::{esc, esc_text, label_svg, num, shared_style, span_style, text_style};
use crate::svg::edges::{marker, marker_trim};
use crate::svg::root::svg_document;
use crate::svg::theme::ROUNDED;
use crate::svg::title::TITLE_ATTRS;
use crate::text::label::{Label, layout_label};
use crate::text::measurer::{TextMeasurer, style};
use crate::types::{IconResolver, RenderOptions, Rendered};
use crate::value::Config;
use std::f64::consts::{PI, SQRT_2};

const DEFAULT_STAGES: [&str; 4] = ["Genesis", "Custom Built", "Product", "Commodity"];
// Mermaid's canvas has this much room around the plot on every side.
const CANVAS_MARGIN: f64 = 48.0;
const R: f64 = 6.0;
const SQUARE: f64 = 10.0;
const LABEL_OFFSET: f64 = 8.0;
const PIPELINE_PAD: f64 = 15.0;
const FORCE_WIDTH: f64 = 60.0;
const FORCE_HEIGHT: f64 = 30.0;
const FORCE_HEAD: f64 = 20.0;
const ACCENT: &str = "var(--_c)";
const LINE: &str = "var(--_l)";

struct Placed<'a> {
    x: f64,
    y: f64,
    node: &'a Node,
}

fn setting(config: &Config, key: &str, fallback: f64, min: f64, max: f64) -> f64 {
    config.object("wardley-beta").and_then(|c| c.number(key)).filter(|&value| value >= min && value <= max).unwrap_or(fallback)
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

// Writes a label with its lines starting at x and its first baseline at y.
fn start_label(label: &Label, x: f64, y: f64, attrs: &str) -> String {
    let shared = shared_style(label);
    let mut body = String::new();
    let mut baseline = y;
    for line in &label.lines {
        let mut first = true;
        for span in line {
            if span.icon.is_some() {
                continue;
            }
            let at = if first { text!(r#" x="{}" y="{}""#, num(x), num(baseline)) } else { String::new() };
            put!(body, "<tspan{at}{}>{}</tspan>", span_style(span.style & !shared), esc(&span.text));
            first = false;
        }
        baseline += label.line_height;
    }
    if body.is_empty() { body } else { text!(r#"<text{} xml:space="preserve">{body}</text>"#, text_style(attrs, shared)) }
}

fn dimension(config: &Config, given: Option<f64>, key: &str, fallback: f64) -> f64 {
    let value = given.filter(|given| given.is_finite()).unwrap_or_else(|| setting(config, key, fallback, 1.0, 1e6));
    clamp(value, 200.0, 10000.0) - 2.0 * CANVAS_MARGIN
}

pub fn render_wardley(model: &WardleyModel, config: &Config, options: &RenderOptions) -> Result<Rendered> {
    let natural = dimension(config, model.map.size.map(|(width, _)| width), "width", 900.0);
    fit_width(options, natural, 160.0, |plot_w, tight| Ok(draw(model, config, options, plot_w, natural, tight)))
}

/// The extent of what is drawn.
struct Bounds<'a> {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    icons: Option<&'a IconResolver>,
}

impl Bounds<'_> {
    fn grow(&mut self, x0: f64, y0: f64, x1: f64, y1: f64) {
        if x0 < self.min_x {
            self.min_x = x0;
        }
        if y0 < self.min_y {
            self.min_y = y0;
        }
        if x1 > self.max_x {
            self.max_x = x1;
        }
        if y1 > self.max_y {
            self.max_y = y1;
        }
    }

    fn centered(&mut self, label: &Label, cx: f64, cy: f64, attrs: &str) -> String {
        self.grow(cx - label.width / 2.0, cy - label.height / 2.0, cx + label.width / 2.0, cy + label.height / 2.0);
        label_svg(label, cx, cy, attrs, self.icons)
    }

    fn starting(&mut self, label: &Label, x: f64, y: f64, attrs: &str) -> String {
        self.grow(x, y - label.size, x + label.width, y - label.size + label.height + 4.0);
        start_label(label, x, y, attrs)
    }
}

fn draw(model: &WardleyModel, config: &Config, options: &RenderOptions, plot_w: f64, natural_w: f64, tight: bool) -> Rendered {
    let map = &model.map;
    let size = options.font_size.unwrap_or(16.0);
    let small = js::round(size * 0.8125);
    let tiny = js::round(size * 0.6875);
    let measurer = options.measurer();
    let measurer: &dyn TextMeasurer = &*measurer;
    let pad = options.padding.unwrap_or(8.0);

    // A narrower map is not as much shorter, so that components keep some room between them.
    let plot_h = dimension(config, map.size.map(|(_, height)| height), "height", 600.0) * js::max(0.75, plot_w / natural_w);
    let show_grid = config.object("wardley-beta").and_then(|c| c.bool("showGrid")) == Some(true);

    let mut b = Bounds { min_x: 0.0, min_y: 0.0, max_x: plot_w, max_y: plot_h, icons: options.icons.as_ref() };
    let fitted = if tight { js::max(64.0, js::min(120.0, plot_w / 2.0)) } else { 4000.0 };
    let text = |raw: &str, font_size: f64, max_width: f64, style: u32| layout_label(raw, false, measurer, font_size, max_width, style);
    let project_x = |value: f64| (value / 100.0) * plot_w;
    let project_y = |value: f64| plot_h - (value / 100.0) * plot_h;
    let small_text = js::string(small);
    let tiny_text = js::string(tiny);
    let caption_text = js::string(tiny + 1.0);

    let stages: Vec<&str> = match &map.axes {
        Some(axes) if !axes.stages.is_empty() => axes.stages.iter().map(String::as_str).collect(),
        _ => DEFAULT_STAGES.to_vec(),
    };
    let boundaries = map.axes.as_ref().map(|axes| &axes.stage_boundaries).filter(|boundaries| boundaries.len() == stages.len());
    let mut frame = String::new();
    let mut stage_labels = String::new();
    let mut stage_bottom = plot_h;
    let mut previous = 0.0;
    for (index, stage) in stages.iter().enumerate() {
        let (start, end) = match boundaries {
            Some(boundaries) => (previous, clamp(boundaries[index], 0.0, 1.0)),
            None => (index as f64 / stages.len() as f64, (index + 1) as f64 / stages.len() as f64),
        };
        previous = end;
        if index > 0 {
            put!(
                frame,
                r#"<path class="pele-wardley-stage" d="M{},0V{}" stroke="var(--_b)" stroke-dasharray="4 4"/>"#,
                num(start * plot_w),
                num(plot_h)
            );
        }
        let label = text(stage, small, js::max(48.0, (end - start).abs() * plot_w - 12.0), 0);
        stage_labels += &b.centered(
            &label,
            ((start + end) / 2.0) * plot_w,
            plot_h + 8.0 + label.height / 2.0,
            &text!(r#" class="pele-wardley-stage-label" font-size="{small_text}" fill="var(--_m)""#),
        );
        stage_bottom = js::max(stage_bottom, plot_h + 8.0 + label.height);
    }
    if show_grid {
        for i in 1..4 {
            let i = f64::from(i);
            put!(
                frame,
                r#"<path class="pele-wardley-grid" d="M{},0V{}M0,{}H{}" stroke="var(--_b)" stroke-dasharray="2 6"/>"#,
                num((plot_w * i) / 4.0),
                num(plot_h),
                num((plot_h * i) / 4.0),
                num(plot_w)
            );
        }
    }
    put!(frame, r#"<path class="pele-wardley-axis" d="M0,0V{}H{}" stroke="{LINE}"/>"#, num(plot_h), num(plot_w));
    let x_title = text("Evolution", small, fitted, 0);
    let y_title = text("Visibility", small, fitted, 0);
    let axis_attrs = text!(r#" class="pele-wardley-axis-label" font-size="{small_text}" font-weight="var(--_hw)""#);
    let axis_labels = b.centered(&x_title, plot_w / 2.0, stage_bottom + 6.0 + x_title.height / 2.0, &axis_attrs)
        + &label_svg(&y_title, -16.0, plot_h / 2.0, &text!(r#"{axis_attrs} transform="rotate(-90 -16 {})""#, num(plot_h / 2.0)), None);
    b.grow(-16.0 - y_title.height / 2.0, 0.0, 0.0, 0.0);
    let legend_top = stage_bottom + 6.0 + x_title.height + 10.0;

    let mut positions: Vec<Placed> = map.nodes.iter().map(|node| Placed { x: project_x(node.x), y: project_y(node.y), node }).collect();
    let position = |id: &str| map.nodes.iter().position(|node| node.id == id);

    // Pipelines: a box around the components, with the parent as a square on its top edge.
    let mut pipelines = String::new();
    for pipeline in &map.pipelines {
        let mut parts: Vec<(f64, f64)> = pipeline.component_ids.iter().filter_map(|id| position(id)).map(|i| (positions[i].x, positions[i].y)).collect();
        if parts.is_empty() {
            continue;
        }
        parts.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let left = parts[0].0;
        let right = parts[parts.len() - 1].0;
        let y = parts[0].1;
        let top = y - 2.0 * R;
        if let Some(parent) = position(&pipeline.node_id) {
            positions[parent].x = (left + right) / 2.0;
            positions[parent].y = top - SQUARE / 6.0;
        }
        b.grow(left - PIPELINE_PAD, top, right + PIPELINE_PAD, top + 4.0 * R);
        put!(
            pipelines,
            r#"<g class="pele-wardley-pipeline" data-id="{}"><rect x="{}" y="{}" width="{}" height="{}" fill="var(--_s)" stroke="var(--_b)"{ROUNDED}/>"#,
            esc_text(&pipeline.node_id),
            num(left - PIPELINE_PAD),
            num(top),
            num(right - left + 2.0 * PIPELINE_PAD),
            num(4.0 * R)
        );
        if parts.len() > 1 {
            put!(pipelines, r#"<path d="M{},{}H{}" stroke="{LINE}" stroke-dasharray="4 4"/>"#, num(left), num(y), num(right));
        }
        pipelines += "</g>";
    }

    let anchor_label = |node: &Node| text(&node.label, small, if tight { js::max(64.0, plot_w / 2.0) } else { 4000.0 }, style::BOLD);
    // How far from a node's center a line to it stops.
    let reach = |node: &Node, ux: f64, uy: f64| {
        if node.class == Some(Class::Anchor) {
            let label = anchor_label(node);
            return 1.0 / js::hypot(ux / (label.width / 2.0 + 5.0), uy / (small * 0.8));
        }
        if node.is_pipeline_parent {
            return SQUARE / SQRT_2;
        }
        if node.source_strategy.is_some() { 2.0 * R } else { R }
    };

    // Quadrants around a node that a link runs through: 1 up and right, 2 down and right, 4 up and left, 8 down and left.
    let mut taken = vec![0u8; positions.len()];
    let mut occupy = |at: usize, ux: f64, uy: f64| {
        if ux.abs() < 0.25 || uy.abs() < 0.25 {
            return;
        }
        taken[at] |= if ux > 0.0 {
            if uy < 0.0 { 1 } else { 2 }
        } else if uy < 0.0 {
            4
        } else {
            8
        };
    };

    let trim = marker_trim("arrow_point");
    let mut links = String::new();
    for link in &map.links {
        let (Some(source), Some(target)) = (position(&link.source), position(&link.target)) else { continue };
        if source == target {
            continue;
        }
        // A pipeline component belongs to its parent already.
        if map.pipelines.iter().any(|p| p.node_id == link.target && p.component_ids.contains(&link.source)) {
            continue;
        }
        let (from, to) = (&positions[source], &positions[target]);
        let dx = to.x - from.x;
        let dy = to.y - from.y;
        let distance = js::hypot(dx, dy);
        if distance < 0.01 {
            continue;
        }
        let ux = dx / distance;
        let uy = dy / distance;
        let start = reach(from.node, ux, uy);
        let end = reach(to.node, ux, uy);
        if start + end >= distance {
            continue;
        }
        occupy(source, ux, uy);
        occupy(target, -ux, -uy);
        let mut x1 = from.x + ux * start;
        let mut y1 = from.y + uy * start;
        let mut x2 = to.x - ux * end;
        let mut y2 = to.y - uy * end;
        let mut heads = String::new();
        if matches!(link.flow, Some(Flow::Forward | Flow::Bidirectional)) {
            heads += &marker("arrow_point", (x2, y2), (ux, uy), LINE, "none");
            x2 -= ux * trim;
            y2 -= uy * trim;
        }
        if matches!(link.flow, Some(Flow::Backward | Flow::Bidirectional)) {
            heads += &marker("arrow_point", (x1, y1), (-ux, -uy), LINE, "none");
            x1 += ux * trim;
            y1 += uy * trim;
        }
        let mut caption = String::new();
        if let Some(label) = link.label.as_deref().filter(|label| !label.is_empty()) {
            let label = text(label, tiny + 1.0, 200.0, 0);
            // Beside the middle of the line, on its upper side.
            let side = if ux >= 0.0 { 1.0 } else { -1.0 };
            let px = uy * side;
            let py = -ux * side;
            let away = 5.0 + (px.abs() * label.width) / 2.0 + (py.abs() * label.height) / 2.0;
            caption = b.centered(
                &label,
                (from.x + to.x) / 2.0 + px * away,
                (from.y + to.y) / 2.0 + py * away,
                &text!(r#" class="pele-edge-label" font-size="{caption_text}" fill="var(--_m)""#),
            );
        }
        put!(
            links,
            r#"<g class="pele-edge{}" data-id="{}-{}"><path d="M{},{}L{},{}" stroke="{LINE}"{}/>{heads}{caption}</g>"#,
            if link.dashed { " pele-wardley-dashed" } else { "" },
            esc_text(&link.source),
            esc_text(&link.target),
            num(x1),
            num(y1),
            num(x2),
            num(y2),
            if link.dashed { r#" stroke-dasharray="6 6""# } else { "" }
        );
    }

    // Evolution: a dashed arrow to where the component is heading, drawn as an open circle.
    let mut trends = String::new();
    for trend in &map.trends {
        let Some(origin) = position(&trend.node_id).map(|i| &positions[i]) else { continue };
        let tx = project_x(trend.target_x);
        let ty = project_y(trend.target_y);
        let dx = tx - origin.x;
        let dy = ty - origin.y;
        let distance = js::hypot(dx, dy);
        let mut arrow = String::new();
        let start = if distance > 0.0 { reach(origin.node, dx / distance, dy / distance) } else { 0.0 };
        if distance > start + R + 4.0 {
            let ux = dx / distance;
            let uy = dy / distance;
            let ex = tx - ux * (R + 2.0);
            let ey = ty - uy * (R + 2.0);
            arrow = text!(
                r#"<path d="M{},{}L{},{}" stroke="{ACCENT}" stroke-dasharray="4 4"/>{}"#,
                num(origin.x + ux * start),
                num(origin.y + uy * start),
                num(ex - ux * trim),
                num(ey - uy * trim),
                marker("arrow_point", (ex, ey), (ux, uy), ACCENT, "none")
            );
        }
        b.grow(tx - R, ty - R, tx + R, ty + R);
        put!(
            trends,
            r#"<g class="pele-wardley-trend" data-id="{}">{arrow}<circle cx="{}" cy="{}" r="{R}" fill="var(--_bg)" stroke="{ACCENT}"/></g>"#,
            esc_text(&trend.node_id),
            num(tx),
            num(ty)
        );
    }

    let mut nodes = String::new();
    let tri = 1.2 * R;
    let dot = 0.7 * R;
    for (index, at) in positions.iter().enumerate() {
        let node = at.node;
        let (x, y) = (at.x, at.y);
        let anchor = node.class == Some(Class::Anchor);
        let strategy = node.source_strategy.as_deref();
        let mut shape = String::new();
        if let Some(strategy) = strategy {
            let fill = match strategy {
                "outsource" => "var(--_m)",
                "buy" => "var(--_a)",
                "build" => "var(--_s)",
                _ => "var(--_bg)",
            };
            put!(shape, r#"<circle class="pele-wardley-{strategy}" cx="{}" cy="{}" r="{}" fill="{fill}" stroke="{LINE}"/>"#, num(x), num(y), 2.0 * R);
        }
        if strategy == Some("market") {
            let bx = tri * (PI / 6.0).cos();
            let by = y + tri * (PI / 6.0).sin();
            put!(shape, r#"<path d="M{},{}L{},{}H{}Z" fill="none" stroke="{LINE}"/>"#, num(x), num(y - tri), num(x - bx), num(by), num(x + bx));
            for (cx, cy) in [(x, y - tri), (x - bx, by), (x + bx, by)] {
                put!(shape, r#"<circle cx="{}" cy="{}" r="{}" fill="var(--_bg)" stroke="{LINE}"/>"#, num(cx), num(cy), num(dot));
            }
        } else if node.is_pipeline_parent {
            put!(
                shape,
                r#"<rect x="{}" y="{}" width="{SQUARE}" height="{SQUARE}" fill="var(--_bg)" stroke="{LINE}"/>"#,
                num(x - SQUARE / 2.0),
                num(y - SQUARE / 2.0)
            );
        } else if !anchor {
            put!(shape, r#"<circle cx="{}" cy="{}" r="{R}" fill="var(--_bg)" stroke="{LINE}"/>"#, num(x), num(y));
        }
        if node.inertia {
            let offset = (if node.is_pipeline_parent { SQUARE / 2.0 } else { R }) + 10.0 + if strategy.is_some() { R + 4.0 } else { 0.0 };
            put!(
                shape,
                r#"<rect class="pele-wardley-inertia" x="{}" y="{}" width="4" height="{}" fill="{LINE}"/>"#,
                num(x + offset),
                num(y - R),
                2.0 * R
            );
        }
        let ox = node.label_offset_x.map(|offset| clamp(offset, -5000.0, 5000.0));
        let oy = node.label_offset_y.map(|offset| clamp(offset, -5000.0, 5000.0));
        let caption = if anchor {
            let label = anchor_label(node);
            b.centered(
                &label,
                x + ox.unwrap_or(0.0),
                y + oy.unwrap_or(-3.0),
                &text!(r#" class="pele-label" font-size="{small_text}" font-weight="var(--_hw)""#),
            )
        } else {
            let label = text(&node.label, small, fitted, 0);
            let attrs = text!(r#" class="pele-label" font-size="{small_text}""#);
            let lift = LABEL_OFFSET + if strategy.is_some() { 10.0 } else { 0.0 };
            if ox.is_some() || oy.is_some() {
                b.starting(&label, x + ox.unwrap_or(lift), y + oy.unwrap_or(-lift), &attrs)
            } else if node.in_pipeline {
                b.centered(&label, x, y + 2.0 * R + 4.0 + label.height / 2.0, &attrs)
            } else {
                // The label goes up and to the right unless a link leaves that way; then the next free corner.
                let busy = taken[index];
                let corner = [1, 2, 4, 8].into_iter().find(|&corner| busy & corner == 0).unwrap_or(1);
                let right = corner == 1 || corner == 2;
                let up = corner == 1 || corner == 4;
                let lx = if right { x + lift } else { x - lift - label.width };
                let ly = if up { y - lift } else { y + lift + small * 0.75 };
                b.starting(&label, lx, ly, &attrs)
            }
        };
        b.grow(x - 2.0 * R, y - 2.0 * R, x + 2.0 * R + 20.0, y + 2.0 * R);
        let class = if anchor {
            "anchor"
        } else if node.is_pipeline_parent {
            "pipeline-parent"
        } else if node.in_pipeline {
            "pipeline-component"
        } else {
            "component"
        };
        put!(nodes, r#"<g class="pele-node pele-wardley-{class}" data-id="{}">{shape}{caption}</g>"#, esc_text(&node.id));
    }

    let mut annotations = String::new();
    for annotation in &map.annotations {
        let number = js::string(annotation.number);
        let label = text(&number, tiny, 4000.0, style::BOLD);
        let x = project_x(annotation.x);
        let y = project_y(annotation.y);
        let r = js::max(10.0, label.width / 2.0 + 4.0);
        b.grow(x - r, y - r, x + r, y + r);
        put!(
            annotations,
            r#"<g class="pele-wardley-annotation" data-id="{}"><circle cx="{}" cy="{}" r="{}" fill="var(--_bg)" stroke="{LINE}"/>{}</g>"#,
            esc_text(&number),
            num(x),
            num(y),
            num(r),
            label_svg(&label, x, y, &text!(r#" font-size="{tiny_text}" font-weight="var(--_hw)""#), None)
        );
    }
    let mut listed: Vec<_> = map.annotations.iter().filter(|a| !a.text.is_empty()).collect();
    listed.sort_by(|a, b| a.number.partial_cmp(&b.number).unwrap_or(std::cmp::Ordering::Equal));
    if !listed.is_empty() {
        let room = if tight { js::max(80.0, plot_w - 20.0) } else { 320.0 };
        let lines: Vec<Label> = listed.iter().map(|a| text(&text!("{}. {}", js::string(a.number), a.text), small, room, 0)).collect();
        let mut width: f64 = 0.0;
        let mut height = 0.0;
        for line in &lines {
            width = js::max(width, line.width);
            height += line.height;
        }
        width += 20.0;
        height += 14.0;
        // Without a position the list goes under the map, where it covers nothing.
        let (bx, by) = match map.annotations_box {
            Some((x, y)) => (clamp(project_x(x), 0.0, js::max(0.0, plot_w - width)), clamp(project_y(y), 0.0, js::max(0.0, plot_h - height))),
            None => (0.0, legend_top),
        };
        b.grow(bx, by, bx + width, by + height);
        let mut rows = String::new();
        let mut y = by + 7.0;
        for line in &lines {
            rows += &start_label(line, bx + 10.0, y + line.line_height / 2.0 + small * 0.35, &text!(r#" font-size="{small_text}""#));
            y += line.height;
        }
        put!(
            annotations,
            r#"<g class="pele-wardley-annotations"><rect x="{}" y="{}" width="{}" height="{}" fill="var(--_bg)" stroke="var(--_b)"{ROUNDED}/>{rows}</g>"#,
            num(bx),
            num(by),
            num(width),
            num(height)
        );
    }

    let mut notes = String::new();
    for note in &map.notes {
        notes += &b.starting(
            &text(&note.text, small, js::min(360.0, plot_w * 0.6), style::BOLD),
            project_x(note.x),
            project_y(note.y),
            &text!(r#" class="pele-wardley-note" font-size="{small_text}" font-weight="var(--_hw)""#),
        );
    }

    // Accelerators point right, deaccelerators left.
    let mut forces = String::new();
    let all = map.accelerators.iter().map(|force| (force, true)).chain(map.deaccelerators.iter().map(|force| (force, false)));
    for (force, forward) in all {
        let x = project_x(force.x);
        let y = project_y(force.y);
        let half = FORCE_HEIGHT / 2.0;
        let tip = if forward { x + FORCE_WIDTH } else { x };
        let tail = if forward { x } else { x + FORCE_WIDTH };
        let neck = if forward { x + FORCE_WIDTH - FORCE_HEAD } else { x + FORCE_HEAD };
        let d = text!(
            "M{},{}H{}V{}L{},{}L{},{}V{}H{}Z",
            num(tail),
            num(y - half),
            num(neck),
            num(y - half - 8.0),
            num(tip),
            num(y),
            num(neck),
            num(y + half + 8.0),
            num(y + half),
            num(tail)
        );
        b.grow(x, y - half - 8.0, x + FORCE_WIDTH, y + half + 8.0);
        let label = b.centered(
            &text(&force.name, tiny + 1.0, 160.0, style::BOLD),
            x + FORCE_WIDTH / 2.0,
            y + half + 8.0 + 12.0,
            &text!(r#" font-size="{caption_text}" font-weight="var(--_hw)""#),
        );
        put!(
            forces,
            r#"<g class="pele-wardley-{}" data-id="{}"><path d="{d}" fill="var(--_s)" stroke="{LINE}"/>{label}</g>"#,
            if forward { "accelerator" } else { "deaccelerator" },
            esc_text(&force.name)
        );
    }

    let title = layout_label(model.title.as_deref().unwrap_or_default(), false, measurer, size, if tight { js::max(80.0, plot_w) } else { 4000.0 }, style::BOLD);
    let title_height = if title.height > 0.0 { title.height + 12.0 } else { 0.0 };
    let left = js::min(b.min_x, plot_w / 2.0 - title.width / 2.0);
    let right = js::max(b.max_x, plot_w / 2.0 + title.width / 2.0);
    let tx = pad - left;
    let ty = pad + title_height - b.min_y;
    let total_width = (right - left + 2.0 * pad).ceil();
    let total_height = (b.max_y - b.min_y + title_height + 2.0 * pad).ceil();
    let mut content = label_svg(&title, tx + plot_w / 2.0, pad + title.height / 2.0, TITLE_ATTRS, None);
    put!(
        content,
        r#"<g transform="translate({},{})"><g class="pele-wardley-frame" fill="none">{frame}</g>{stage_labels}{axis_labels}{pipelines}"#,
        num(tx),
        num(ty)
    );
    if !links.is_empty() {
        put!(content, r#"<g class="pele-edges" fill="none">{links}</g>"#);
    }
    if !trends.is_empty() {
        put!(content, r#"<g class="pele-wardley-trends" fill="none">{trends}</g>"#);
    }
    put!(content, "{nodes}{annotations}{notes}{forces}</g>");
    let svg = svg_document("wardley", total_width, total_height, size, options, &model.acc, &content);
    Rendered { svg, width: total_width, height: total_height, links: Vec::new() }
}
