use super::Sankey;
use crate::error::{PeleError, Result};
use crate::js;
use std::cmp::Ordering;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Alignment {
    Justify,
    Left,
    Right,
    Center,
}

pub struct LayoutOptions {
    pub width: f64,
    pub height: f64,
    pub node_width: f64,
    pub node_padding: f64,
    // Height of a label line; thin nodes are kept at least this far apart where there is room.
    pub label_height: f64,
    pub alignment: Alignment,
}

#[derive(Clone, Copy)]
pub struct PlacedNode {
    pub layer: usize,
    // Total flow through the node, in the diagram's units.
    pub value: f64,
    pub x: f64,
    pub y: f64,
    pub height: f64,
}

pub struct PlacedLink {
    pub source: usize,
    pub target: usize,
    pub value: f64,
    pub thickness: f64,
    // Vertical centers of the band where it leaves its source and where it enters its target.
    pub source_y: f64,
    pub target_y: f64,
}

pub struct SankeyLayout {
    pub nodes: Vec<PlacedNode>,
    pub links: Vec<PlacedLink>,
}

const PASSES: i32 = 6;

// Most nodes have a handful of bands, and the built-in sort is slow to start on short lists.
fn sort(list: &mut [usize], compare: impl Fn(usize, usize) -> f64) {
    if list.len() > 8 {
        list.sort_by(|&a, &b| compare(a, b).partial_cmp(&0.0).unwrap_or(Ordering::Equal));
        return;
    }
    for i in 1..list.len() {
        let item = list[i];
        let mut j = i;
        while j > 0 && compare(list[j - 1], item) > 0.0 {
            list[j] = list[j - 1];
            j -= 1;
        }
        list[j] = item;
    }
}

// `a - b || c`: a difference of NaN or zero falls through to the tie-break.
fn or(difference: f64, tie: f64) -> f64 {
    if difference == 0.0 || difference.is_nan() { tie } else { difference }
}

fn tie(a: usize, b: usize) -> f64 {
    a as f64 - b as f64
}

fn center(nodes: &[PlacedNode], i: usize) -> f64 {
    nodes[i].y + nodes[i].height / 2.0
}

struct Bands<'a> {
    nodes: &'a mut [PlacedNode],
    links: &'a [PlacedLink],
    outgoing: &'a mut [Vec<usize>],
    incoming: &'a mut [Vec<usize>],
    // The offsets of each band's middle from the top of the node at either end.
    source_offset: Vec<f64>,
    target_offset: Vec<f64>,
    margin: &'a [f64],
    gap: f64,
    height: f64,
}

impl Bands<'_> {
    fn stack_out(&mut self, i: usize) {
        let (nodes, links) = (&*self.nodes, self.links);
        sort(&mut self.outgoing[i], |a, b| or(center(nodes, links[a].target) - center(nodes, links[b].target), tie(a, b)));
        let mut y = 0.0;
        for &k in &self.outgoing[i] {
            self.source_offset[k] = y + links[k].thickness / 2.0;
            y += links[k].thickness;
        }
    }

    fn stack_in(&mut self, i: usize) {
        let (nodes, links) = (&*self.nodes, self.links);
        sort(&mut self.incoming[i], |a, b| or(center(nodes, links[a].source) - center(nodes, links[b].source), tie(a, b)));
        let mut y = 0.0;
        for &k in &self.incoming[i] {
            self.target_offset[k] = y + links[k].thickness / 2.0;
            y += links[k].thickness;
        }
    }

    fn stack_all(&mut self) {
        for i in 0..self.nodes.len() {
            self.stack_out(i);
            self.stack_in(i);
        }
    }

    // Moves each node of a column towards where its bands would run level, then restores the
    // order and the gaps. `forward` looks at the bands coming in, otherwise at those going out.
    fn settle(&mut self, column: &mut [usize], pull: f64, forward: bool) {
        let links = self.links;
        for &i in column.iter() {
            let list = if forward { &self.incoming[i] } else { &self.outgoing[i] };
            if list.is_empty() {
                continue;
            }
            if forward {
                self.stack_in(i);
            } else {
                self.stack_out(i);
            }
            let list = if forward { &self.incoming[i] } else { &self.outgoing[i] };
            let nodes = &*self.nodes;
            let mut weighted = 0.0;
            let mut weight = 0.0;
            let mut plain = 0.0;
            for &k in list {
                let link = &links[k];
                let level = if forward {
                    nodes[link.source].y + self.source_offset[k] - self.target_offset[k]
                } else {
                    nodes[link.target].y + self.target_offset[k] - self.source_offset[k]
                };
                weighted += level * link.thickness;
                weight += link.thickness;
                plain += center(nodes, if forward { link.source } else { link.target }) - nodes[i].height / 2.0;
            }
            let wanted = if weight > 0.0 { weighted / weight } else { plain / list.len() as f64 };
            let node = &mut self.nodes[i];
            node.y += (wanted - node.y) * pull;
        }
        let nodes = &*self.nodes;
        sort(column, |a, b| or(center(nodes, a) - center(nodes, b), tie(a, b)));
        let (nodes, margin, gap) = (&mut *self.nodes, self.margin, self.gap);
        let mut y = 0.0;
        for &i in column.iter() {
            if nodes[i].y - margin[i] < y {
                nodes[i].y = y + margin[i];
            }
            y = nodes[i].y + nodes[i].height + margin[i] + gap;
        }
        y = self.height;
        for &i in column.iter().rev() {
            if nodes[i].y + nodes[i].height + margin[i] > y {
                nodes[i].y = y - nodes[i].height - margin[i];
            }
            y = nodes[i].y - margin[i] - gap;
        }
    }
}

// Places nodes in columns by their distance from a source, sizes them by their flow, and
// then lets each column settle next to its neighbours so that the bands cross less.
pub fn layout_sankey(model: &Sankey, options: &LayoutOptions) -> Result<SankeyLayout> {
    let n = model.nodes.len();
    let mut links: Vec<PlacedLink> = model
        .links
        .iter()
        .map(|link| PlacedLink {
            source: link.source,
            target: link.target,
            value: if link.value.is_finite() && link.value > 0.0 { link.value } else { 0.0 },
            thickness: 0.0,
            source_y: 0.0,
            target_y: 0.0,
        })
        .collect();
    let mut outgoing: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut incoming: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (k, link) in links.iter().enumerate() {
        outgoing[link.source].push(k);
        incoming[link.target].push(k);
    }

    // Longest distance from a source, in topological order; what is left over lies on a cycle.
    let mut depth = vec![0usize; n];
    let mut pending: Vec<usize> = incoming.iter().map(Vec::len).collect();
    let mut order: Vec<usize> = (0..n).filter(|&i| pending[i] == 0).collect();
    let mut q = 0;
    while q < order.len() {
        let i = order[q];
        for &k in &outgoing[i] {
            let t = links[k].target;
            if depth[t] < depth[i] + 1 {
                depth[t] = depth[i] + 1;
            }
            pending[t] -= 1;
            if pending[t] == 0 {
                order.push(t);
            }
        }
        q += 1;
    }
    if order.len() < n {
        // Every node left over has a predecessor that is left over too; walking back finds the loop.
        let mut stuck = pending.iter().position(|&p| p > 0).unwrap_or(0);
        let mut seen = vec![false; n];
        while !seen[stuck] {
            seen[stuck] = true;
            if let Some(&k) = incoming[stuck].iter().find(|&&k| pending[links[k].source] > 0) {
                stuck = links[k].source;
            }
        }
        return Err(PeleError::semantic(text!(
            "Sankey diagrams cannot have circular links, and \"{}\" is part of one.",
            model.nodes[stuck]
        )));
    }
    let layers = depth.iter().fold(1, |layers, &d| layers.max(d + 1));
    let mut reach = vec![0usize; n];
    for &i in order.iter().rev() {
        for &k in &outgoing[i] {
            if reach[i] < reach[links[k].target] + 1 {
                reach[i] = reach[links[k].target] + 1;
            }
        }
    }

    // Flows are scaled to the largest one, so that sums of huge values stay finite.
    let largest = links.iter().fold(0.0, |largest, link| if link.value > largest { link.value } else { largest });
    let unit = if largest > 0.0 { 1.0 / largest } else { 0.0 };

    let mut nodes = Vec::with_capacity(n);
    let mut flow = vec![0.0; n];
    let mut columns: Vec<Vec<usize>> = vec![Vec::new(); layers];
    let step = if layers > 1 { (options.width - options.node_width) / (layers - 1) as f64 } else { 0.0 };
    for i in 0..n {
        let layer = match options.alignment {
            Alignment::Left => depth[i],
            Alignment::Right => layers - 1 - reach[i],
            Alignment::Center if incoming[i].is_empty() && !outgoing[i].is_empty() => {
                outgoing[i].iter().fold(layers, |layer, &k| layer.min(depth[links[k].target] - 1))
            }
            Alignment::Center => depth[i],
            Alignment::Justify => {
                if outgoing[i].is_empty() {
                    layers - 1
                } else {
                    depth[i]
                }
            }
        };
        let mut into = 0.0;
        let mut out = 0.0;
        let mut value = 0.0;
        let mut value_out = 0.0;
        for &k in &incoming[i] {
            into += links[k].value * unit;
            value += links[k].value;
        }
        for &k in &outgoing[i] {
            out += links[k].value * unit;
            value_out += links[k].value;
        }
        flow[i] = js::max(into, out);
        nodes.push(PlacedNode { layer, value: js::max(value, value_out), x: layer as f64 * step, y: 0.0, height: 0.0 });
        columns[layer].push(i);
    }

    let tallest = columns.iter().fold(1, |tallest, column| tallest.max(column.len()));
    let gap = if tallest > 1 { js::min(options.node_padding, options.height / (tallest - 1) as f64) } else { options.node_padding };
    let mut scale = f64::INFINITY;
    for column in &columns {
        let sum = column.iter().fold(0.0, |sum, &i| sum + flow[i]);
        if sum > 0.0 {
            scale = js::min(scale, (options.height - (column.len() as f64 - 1.0) * gap) / sum);
        }
    }
    if !scale.is_finite() || scale < 0.0 {
        scale = 0.0;
    }

    // A thin node still needs room for its label. Where every column can afford it, each node
    // claims at least a label's height, and the flows are scaled down to make that fit.
    let mut claim = js::max(0.0, options.label_height - gap);
    let fits = |s: f64, claim: f64| {
        columns.iter().all(|column| {
            let mut extent = (column.len() as f64 - 1.0) * gap;
            for &i in column {
                extent += js::max(flow[i] * s, claim);
            }
            extent <= options.height + 1e-6
        })
    };
    if claim > 0.0 && !fits(scale, claim) {
        if fits(0.0, claim) {
            let mut low = 0.0;
            for _ in 0..40 {
                let mid = (low + scale) / 2.0;
                if fits(mid, claim) {
                    low = mid;
                } else {
                    scale = mid;
                }
            }
            scale = low;
        } else {
            claim = 0.0;
        }
    }

    // The room a node keeps clear above and below itself.
    let mut margin = vec![0.0; n];
    for link in &mut links {
        link.thickness = link.value * unit * scale;
    }
    for column in &columns {
        let mut y = 0.0;
        for &i in column {
            let node = &mut nodes[i];
            node.height = flow[i] * scale;
            margin[i] = js::max(0.0, claim - node.height) / 2.0;
            node.y = y + margin[i];
            y += node.height + 2.0 * margin[i] + gap;
        }
        // Spare room is shared out between the nodes of a column.
        let spare = (options.height - y + gap) / (column.len() + 1) as f64;
        for (k, &i) in column.iter().enumerate() {
            nodes[i].y += spare * (k + 1) as f64;
        }
    }

    let mut bands = Bands {
        nodes: &mut nodes,
        links: &links,
        outgoing: &mut outgoing,
        incoming: &mut incoming,
        source_offset: vec![0.0; links.len()],
        target_offset: vec![0.0; links.len()],
        margin: &margin,
        gap,
        height: options.height,
    };
    bands.stack_all();
    for pass in 0..PASSES {
        let pull = 0.99f64.powf(f64::from(pass));
        for l in (0..layers.saturating_sub(1)).rev() {
            bands.settle(&mut columns[l], pull, false);
        }
        bands.stack_all();
        for column in columns.iter_mut().skip(1) {
            bands.settle(column, pull, true);
        }
        bands.stack_all();
    }
    let (source_offset, target_offset) = (bands.source_offset, bands.target_offset);
    for (k, link) in links.iter_mut().enumerate() {
        link.source_y = nodes[link.source].y + source_offset[k];
        link.target_y = nodes[link.target].y + target_offset[k];
    }

    Ok(SankeyLayout { nodes, links })
}
