use super::db::ClassDb;
use super::{ClassNode, End};
use crate::util::hash::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Namespace,
    Class,
    Note,
    Interface,
}

pub struct GraphNode<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub shape: Shape,
    /// The namespace node this one is drawn in.
    pub parent: Option<usize>,
    pub class_node: Option<&'a ClassNode>,
}

impl GraphNode<'_> {
    pub fn is_group(&self) -> bool {
        self.shape == Shape::Namespace
    }
}

pub struct GraphEdge<'a> {
    pub id: String,
    // Indexes into the node list. Ids alone are ambiguous: a class may be named `note0` or `interface0`.
    pub source: Option<usize>,
    pub target: Option<usize>,
    pub label: Option<&'a str>,
    pub start: Option<End>,
    pub end: Option<End>,
    pub start_label: &'a str,
    pub end_label: &'a str,
    /// Notes are joined by dotted lines, dashed relations by dashed ones.
    pub dotted: bool,
    pub dashed: bool,
}

pub struct ClassGraph<'a> {
    pub nodes: Vec<GraphNode<'a>>,
    pub edges: Vec<GraphEdge<'a>>,
}

fn shown(title: &str) -> &str {
    if title == "none" { "" } else { title }
}

// Resolves a parsed class diagram into the nodes and edges that are drawn. With `hierarchical`
// off, only namespaces the source declares are kept and each is labeled with its full name.
pub fn build_class_graph(model: &ClassDb, hierarchical: bool) -> ClassGraph<'_> {
    let mut nodes: Vec<GraphNode> = Vec::new();
    let mut edges = Vec::new();
    let mut namespace_at: HashMap<&str, usize> = HashMap::default();
    let mut class_at: HashMap<&str, usize> = HashMap::default();
    let mut interface_at: HashMap<&str, usize> = HashMap::default();

    let mut declared: HashMap<String, Option<String>> = HashMap::default();
    let mut declared_ancestor = |id: Option<&str>| -> Option<String> {
        let id = id?;
        if hierarchical {
            return Some(id.into());
        }
        let mut chain = Vec::new();
        let mut current = Some(id.to_string());
        let mut found = None;
        while let Some(at) = current.take().filter(|c| !c.is_empty()) {
            if let Some(known) = declared.get(&at) {
                found = known.clone();
                break;
            }
            let Some(ns) = model.namespace(&at) else { break };
            if ns.explicit {
                found = Some(at);
                break;
            }
            current = ns.parent.clone();
            chain.push(at);
        }
        for visited in chain {
            declared.insert(visited, found.clone());
        }
        found
    };

    let mut parent_ids = Vec::new();
    for ns in &model.namespaces {
        if !hierarchical && !ns.explicit {
            continue;
        }
        namespace_at.insert(&ns.id, nodes.len());
        nodes.push(GraphNode {
            id: &ns.id,
            label: if hierarchical { &ns.label } else { &ns.id },
            shape: Shape::Namespace,
            parent: None,
            class_node: None,
        });
        parent_ids.push(if hierarchical { ns.parent.as_deref() } else { None });
    }
    for (node, parent) in nodes.iter_mut().zip(parent_ids) {
        node.parent = parent.and_then(|id| namespace_at.get(id).copied());
    }
    let group = |id: Option<&str>| id.and_then(|id| namespace_at.get(id).copied());

    for class_node in &model.classes {
        let parent = group(declared_ancestor(class_node.parent.as_deref()).as_deref());
        class_at.insert(&class_node.id, nodes.len());
        nodes.push(GraphNode { id: &class_node.id, label: &class_node.label, shape: Shape::Class, parent, class_node: Some(class_node) });
    }

    for note in &model.notes {
        let parent = group(declared_ancestor(note.parent.as_deref()).as_deref());
        if let Some(target) = note.class.as_deref().and_then(|class| class_at.get(class).copied()) {
            edges.push(GraphEdge {
                id: text!("edgeNote{}", note.index),
                source: Some(nodes.len()),
                target: Some(target),
                label: None,
                start: None,
                end: None,
                start_label: "",
                end_label: "",
                dotted: true,
                dashed: false,
            });
        }
        nodes.push(GraphNode { id: &note.id, label: &note.text, shape: Shape::Note, parent, class_node: None });
    }

    // Mermaid leaves every lollipop interface outside the namespaces. Here it stays beside its class.
    for item in &model.interfaces {
        let parent = class_at.get(item.class_id.as_str()).and_then(|&owner| nodes[owner].parent);
        interface_at.insert(&item.id, nodes.len());
        nodes.push(GraphNode { id: &item.id, label: &item.label, shape: Shape::Interface, parent, class_node: None });
    }

    for (k, relation) in model.relations.iter().enumerate() {
        let (type1, type2) = (relation.type1, relation.type2);
        // addRelation swaps in an interface for the lollipop end of a relation with no other marker.
        let start_interface = type1 == Some(End::Lollipop) && type2.is_none();
        let end_interface = !start_interface && type2 == Some(End::Lollipop) && type1.is_none();
        let at = |interface: bool, id: &str| if interface { interface_at.get(id) } else { class_at.get(id) }.copied();
        edges.push(GraphEdge {
            id: text!("id_{}_{}_{}", relation.id1, relation.id2, k + 1),
            source: at(start_interface, &relation.id1),
            target: at(end_interface, &relation.id2),
            label: relation.title.as_deref(),
            start: type1,
            end: type2,
            start_label: shown(&relation.title1),
            end_label: shown(&relation.title2),
            dotted: false,
            dashed: relation.dotted,
        });
    }

    ClassGraph { nodes, edges }
}
