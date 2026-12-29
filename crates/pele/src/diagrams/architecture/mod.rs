mod db;
mod layout;
mod parser;
mod render;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::svg::root::Accessible;

pub static DIAGRAM: Diagram = Diagram { section: "architecture", keep_comments: false, math: false, parse };

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let ast = parser::parse_architecture(source.text)?;
    Ok(Box::new(db::populate(ast, source.title)?))
}

/// A side of a node, in the order the direction tables use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    L,
    R,
    T,
    B,
}

enum NodeKind {
    Service { icon: Option<String>, icon_text: Option<String>, title: Option<String> },
    Junction,
}

struct Node {
    id: String,
    kind: NodeKind,
    parent: Option<String>,
}

struct Group {
    id: String,
    icon: Option<String>,
    title: Option<String>,
    parent: Option<String>,
}

struct Edge {
    lhs_id: String,
    lhs_dir: Side,
    lhs_into: bool,
    lhs_group: bool,
    rhs_id: String,
    rhs_dir: Side,
    rhs_into: bool,
    rhs_group: bool,
    title: Option<String>,
}

struct LayoutHint {
    row: bool,
    members: Vec<String>,
}

struct Architecture {
    title: Option<String>,
    acc: Accessible,
    // Services, then junctions.
    nodes: Vec<Node>,
    groups: Vec<Group>,
    edges: Vec<Edge>,
    layout_hints: Vec<LayoutHint>,
}
