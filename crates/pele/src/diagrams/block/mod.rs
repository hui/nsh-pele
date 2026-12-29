mod arrows;
mod db;
mod layout;
mod lexer;
mod parser;
mod render;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::util::hash::HashMap;

pub static DIAGRAM: Diagram = Diagram { section: "block", keep_comments: false, math: true, parse };

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let (statements, ids) = parser::parse_block(source.text)?;
    Ok(Box::new(db::set_hierarchy(statements, ids, source.title)?))
}

/// A block as a statement gives it, before ids are settled.
#[derive(Default)]
struct StmtBlock {
    id: Option<String>,
    label: Option<String>,
    kind: String,
    directions: Option<Vec<String>>,
    width_in_columns: Option<f64>,
    children: Vec<Stmt>,
}

impl StmtBlock {
    fn composite(children: Vec<Stmt>) -> Self {
        StmtBlock { kind: "composite".into(), children, ..StmtBlock::default() }
    }
}

struct Edge {
    id: String,
    start: String,
    end: String,
    label: String,
    thick: bool,
    dotted: bool,
    arrow_start: &'static str,
    arrow_end: &'static str,
}

enum Stmt {
    Block(StmtBlock),
    Edge(Edge),
    Columns(f64),
    Space { id: String, width: f64 },
    ClassDef { id: String, css: String },
    ApplyClass { ids: String, class: String },
    ApplyStyles { id: String, styles: String },
}

struct Block {
    id: String,
    kind: String,
    label: String,
    children: Vec<usize>,
    columns: f64,
    width_in_columns: Option<f64>,
    directions: Option<Vec<String>>,
    // An index into the class lists, which blocks copied from a space share.
    classes: Option<usize>,
    styles: Option<Vec<String>>,
}

struct BlockDiagram {
    title: Option<String>,
    // The root is the first.
    blocks: Vec<Block>,
    edges: Vec<Edge>,
    classes: HashMap<String, Vec<String>>,
    class_lists: Vec<Vec<String>>,
}
