mod db;
mod lexer;
mod markers;
mod parser;
mod render;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::svg::root::Accessible;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;
use crate::util::hash::HashMap;

pub static DIAGRAM: Diagram = Diagram { section: "er", keep_comments: false, math: true, parse };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cardinality {
    ZeroOrOne,
    ZeroOrMore,
    OneOrMore,
    OnlyOne,
    MdParent,
}

#[derive(Debug)]
pub struct Attribute {
    pub kind: String,
    pub name: String,
    pub keys: Vec<String>,
    pub comment: String,
}

#[derive(Debug)]
pub struct Entity {
    pub id: String,
    pub label: String,
    pub alias: String,
    pub attributes: Vec<Attribute>,
    pub css_classes: String,
    pub css_styles: Vec<String>,
}

// card_b sits at entity_a's end of the line and card_a at entity_b's, as in Mermaid.
#[derive(Debug, Clone, Copy)]
pub struct RelSpec {
    pub card_a: Cardinality,
    pub identifying: bool,
    pub card_b: Cardinality,
}

// entity_a and entity_b hold an entity's id, or a subgraph's id when the name was a subgraph at the time.
#[derive(Debug)]
pub struct Relationship {
    pub entity_a: String,
    pub role_a: String,
    pub entity_b: String,
    pub spec: RelSpec,
}

#[derive(Debug, Default)]
pub struct ClassDef {
    pub styles: Vec<String>,
    pub text_styles: Vec<String>,
}

#[derive(Debug)]
pub struct Subgraph {
    pub id: String,
    pub nodes: Vec<String>,
    pub title: String,
    pub classes: Vec<String>,
    pub css_styles: Vec<String>,
    pub dir: Option<&'static str>,
}

pub enum DocItem {
    Name(String),
    Dir(&'static str),
}

#[derive(Debug)]
pub struct ErDiagram {
    pub direction: &'static str,
    pub entities: Vec<Entity>,
    pub relationships: Vec<Relationship>,
    pub classes: HashMap<String, ClassDef>,
    pub subgraphs: Vec<Subgraph>,
    pub title: Option<String>,
    pub acc: Accessible,
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut db = db::Db::default();
    parser::parse_er(source.text, &mut db)?;
    Ok(Box::new(db.finish(source.title.filter(|title| !title.is_empty()))))
}

impl Model for ErDiagram {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        render::render_er(self, config, options)
    }
}
