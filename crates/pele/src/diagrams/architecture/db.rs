use super::parser::Ast;
use super::{Architecture, Edge, Group, LayoutHint, Node};
use crate::error::{PeleError, Result};
use crate::util::hash::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Registered {
    Node,
    Group,
}

impl Registered {
    fn name(self) -> &'static str {
        match self {
            Registered::Node => "node",
            Registered::Group => "group",
        }
    }
}

fn fail<T>(message: String) -> Result<T> {
    Err(PeleError::semantic(message))
}

struct Db {
    model: Architecture,
    registered: HashMap<String, Registered>,
    node_index: HashMap<String, usize>,
}

impl Db {
    fn register(&mut self, kind: &str, id: &str, parent: Option<&str>) -> Result<()> {
        if let Some(other) = self.registered.get(id) {
            return fail(text!("The {kind} id [{id}] is already in use by another {}", other.name()));
        }
        if let Some(parent) = parent {
            if id == parent {
                return fail(text!("The {kind} [{id}] cannot be placed within itself"));
            }
            match self.registered.get(parent) {
                None => {
                    return fail(text!(
                        "The {kind} [{id}]'s parent does not exist. Please make sure the parent is created before this {kind}"
                    ));
                }
                Some(Registered::Node) => return fail(text!("The {kind} [{id}]'s parent is not a group")),
                Some(Registered::Group) => {}
            }
        }
        self.registered.insert(id.into(), if kind == "group" { Registered::Group } else { Registered::Node });
        Ok(())
    }

    fn add_node(&mut self, kind: &str, node: Node) -> Result<()> {
        self.register(kind, &node.id, node.parent.as_deref())?;
        self.node_index.insert(node.id.clone(), self.model.nodes.len());
        self.model.nodes.push(node);
        Ok(())
    }

    fn add_group(&mut self, group: Group) -> Result<()> {
        self.register("group", &group.id, group.parent.as_deref())?;
        self.model.groups.push(group);
        Ok(())
    }

    fn node(&self, id: &str) -> Option<&Node> {
        self.node_index.get(id).map(|&i| &self.model.nodes[i])
    }

    fn add_edge(&mut self, edge: Edge) -> Result<()> {
        let ends = [("left", &edge.lhs_id, edge.lhs_group), ("right", &edge.rhs_id, edge.rhs_group)];
        for (side, id, _) in ends {
            if !self.registered.contains_key(id.as_str()) {
                return fail(text!(
                    "The {side}-hand id [{id}] does not yet exist. Please create the service/group before declaring an edge to it."
                ));
            }
        }
        // Mermaid lets a group id through the check above and then fails with a TypeError.
        for (side, id, _) in ends {
            if self.registered.get(id.as_str()) != Some(&Registered::Node) {
                return fail(text!("The {side}-hand id [{id}] is a group. Add {{group}} to a service inside it instead."));
            }
        }
        let parent = self.node(&edge.lhs_id).and_then(|node| node.parent.as_deref());
        if parent.is_some() && parent == self.node(&edge.rhs_id).and_then(|node| node.parent.as_deref()) {
            for (side, id, crosses) in ends {
                if crosses {
                    return fail(text!(
                        "The {side}-hand id [{id}] is modified to traverse the group boundary, but the edge does not pass through two groups."
                    ));
                }
            }
        }
        self.model.edges.push(edge);
        Ok(())
    }

    fn add_layout_hint(&mut self, hint: LayoutHint) -> Result<()> {
        let direction = if hint.row { "row" } else { "column" };
        let mut seen = HashSet::default();
        for id in &hint.members {
            if self.registered.get(id.as_str()) != Some(&Registered::Node) {
                return fail(text!("align {direction} references [{id}], which is not a service or junction"));
            }
            if !seen.insert(id.as_str()) {
                return fail(text!("align {direction} lists [{id}] more than once"));
            }
        }
        self.model.layout_hints.push(hint);
        Ok(())
    }
}

// Mermaid's populateDb: every group, then services, junctions, edges, and alignments.
pub fn populate(ast: Ast, title: Option<String>) -> Result<Architecture> {
    let (title, acc) = ast.titles.finish(title);
    let model = Architecture { title, acc, nodes: Vec::new(), groups: Vec::new(), edges: Vec::new(), layout_hints: Vec::new() };
    let mut db = Db { model, registered: HashMap::default(), node_index: HashMap::default() };
    for group in ast.groups {
        db.add_group(group)?;
    }
    for service in ast.services {
        db.add_node("service", service)?;
    }
    for junction in ast.junctions {
        db.add_node("junction", junction)?;
    }
    for edge in ast.edges {
        db.add_edge(edge)?;
    }
    for hint in ast.alignments {
        db.add_layout_hint(hint)?;
    }
    Ok(db.model)
}
