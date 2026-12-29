use crate::diagrams::flowchart::FlowDb;
use crate::diagrams::flowchart::graph::{GraphEdge, GraphNode, resolve_graph};
use crate::util::hash::{HashMap, HashSet};

/// What a node is, which picks its shape and, by its place here, its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tool,
    Task,
    Decision,
    Input,
    RefDoc,
    Connector,
    Action,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Tool => "tool",
            Kind::Task => "task",
            Kind::Decision => "decision",
            Kind::Input => "input",
            Kind::RefDoc => "refdoc",
            Kind::Connector => "connector",
            Kind::Action => "action",
        }
    }
}

/// The color of flows: the one that no kind has, so that a frame does not take the color of a node inside it.
pub const FLOW_SLOT: usize = Kind::Action as usize + 1;

// The shapes that an agentflow draws, and what they say a node is. Any other is drawn as a task.
fn shape_of(name: Option<&str>) -> (&'static str, Kind) {
    match name {
        Some("subroutine" | "subprocess" | "subproc" | "framed-rectangle") => ("fr-rect", Kind::Tool),
        Some("hexagon" | "hex") => ("hex", Kind::Action),
        Some("lean-right") => ("lean-r", Kind::Input),
        // Brackets that lean right say what a node is, but do not draw it.
        Some("lean_right") => ("rounded", Kind::Input),
        Some("lin-doc" | "lined-document") => ("lin-doc", Kind::RefDoc),
        Some("diamond") => ("diam", Kind::Decision),
        _ => ("rounded", Kind::Task),
    }
}

// What each hidden thing stands for: its outermost collapsed flow. Mermaid walks the whole inside
// of each collapsed flow, in the order the flows closed, and the last walk to reach a thing wins.
// A thing has one container, so a later walk can only enter an earlier one through its root: it
// stops there, and the root's owner is followed afterwards.
fn hidden_in(db: &FlowDb) -> HashMap<&str, &str> {
    let mut hidden: Vec<&str> = Vec::new();
    let mut owner: HashMap<&str, &str> = HashMap::default();
    let mut walked: HashSet<&str> = HashSet::default();
    for flow in db.subgraphs.iter().filter(|flow| flow.collapsed) {
        if owner.contains_key(flow.id.as_str()) {
            continue;
        }
        let mut pending = vec![flow.id.as_str()];
        while let Some(id) = pending.pop() {
            let Some(at) = db.subgraph(id) else { continue };
            for child in &db.subgraphs[at].nodes {
                if *child == flow.id || owner.contains_key(child.as_str()) {
                    continue;
                }
                hidden.push(child);
                owner.insert(child, &flow.id);
                if !walked.contains(child.as_str()) {
                    pending.push(child);
                }
            }
        }
        walked.insert(&flow.id);
    }
    let mut into: HashMap<&str, &str> = HashMap::default();
    for id in hidden {
        let mut path = vec![id];
        let mut top = owner[id];
        loop {
            if let Some(known) = into.get(top) {
                top = known;
                break;
            }
            let Some(up) = owner.get(top) else { break };
            path.push(top);
            top = up;
        }
        into.extend(path.into_iter().map(|id| (id, top)));
    }
    into
}

// Two flows can each name the other. The nesting that would close the loop is dropped.
fn parents<'a>(db: &'a FlowDb, hidden: &HashMap<&str, &str>) -> HashMap<&'a str, &'a str> {
    let mut parent_of: HashMap<&str, &str> = HashMap::default();
    for (i, flow) in db.subgraphs.iter().enumerate().rev().filter(|(_, flow)| !hidden.contains_key(flow.id.as_str())) {
        for id in &flow.nodes {
            // Only a flow handled earlier in this pass can already be above the parent.
            let mut above = std::iter::successors(Some(flow.id.as_str()), |id| parent_of.get(id).copied()).take(db.subgraphs.len() + 1);
            if db.subgraph(id).is_some_and(|at| at >= i) && above.any(|above| above == id) {
                continue;
            }
            parent_of.insert(id, &flow.id);
        }
    }
    parent_of
}

/// Resolves a parsed agentflow into the nodes and edges that are drawn, and what each node is:
/// flow membership, collapsed flows, shapes reduced to the ones agentflow has, and class styles.
/// A flow has no kind.
pub fn build_agent_graph(db: &FlowDb, default_curve: Option<&str>) -> (Vec<(GraphNode, Option<Kind>)>, Vec<GraphEdge>) {
    let hidden = hidden_in(db);
    let (nodes, edges) = resolve_graph(db, &hidden, &parents(db, &hidden), default_curve);
    let names: HashMap<&str, Option<&str>> = db.nodes.iter().map(|node| (node.id.as_str(), node.shape.as_deref())).collect();
    let nodes = nodes.into_iter().map(|mut node| {
        if db.subgraph(&node.id).is_some() {
            return (node, None);
        }
        let (shape, kind) = shape_of(names.get(node.id.as_str()).copied().flatten());
        node.shape = shape;
        let kind = if db.is_connector(&node.id) { Kind::Connector } else { kind };
        (node, Some(kind))
    });
    (nodes.collect(), edges)
}
