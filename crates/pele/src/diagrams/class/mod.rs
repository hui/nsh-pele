mod db;
mod graph;
mod lexer;
mod markers;
mod members;
mod parser;
mod render;
mod tokens;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;
use db::ClassDb;
use members::ClassMember;

pub static DIAGRAM: Diagram = Diagram { section: "class", keep_comments: false, math: true, parse };

/// An end marker: Mermaid's relation types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Aggregation,
    Extension,
    Composition,
    Dependency,
    Lollipop,
}

pub struct ClassNode {
    pub id: String,
    /// The generic type, or empty.
    pub kind: String,
    pub label: String,
    pub css_classes: String,
    pub methods: Vec<ClassMember>,
    pub members: Vec<ClassMember>,
    pub annotations: Vec<String>,
    pub styles: Vec<String>,
    pub parent: Option<String>,
    pub link: Option<String>,
    pub link_target: Option<String>,
    pub tooltip: Option<String>,
}

pub struct ClassRelation {
    pub id1: String,
    pub id2: String,
    pub title1: String,
    pub title2: String,
    pub title: Option<String>,
    pub type1: Option<End>,
    pub type2: Option<End>,
    pub dotted: bool,
}

pub struct ClassNote {
    pub id: String,
    pub class: Option<String>,
    pub text: String,
    pub index: usize,
    pub parent: Option<String>,
}

pub struct ClassInterface {
    pub id: String,
    pub label: String,
    pub class_id: String,
}

pub struct NamespaceNode {
    pub id: String,
    pub label: String,
    pub parent: Option<String>,
    // False for the ancestors created on the way to a dotted name such as `A.B.C`.
    pub explicit: bool,
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let mut db = ClassDb::default();
    db.direction = "TB".into();
    db.title = source.title.filter(|title| !title.is_empty());
    parser::parse_class_diagram(source.text, &mut db)?;
    Ok(Box::new(db))
}

impl Model for ClassDb {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        render::render_class(self, config, options)
    }
}
