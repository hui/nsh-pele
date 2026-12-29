use super::flowchart::render::{FlowVariant, Group, render_flowchart};
use super::flowchart::graph::GraphNode;
use super::flowchart::{self, Dialect, FlowDb};
use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::layout::compound::{CNode, Dir};
use crate::layout::lanes::{LANE_PAD, lane_layout};
use crate::svg::builder::{label_svg, num};
use crate::svg::ink::ink_fill;
use crate::types::{IconResolver, RenderOptions, Rendered};
use crate::value::Config;

/// A swimlane diagram is a flowchart whose top-level subgraphs are lanes: same syntax, same model.
pub static DIAGRAM: Diagram = Diagram { section: "swimlane", keep_comments: false, math: true, parse };

const DEFAULT_LANE: &str = "__swimlane_default__";

const VARIANT: FlowVariant = FlowVariant {
    kind: "swimlane",
    prepare,
    layout: |nodes, edges, dir, options, tight| lane_layout(nodes, edges, dir, options, if tight { 12.0 } else { LANE_PAD }),
    draw_group: draw_lane,
    filled_area: lane_band,
};

struct Swimlane(FlowDb);

fn parse(source: Source) -> Result<Box<dyn Model>> {
    Ok(Box::new(Swimlane(flowchart::read(source, Dialect::Flowchart)?)))
}

impl Model for Swimlane {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        render_flowchart(&self.0, config, options, Some(&VARIANT))
    }
}

// Nodes outside every lane share one unnamed lane, as in Mermaid. Lanes all run the same way,
// so a `direction` inside a subgraph has no effect.
fn prepare(nodes: &mut Vec<GraphNode>) {
    let mut loose = false;
    for node in nodes.iter_mut() {
        if node.is_group {
            node.dir = None;
        } else if node.parent.is_none() {
            node.parent = Some(DEFAULT_LANE.into());
            loose = true;
        }
    }
    if loose {
        nodes.push(GraphNode { id: DEFAULT_LANE.into(), is_group: true, shape: "rect", ..GraphNode::default() });
    }
}

// A lane: an outline the length of the diagram, with its title in a band at the start.
fn draw_lane(group: &Group, dir: Dir, icons: Option<&IconResolver>) -> String {
    let Group { node: c, label, style, classes, id } = group;
    let sideways = !dir.is_vertical();
    let [left, top, right, bottom] = lane_band(c, dir);
    let (cx, cy) = if sideways { (left + c.pad_top / 2.0, c.y) } else { (c.x, top + c.pad_top / 2.0) };
    let attrs = text!(r#" class="pele-cluster-label"{}{}"#, ink_fill(&style.shape, &style.text, Some("var(--_m)")), style.text);
    let mut text = label_svg(label, cx, cy, &attrs, icons);
    if sideways && !text.is_empty() {
        text = text!(r#"<g transform="rotate(-90 {} {})">{text}</g>"#, num(cx), num(cy));
    }
    let rect = |w: f64, h: f64| text!(r#"<rect x="{}" y="{}" width="{}" height="{}""#, num(left), num(top), num(w), num(h));
    text!(
        r#"<g class="pele-cluster pele-lane{classes}" data-id="{id}">{} fill="none" stroke="var(--_b)"/>{} fill="var(--_a)" stroke="var(--_b)"{}/>{text}</g>"#,
        rect(c.w, c.h),
        if sideways { rect(c.pad_top, bottom - top) } else { rect(right - left, c.pad_top) },
        style.shape
    )
}

fn lane_band(c: &CNode, dir: Dir) -> [f64; 4] {
    let (left, top) = (c.x - c.w / 2.0, c.y - c.h / 2.0);
    if dir.is_vertical() { [left, top, left + c.w, top + c.pad_top] } else { [left, top, left + c.pad_top, top + c.h] }
}
