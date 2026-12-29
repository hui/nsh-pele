mod db;
mod graph;
mod lexer;
mod parser;
mod render;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::svg::root::Accessible;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;
use crate::util::hash::HashMap;

pub static DIAGRAM: Diagram = Diagram { section: "state", keep_comments: false, math: true, parse };

#[derive(Debug, Clone)]
pub struct Note {
    pub position: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateType {
    Default,
    Fork,
    Join,
    Choice,
    Divider,
}

#[derive(Debug, Clone)]
pub enum Descr {
    One(String),
    Many(Vec<String>),
}

#[derive(Debug, Clone)]
pub struct StateStmt {
    pub id: String,
    pub kind: Option<StateType>,
    pub description: Option<Descr>,
    pub doc: Option<Vec<Stmt>>,
    pub note: Option<Note>,
    pub start: Option<bool>,
    pub classes: Vec<String>,
}

impl StateStmt {
    fn new(id: impl Into<String>, kind: Option<StateType>) -> Self {
        StateStmt { id: id.into(), kind, description: None, doc: None, note: None, start: None, classes: Vec::new() }
    }
}

// Mermaid's grammar also leaves the text of statements that have no effect in a document
// (`hide empty description`, `scale`, a bare `state name`, a floating note); those are `Text`.
#[derive(Debug, Clone)]
pub enum Stmt {
    Text,
    State(StateStmt),
    Relation { state1: StateStmt, state2: StateStmt, description: Option<String> },
    ClassDef { id: String, classes: String },
    Style { id: String, style_class: String },
    ApplyClass { id: String, style_class: String },
    Dir(&'static str),
    Click { id: String, url: String, tooltip: String },
}

pub struct Link {
    pub url: String,
    pub tooltip: String,
}

pub struct StateDiagram {
    pub direction: &'static str,
    pub graph: graph::StateGraph,
    pub links: HashMap<String, Link>,
    pub title: Option<String>,
    pub acc: Accessible,
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut db = db::Db::default();
    let doc = parser::parse_state(source.text, &mut db)?;
    Ok(Box::new(db.finish(doc, source.title.filter(|title| !title.is_empty()))?))
}

impl Model for StateDiagram {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        render::render_state(self, config, options)
    }
}
