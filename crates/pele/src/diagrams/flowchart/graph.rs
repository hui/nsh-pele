use super::Dialect;
use super::db::{FlowDb, FlowNode, FlowSubgraph, FlowText, Stroke};
use super::shapes::shape_named;
use crate::layout::compound::Dir;
use crate::util::hash::HashMap;

/// A node or group to draw.
#[derive(Debug, Clone, Default)]
pub struct GraphNode {
    pub id: String,
    pub label: FlowText,
    pub is_group: bool,
    pub parent: Option<String>,
    pub shape: &'static str,
    pub styles: Vec<String>,
    pub classes: String,
    pub dir: Option<Dir>,
    pub link: Option<String>,
    pub link_target: Option<String>,
    pub tooltip: Option<String>,
    pub picture: Option<Picture>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame {
    None,
    Circle,
    Square,
    Rounded,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PictureKind {
    /// The URL as it was written.
    Image { url: String, keep_ratio: bool },
    Icon { name: String, frame: Frame },
}

/// An image or icon that a node shows in place of a shape.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub kind: PictureKind,
    pub width: f64,
    pub height: f64,
    /// Whether the label goes above it.
    pub label_first: bool,
}

#[derive(Debug, Clone)]
pub struct GraphEdge {
    pub id: String,
    pub start: String,
    pub end: String,
    pub label: FlowText,
    pub stroke: Stroke,
    pub arrows: (&'static str, &'static str),
    pub length: i32,
    pub styles: Vec<String>,
    pub curve: Option<String>,
}

fn picture_of(node: &FlowNode) -> Option<(Picture, &'static str)> {
    let size = |value: Option<f64>, fallback: f64| value.filter(|&size| size > 0.0 && size <= 4000.0).unwrap_or(fallback);
    let (kind, fallback, shape) = if let Some(url) = node.img.clone() {
        (PictureKind::Image { url, keep_ratio: node.constraint.as_deref() == Some("on") }, 80.0, "imageSquare")
    } else {
        let (frame, shape) = match node.form.as_deref() {
            Some("circle") => (Frame::Circle, "iconCircle"),
            Some("square") => (Frame::Square, "iconSquare"),
            Some("rounded") => (Frame::Rounded, "iconRounded"),
            _ => (Frame::None, "icon"),
        };
        (PictureKind::Icon { name: node.icon.clone()?, frame }, 48.0, shape)
    };
    let (width, height) = (size(node.asset_width, fallback), size(node.asset_height, fallback));
    Some((Picture { kind, width, height, label_first: node.pos.as_deref() == Some("t") }, shape))
}

// The outermost collapsed subgraph around each subgraph, or the subgraph itself.
fn outermost_collapsed(subgraphs: &[FlowSubgraph], parents: &[Option<usize>]) -> Vec<Option<usize>> {
    // Resolved once per chain of parents.
    let mut found: Vec<Option<Option<usize>>> = vec![None; subgraphs.len()];
    for i in 0..subgraphs.len() {
        let mut chain = Vec::new();
        let mut current = Some(i);
        while let Some(at) = current.filter(|at| found[*at].is_none() && !chain.contains(at)) {
            chain.push(at);
            current = parents[at];
        }
        let mut result = current.and_then(|at| found[at]).flatten();
        for at in chain.into_iter().rev() {
            result = result.or(Some(at).filter(|&at| subgraphs[at].collapsed));
            found[at] = Some(result);
        }
    }
    found.into_iter().map(Option::flatten).collect()
}

/// Resolves a parsed flowchart into the nodes and edges that are actually drawn:
/// group membership, collapsed subgraphs, class styles and edge defaults.
pub fn build_flow_graph(db: &FlowDb, default_curve: Option<&str>) -> (Vec<GraphNode>, Vec<GraphEdge>) {
    let subgraphs = &db.subgraphs;
    // What a collapsed subgraph hides, and the subgraph.
    let mut hidden: HashMap<&str, &str> = HashMap::default();
    if subgraphs.iter().any(|sg| sg.collapsed) {
        let mut parents = vec![None; subgraphs.len()];
        for (i, sg) in subgraphs.iter().enumerate() {
            for child in sg.nodes.iter().filter_map(|id| db.subgraph(id)) {
                parents[child] = Some(i);
            }
        }
        for (sg, ancestor) in subgraphs.iter().zip(outermost_collapsed(subgraphs, &parents)) {
            let Some(ancestor) = ancestor.map(|at| subgraphs[at].id.as_str()) else { continue };
            for id in std::iter::once(&sg.id).chain(&sg.nodes).filter(|id| *id != ancestor) {
                hidden.insert(id, ancestor);
            }
        }
    }

    let mut parent_of: HashMap<&str, &str> = HashMap::default();
    for sg in subgraphs.iter().rev().filter(|sg| !hidden.contains_key(sg.id.as_str())) {
        parent_of.extend(sg.nodes.iter().map(|id| (id.as_str(), sg.id.as_str())));
    }
    resolve_graph(db, &hidden, &parent_of, default_curve)
}

/// The nodes and edges to draw. `hidden` maps what a collapsed subgraph hides to that subgraph.
pub fn resolve_graph(
    db: &FlowDb, hidden: &HashMap<&str, &str>, parent_of: &HashMap<&str, &str>, default_curve: Option<&str>,
) -> (Vec<GraphNode>, Vec<GraphEdge>) {
    let shown = || db.subgraphs.iter().rev().filter(|sg| !hidden.contains_key(sg.id.as_str()));
    let parent = |id: &str| parent_of.get(id).map(|parent| parent.to_string());

    let mut nodes: Vec<GraphNode> = shown()
        .map(|sg| GraphNode {
            id: sg.id.clone(),
            label: sg.title.clone(),
            is_group: !sg.collapsed,
            parent: parent(&sg.id),
            shape: if sg.collapsed { "collapsedGroup" } else { "rect" },
            styles: db.class_styles(sg.classes.iter().map(String::as_str)),
            classes: sg.classes.join(" "),
            dir: sg.dir.as_deref().map(Dir::named),
            ..GraphNode::default()
        })
        .collect();
    let groups: HashMap<&str, usize> = shown().enumerate().map(|(i, sg)| (sg.id.as_str(), i)).collect();
    for node in db.nodes.iter().filter(|node| !hidden.contains_key(node.id.as_str())) {
        let classes = node.classes.iter().map(String::as_str);
        // A node with the id of a subgraph only styles it.
        if let Some(&at) = groups.get(node.id.as_str()) {
            nodes[at].styles = db.class_styles(classes);
            nodes[at].styles.extend(node.styles.iter().cloned());
            nodes[at].classes = node.classes.join(" ");
            continue;
        }
        let mut styles = db.class_styles(["default", "node"].into_iter().chain(classes));
        styles.extend(node.styles.iter().cloned());
        let (picture, shape) = picture_of(node).unzip();
        nodes.push(GraphNode {
            id: node.id.clone(),
            label: node.label.clone(),
            is_group: false,
            parent: parent(&node.id),
            shape: shape.unwrap_or_else(|| node.shape.as_deref().map_or("rect", shape_named)),
            styles,
            classes: text!("default {}", node.classes.join(" ")),
            dir: None,
            link: node.link.clone(),
            link_target: node.link_target.clone(),
            tooltip: db.tooltips.get(&node.id).cloned(),
            picture,
        });
    }

    let mut edges = Vec::with_capacity(db.edges.len());
    for edge in &db.edges {
        let into = |id| hidden.get(id).copied();
        let (start, end) = (into(edge.start.as_str()), into(edge.end.as_str()));
        let inside = start.is_some() || end.is_some();
        let (start, end) = (start.unwrap_or(&edge.start), end.unwrap_or(&edge.end));
        // An agentflow keeps the loop of a hidden node, on what hides it.
        if inside && start == end && !(db.dialect == Dialect::Agentflow && edge.start == edge.end) {
            continue;
        }
        let mut styles = db.class_styles(edge.classes.iter().map(String::as_str));
        styles.extend(db.default_edge_styles.iter().chain(&edge.styles).cloned());
        let curve = [edge.curve.as_str(), &db.default_curve].into_iter().find(|curve| !curve.is_empty()).or(default_curve);
        edges.push(GraphEdge {
            id: edge.id.clone(),
            start: start.into(),
            end: end.into(),
            label: edge.label.clone(),
            stroke: edge.stroke,
            arrows: edge.arrows,
            length: edge.length,
            styles,
            curve: curve.map(String::from),
        });
    }
    (nodes, edges)
}
