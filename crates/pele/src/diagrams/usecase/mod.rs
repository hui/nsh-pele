mod db;
mod graph;
mod json;
mod lexer;
mod parser;
mod render;
mod tokens;

use crate::core::{Diagram, Model, Source};
use crate::error::Result;
use crate::svg::root::Accessible;
use crate::types::{RenderOptions, Rendered};
use crate::value::Config;
use json::Json;
use crate::util::hash::HashMap;

pub static DIAGRAM: Diagram = Diagram { section: "usecase", keep_comments: false, math: true, parse };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActorType {
    Normal,
    Hollow,
    Awesome,
    Icon,
}

impl ActorType {
    pub fn name(self) -> &'static str {
        match self {
            ActorType::Normal => "normal",
            ActorType::Hollow => "hollow",
            ActorType::Awesome => "awesome",
            ActorType::Icon => "icon",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Ellipse,
    Rect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundaryType {
    Rect,
    Package,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationshipType {
    Association,
    Include,
    Extend,
    Generalization,
}

impl RelationshipType {
    pub fn name(self) -> &'static str {
        match self {
            RelationshipType::Association => "association",
            RelationshipType::Include => "include",
            RelationshipType::Extend => "extend",
            RelationshipType::Generalization => "generalization",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Animation {
    Fast,
    Slow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Arrow {
    Solid,
    Back,
    Line,
    Circle,
    Cross,
    CircleReversed,
    CrossReversed,
}

/// A label and whether it is markdown.
#[derive(Debug, Clone, PartialEq)]
pub struct Text {
    pub text: String,
    pub markdown: bool,
}

pub struct Actor {
    pub id: String,
    pub label: Text,
    pub kind: ActorType,
    pub icon: Option<String>,
    pub business: bool,
    pub stereotype: Option<String>,
    pub parent_id: Option<String>,
    pub classes: Vec<String>,
    pub styles: Vec<String>,
}

pub struct UseCase {
    pub id: String,
    pub label: Text,
    pub shape: Shape,
    pub business: bool,
    pub stereotype: Option<String>,
    pub parent_id: Option<String>,
    pub classes: Vec<String>,
    pub styles: Vec<String>,
}

pub struct SystemBoundary {
    pub id: String,
    pub label: Text,
    pub kind: BoundaryType,
    pub classes: Vec<String>,
    pub styles: Vec<String>,
}

pub struct Relationship {
    pub id: String,
    pub source: String,
    pub target: String,
    pub kind: RelationshipType,
    pub arrow: Arrow,
    pub label: Option<Text>,
    pub minlen: i32,
    pub classes: Vec<String>,
    pub styles: Vec<String>,
    pub animate: bool,
    pub animation: Option<Animation>,
}

pub struct UsecaseNote {
    pub id: String,
    pub target: String,
    pub label: Text,
}

pub struct JsonNode {
    pub id: String,
    pub value: Json,
    pub classes: Vec<String>,
    pub styles: Vec<String>,
}

pub struct Usecase {
    pub actors: Vec<Actor>,
    pub use_cases: Vec<UseCase>,
    pub boundaries: Vec<SystemBoundary>,
    pub relationships: Vec<Relationship>,
    pub notes: Vec<UsecaseNote>,
    pub json_nodes: Vec<JsonNode>,
    pub class_defs: HashMap<String, Vec<String>>,
    pub direction: String,
    pub title: Option<String>,
    pub acc: Accessible,
}

fn parse(source: Source) -> Result<Box<dyn Model>> {
    let title = source.title.filter(|title| !title.is_empty());
    Ok(Box::new(parser::parse_usecase(source.text, title)?))
}

impl Model for Usecase {
    fn render(&self, config: &Config, options: &RenderOptions) -> Result<Rendered> {
        render::render_usecase(self, config, options)
    }
}
